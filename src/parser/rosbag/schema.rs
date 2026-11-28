use std::collections::{HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, ensure, Context, Result};
use mcapdecode_core::{DataTypeDef, MessageDecoder, TopicDecoder};
use mcapdecode_ros2_common::TypeExpr;
use mcapdecode_ros2idl::Ros2IdlDecoder;
use mcapdecode_ros2msg::Ros2MsgDecoder;

pub(super) struct Definitions {
    roots: Vec<PathBuf>,
}

impl Definitions {
    pub(super) fn new(directory: &Path) -> Self {
        let mut roots = vec![directory.to_path_buf()];
        if let Some(prefixes) = std::env::var_os("AMENT_PREFIX_PATH") {
            roots.extend(std::env::split_paths(&prefixes).map(|prefix| prefix.join("share")));
        }
        Self { roots }
    }

    pub(super) fn decoder(
        &self,
        name: &str,
        embedded: Option<(&str, &[u8])>,
    ) -> Result<Box<dyn TopicDecoder>> {
        let bundle;
        let (encoding, data) = match embedded.filter(|(_, data)| !data.is_empty()) {
            Some(schema) => schema,
            None => {
                bundle = self.msg_bundle(name)?;
                ("ros2msg", bundle.as_bytes())
            }
        };
        let decoder = match encoding {
            "ros2msg" => Ros2MsgDecoder::new().build_topic_decoder(name, data)?,
            "ros2idl" => Ros2IdlDecoder::new().build_topic_decoder(name, data)?,
            _ => bail!("Unsupported ROS 2 schema encoding: {encoding}"),
        };

        // A fixed-size array is allocated by the decoder before it reads any elements.
        let mut seen = HashSet::new();
        for field in decoder.field_defs().iter() {
            check_fixed_arrays(&field.element.data_type, &mut seen)?;
        }
        Ok(decoder)
    }

    fn msg_bundle(&self, name: &str) -> Result<String> {
        let root = normalize_name(name)?;
        let mut pending = VecDeque::from([root.clone()]);
        let mut seen = HashSet::new();
        let mut bundle = String::new();

        while let Some(name) = pending.pop_front() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let text = self.read_msg(&name)?;
            let structure = mcapdecode_ros2msg::parse_msg(&name, &text)?;
            for field in &structure.fields {
                let ty = match &field.ty {
                    TypeExpr::Sequence { elem, .. } => elem.as_ref(),
                    ty => ty,
                };
                if let TypeExpr::Scoped(parts) = ty {
                    let dependency = match parts.as_slice() {
                        [name] => format!("{}/msg/{name}", structure.full_name[0]),
                        _ => normalize_name(&parts.join("/"))?,
                    };
                    pending.push_back(dependency);
                }
            }
            if name != root {
                let _ = write!(bundle, "\n================================================================================\nMSG: {name}\n");
            }
            bundle.push_str(&text);
        }
        Ok(bundle)
    }

    fn read_msg(&self, name: &str) -> Result<String> {
        for root in &self.roots {
            let path = root.join(format!("{name}.msg"));
            match fs::read_to_string(&path) {
                Ok(text) => return Ok(text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("Could not read {}", path.display()))
                }
            }
        }
        standard_msg(name).with_context(|| format!("Missing definition for {name}. Supply {name}.msg beside the bag metadata or source the ROS 2 workspace"))
    }
}

fn normalize_name(name: &str) -> Result<String> {
    let (package, message) = match name.split('/').collect::<Vec<_>>().as_slice() {
        [package, "msg", message] | [package, message] => (*package, *message),
        _ => bail!("Invalid ROS 2 message type: {name}"),
    };
    ensure!(
        [package, message].into_iter().all(|part| !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')),
        "Invalid ROS 2 message type: {name}"
    );
    Ok(format!("{package}/msg/{message}"))
}

fn check_fixed_arrays(
    data_type: &DataTypeDef,
    seen: &mut HashSet<*const mcapdecode_core::StructDef>,
) -> Result<()> {
    match data_type {
        DataTypeDef::Array(element, length) => {
            ensure!(
                *length <= 1_000_000,
                "ROS 2 schema contains an oversized fixed array"
            );
            check_fixed_arrays(&element.data_type, seen)?;
        }
        DataTypeDef::List(element) | DataTypeDef::BoundedList(element, _) => {
            check_fixed_arrays(&element.data_type, seen)?
        }
        DataTypeDef::Struct(definition) if seen.insert(Arc::as_ptr(definition)) => {
            for field in definition.fields.iter() {
                check_fixed_arrays(&field.element.data_type, seen)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// Wire layouts of commonly recorded ROS 2 interfaces for older SQLite bags.
fn standard_msg(name: &str) -> Option<String> {
    let definition = match name {
        "builtin_interfaces/msg/Time" | "builtin_interfaces/msg/Duration" => "int32 sec\nuint32 nanosec\n",
        "rosgraph_msgs/msg/Clock" => "builtin_interfaces/Time clock\n",
        "std_msgs/msg/Header" => "builtin_interfaces/Time stamp\nstring frame_id\n",
        "std_msgs/msg/Empty" => "uint8 structure_needs_at_least_one_member\n",
        "std_msgs/msg/ColorRGBA" => "float32 r\nfloat32 g\nfloat32 b\nfloat32 a\n",
        "std_msgs/msg/MultiArrayDimension" => "string label\nuint32 size\nuint32 stride\n",
        "std_msgs/msg/MultiArrayLayout" => "MultiArrayDimension[] dim\nuint32 data_offset\n",
        "geometry_msgs/msg/Point" | "geometry_msgs/msg/Vector3" => "float64 x\nfloat64 y\nfloat64 z\n",
        "geometry_msgs/msg/Point32" => "float32 x\nfloat32 y\nfloat32 z\n",
        "geometry_msgs/msg/Quaternion" => "float64 x\nfloat64 y\nfloat64 z\nfloat64 w\n",
        "geometry_msgs/msg/Pose" => "Point position\nQuaternion orientation\n",
        "geometry_msgs/msg/Pose2D" => "float64 x\nfloat64 y\nfloat64 theta\n",
        "geometry_msgs/msg/Twist" => "Vector3 linear\nVector3 angular\n",
        "geometry_msgs/msg/Accel" => "Vector3 linear\nVector3 angular\n",
        "geometry_msgs/msg/Wrench" => "Vector3 force\nVector3 torque\n",
        "geometry_msgs/msg/Transform" => "Vector3 translation\nQuaternion rotation\n",
        "geometry_msgs/msg/TransformStamped" => "std_msgs/Header header\nstring child_frame_id\nTransform transform\n",
        "geometry_msgs/msg/PoseWithCovariance" => "Pose pose\nfloat64[36] covariance\n",
        "geometry_msgs/msg/TwistWithCovariance" => "Twist twist\nfloat64[36] covariance\n",
        "geometry_msgs/msg/AccelWithCovariance" => "Accel accel\nfloat64[36] covariance\n",
        "tf2_msgs/msg/TFMessage" => "geometry_msgs/TransformStamped[] transforms\n",
        "nav_msgs/msg/Odometry" => "std_msgs/Header header\nstring child_frame_id\ngeometry_msgs/PoseWithCovariance pose\ngeometry_msgs/TwistWithCovariance twist\n",
        "nav_msgs/msg/Path" => "std_msgs/Header header\ngeometry_msgs/PoseStamped[] poses\n",
        "sensor_msgs/msg/Imu" => "std_msgs/Header header\ngeometry_msgs/Quaternion orientation\nfloat64[9] orientation_covariance\ngeometry_msgs/Vector3 angular_velocity\nfloat64[9] angular_velocity_covariance\ngeometry_msgs/Vector3 linear_acceleration\nfloat64[9] linear_acceleration_covariance\n",
        "sensor_msgs/msg/NavSatStatus" => "int8 status\nuint16 service\n",
        "sensor_msgs/msg/NavSatFix" => "std_msgs/Header header\nNavSatStatus status\nfloat64 latitude\nfloat64 longitude\nfloat64 altitude\nfloat64[9] position_covariance\nuint8 position_covariance_type\n",
        "sensor_msgs/msg/Image" => "std_msgs/Header header\nuint32 height\nuint32 width\nstring encoding\nuint8 is_bigendian\nuint32 step\nuint8[] data\n",
        "sensor_msgs/msg/CompressedImage" => "std_msgs/Header header\nstring format\nuint8[] data\n",
        "sensor_msgs/msg/JointState" => "std_msgs/Header header\nstring[] name\nfloat64[] position\nfloat64[] velocity\nfloat64[] effort\n",
        "sensor_msgs/msg/LaserScan" => "std_msgs/Header header\nfloat32 angle_min\nfloat32 angle_max\nfloat32 angle_increment\nfloat32 time_increment\nfloat32 scan_time\nfloat32 range_min\nfloat32 range_max\nfloat32[] ranges\nfloat32[] intensities\n",
        "rcl_interfaces/msg/Log" => "builtin_interfaces/Time stamp\nuint8 level\nstring name\nstring msg\nstring file\nstring function\nuint32 line\n",
        _ => {
            if let Some(name) = name.strip_prefix("std_msgs/msg/") {
                let multi = name.strip_suffix("MultiArray");
                let ty = match multi.unwrap_or(name) {
                    "Bool" => "bool", "Byte" => "byte", "Char" => "char", "String" => "string",
                    "Float32" => "float32", "Float64" => "float64", "Int8" => "int8", "UInt8" => "uint8",
                    "Int16" => "int16", "UInt16" => "uint16", "Int32" => "int32", "UInt32" => "uint32",
                    "Int64" => "int64", "UInt64" => "uint64", _ => return None,
                };
                return Some(if multi.is_some() {
                    format!("MultiArrayLayout layout\n{ty}[] data\n")
                } else {
                    format!("{ty} data\n")
                });
            }
            let base = name.strip_prefix("geometry_msgs/msg/")?.strip_suffix("Stamped")?;
            let field = match base {
                "Point" => "point", "Vector3" => "vector", "Quaternion" => "quaternion", "Pose" => "pose",
                "PoseWithCovariance" => "pose", "Twist" | "TwistWithCovariance" => "twist",
                "Accel" | "AccelWithCovariance" => "accel", "Wrench" => "wrench", _ => return None,
            };
            return Some(format!("std_msgs/Header header\n{base} {field}\n"));
        }
    };
    Some(definition.to_owned())
}
