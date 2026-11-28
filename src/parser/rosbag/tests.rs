use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::*;
use crate::{data::LogSource, parser::parse_log};

const START: u64 = 1_700_000_000_000_000_000;

fn metadata(directory: &Path, storage: &str, files: &str, options: &str) -> PathBuf {
    let path = directory.join("metadata.yml");
    fs::write(
        &path,
        format!("rosbag2_bagfile_information:\n  storage_identifier: {storage}\n{files}{options}"),
    )
    .unwrap();
    path
}

fn int32(value: i32) -> Vec<u8> {
    let mut data = vec![0, 1, 0, 0];
    data.extend(value.to_le_bytes());
    data
}

fn sqlite_part(
    path: &Path,
    topic_id: i64,
    name: &str,
    ty: &str,
    timestamp: u64,
    data: &[u8],
) -> Connection {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(
        "CREATE TABLE topics (id INTEGER PRIMARY KEY, name TEXT NOT NULL, type TEXT NOT NULL, serialization_format TEXT NOT NULL);
         CREATE TABLE messages (id INTEGER PRIMARY KEY, topic_id INTEGER NOT NULL, timestamp INTEGER NOT NULL, data BLOB NOT NULL);",
    ).unwrap();
    connection
        .execute(
            "INSERT INTO topics VALUES (?1, ?2, ?3, 'cdr')",
            (topic_id, name, ty),
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO messages VALUES (1, ?1, ?2, ?3)",
            (topic_id, timestamp, data),
        )
        .unwrap();
    connection
}

#[test]
fn imports_split_sqlite_with_local_topic_ids_and_legacy_paths() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    drop(sqlite_part(
        &root.join("later.db3"),
        1,
        "/counter",
        "std_msgs/msg/Int32",
        START + 3,
        &int32(42),
    ));
    drop(sqlite_part(
        &root.join("earlier.db3"),
        3,
        "/counter",
        "std_msgs/msg/Int32",
        START,
        &int32(7),
    ));
    let path = metadata(
        root,
        "sqlite3",
        "  relative_file_paths: [old_name/later.db3, old_name/earlier.db3, old_name/earlier.db3]\n",
        "  version: 3\n",
    );
    let data = parse_log(&path).unwrap();
    assert_eq!(data.parameters(), ["/counter.data"]);
    assert_eq!(data.parameter_groups()[0].name, "/counter");
    assert_eq!(
        data.query_series("/counter.data", 0..=5, 100).unwrap(),
        [(0, 7.0), (3, 42.0)]
    );
    assert_eq!(
        data.info_entries()
            .iter()
            .find(|e| e.name == "bag.files")
            .unwrap()
            .value,
        "2"
    );
}

#[test]
fn reads_embedded_sqlite_schema_and_message_compression() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let compressed = zstd::bulk::compress(&int32(5), 1).unwrap();
    let connection = sqlite_part(
        &root.join("data.db3"),
        1,
        "/state",
        "test_pkg/msg/Status",
        START,
        &compressed,
    );
    connection.execute_batch(
        "CREATE TABLE message_definitions (id INTEGER PRIMARY KEY, topic_type TEXT NOT NULL, encoding TEXT NOT NULL, encoded_message_definition TEXT NOT NULL);
         INSERT INTO message_definitions VALUES (1, 'test_pkg/msg/Status', 'ros2msg', 'int32 code');",
    ).unwrap();
    drop(connection);
    let path = metadata(
        root,
        "sqlite3",
        "  files: [{path: data.db3}]\n",
        "  compression_mode: MESSAGE\n  compression_format: zstd\n",
    );
    let data = parse_log(&path).unwrap();
    assert_eq!(data.sample_at("/state.code", 0), Some(5.0));
}

#[test]
fn reads_file_compressed_sqlite_and_reports_missing_schema() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let db = root.join("data.db3");
    let connection = sqlite_part(
        &db,
        1,
        "/custom",
        "some_pkg/msg/UndefinedType",
        START,
        &int32(5),
    );
    connection
        .execute_batch("INSERT INTO topics VALUES (2, '/counter', 'std_msgs/msg/Int32', 'cdr');")
        .unwrap();
    connection
        .execute(
            "INSERT INTO messages VALUES (2, 2, ?1, ?2)",
            (START + 1, int32(2)),
        )
        .unwrap();
    drop(connection);
    let mut compressed = File::create(root.join("data.db3.zstd")).unwrap();
    zstd::stream::copy_encode(File::open(db).unwrap(), &mut compressed, 1).unwrap();
    drop(compressed);
    let path = metadata(
        root,
        "sqlite3",
        "  relative_file_paths: [data.db3.zstd]\n",
        "  compression_mode: FILE\n  compression_format: zstd\n",
    );
    let data = parse_log(&path).unwrap();
    assert_eq!(data.origin_ns(), Some(START));
    assert_eq!(data.sample_at("/counter.data", 1), Some(2.0));
    assert!(data.info_entries().iter().any(|entry| entry
        .value
        .contains("Missing definition for some_pkg/msg/UndefinedType")));
}

fn mcap_part(
    path: &Path,
    schema_name: &str,
    schema_encoding: &str,
    definition: &str,
    timestamp: u64,
    payload: &[u8],
) {
    let mut writer =
        mcap::Writer::new(std::io::BufWriter::new(File::create(path).unwrap())).unwrap();
    let schema = writer
        .add_schema(schema_name, schema_encoding, definition.as_bytes())
        .unwrap();
    let channel_id = writer
        .add_channel(schema, "/value", "cdr", &BTreeMap::new())
        .unwrap();
    writer
        .write_to_known_channel(
            &mcap::records::MessageHeader {
                channel_id,
                sequence: 0,
                log_time: timestamp,
                publish_time: 1,
            },
            payload,
        )
        .unwrap();
    writer.finish().unwrap();
}

#[test]
fn imports_mcap_splits_with_ros2msg_and_ros2idl_schemas() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let ty = "test_pkg/msg/Telemetry";
    let mut payload = int32(11);
    payload.extend([1, 0, 0, 0]);
    payload.extend(9_u32.to_le_bytes());
    mcap_part(
        &root.join("first.mcap"),
        ty,
        "ros2msg",
        "Part part\nuint32[1] counts\n===\nMSG: test_pkg/Part\nint32 value\nbool good\n",
        START,
        &payload,
    );
    payload[4] = 12;
    mcap_part(&root.join("next.mcap"), ty, "ros2idl", "================================================================================\nIDL: test_pkg/msg/Telemetry\n#include \"test_pkg/msg/Part.idl\"\nmodule test_pkg { module msg { struct Telemetry { test_pkg::msg::Part part; uint32 counts[1]; }; }; };\n================================================================================\nIDL: test_pkg/msg/Part\nmodule test_pkg { module msg { struct Part { int32 value; boolean good; }; }; };", START + 2, &payload);
    let path = metadata(root, "mcap", "  relative_file_paths: [first.mcap, next.mcap]\n  files: [{path: first.mcap}, {path: next.mcap}]\n", "");
    let yml = path.with_extension("YAML");
    fs::rename(path, &yml).unwrap();
    let data = parse_log(&yml).unwrap();
    assert!(
        !data
            .info_entries()
            .iter()
            .any(|entry| entry.name == "bag.skipped_messages"),
        "{:?}",
        data.info_entries(),
    );
    assert_eq!(
        data.query_series("/value.part.value", 0..=2, 100).unwrap(),
        [(0, 11.0), (2, 12.0)]
    );
    assert_eq!(data.sample_at("/value.part.good", 2), Some(1.0));
    assert_eq!(data.sample_at("/value.counts[0]", 2), Some(9.0));
}

#[test]
fn reads_local_msg_dependencies_for_legacy_sqlite() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let local = root.join("test_pkg/msg");
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("Status.msg"), "Reading measurement\n").unwrap();
    fs::write(local.join("Reading.msg"), "int32 code\n").unwrap();
    drop(sqlite_part(
        &root.join("bag.db3"),
        1,
        "/state",
        "test_pkg/msg/Status",
        START,
        &int32(17),
    ));
    let path = metadata(root, "sqlite3", "  relative_file_paths: [bag.db3]\n", "");
    let data = parse_log(&path).unwrap();
    assert_eq!(data.sample_at("/state.measurement.code", 0), Some(17.0));
}

#[test]
fn reports_missing_parts_instead_of_loading_a_partial_recording() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    drop(sqlite_part(
        &root.join("first.db3"),
        1,
        "/values",
        "std_msgs/msg/Int32",
        START,
        &int32(1),
    ));
    let path = metadata(
        root,
        "sqlite3",
        "  relative_file_paths: [first.db3, missing.db3]\n",
        "",
    );
    assert!(parse_log(&path)
        .unwrap_err()
        .to_string()
        .contains("missing.db3"));
}

fn put_cdr_string(message: &mut Vec<u8>, text: &str) {
    let cdr_end = (message.len() - 4).next_multiple_of(4) + 4;
    message.resize(cdr_end, 0);
    message.extend((text.len() as u32 + 1).to_le_bytes());
    message.extend(text.bytes());
    message.push(0);
}

fn image_header() -> Vec<u8> {
    let mut message = vec![0, 1, 0, 0];
    message.extend([0; 8]);
    put_cdr_string(&mut message, "camera");
    message
}

fn raw_image(encoding: &str, step: u32, pixels: &[u8]) -> Vec<u8> {
    let mut message = image_header();
    message.resize(message.len().next_multiple_of(4), 0);
    message.extend(2u32.to_le_bytes()); // Height
    message.extend(2u32.to_le_bytes()); // Width
    put_cdr_string(&mut message, encoding);
    message.push(0);
    message.resize(message.len().next_multiple_of(4), 0);
    message.extend(step.to_le_bytes());
    message.extend((pixels.len() as u32).to_le_bytes());
    message.extend(pixels);
    message
}

#[test]
fn seeks_raw_frames_across_sqlite_parts_without_plotting_pixels() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let early = raw_image("mono8", 3, &[6, 8, 251, 10, 12, 252]);
    let late = raw_image("rgb8", 6, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    let ty = "sensor_msgs/msg/Image";
    let first = sqlite_part(
        &root.join("first.db3"),
        1,
        "/camera",
        ty,
        START + 10,
        &early,
    );
    first
        .execute(
            "INSERT INTO topics VALUES (2, '/counter', 'std_msgs/msg/Int32', 'cdr')",
            [],
        )
        .unwrap();
    first
        .execute(
            "INSERT INTO messages VALUES (2, 2, ?1, ?2)",
            (START, int32(1)),
        )
        .unwrap();
    drop(first);
    drop(sqlite_part(
        &root.join("last.db3"),
        4,
        "/camera",
        ty,
        START + 30,
        &late,
    ));
    let metadata = metadata(
        root,
        "sqlite3",
        "  relative_file_paths: [last.db3, first.db3]\n",
        "",
    );
    let log = parse_log(&metadata).unwrap();
    assert!(log.parameters().contains(&"/camera.width".to_owned()));
    assert!(log
        .parameters()
        .iter()
        .all(|field| !field.starts_with("/camera.data[")));
    let images = log.images().unwrap();
    let stream = &images.tracks()[0];
    assert_eq!(stream.topic, "/camera");
    assert_eq!(images.duration_ns(), 30);
    assert_eq!(log.duration_ns(), Some(30));
    assert_eq!(stream.frame_at(9), None);
    assert_eq!(stream.frame_at(10), Some(0));
    assert_eq!(stream.frame_at(29), Some(0));
    assert_eq!(stream.frame_at(30), Some(1));
    assert_eq!(stream.frame_time_ns(1), Some(30));
    let frame = images.read_frame(0, 0).unwrap();
    assert_eq!((frame.width, frame.height), (2, 2));
    assert_eq!(
        frame.rgba,
        [6, 6, 6, 255, 8, 8, 8, 255, 10, 10, 10, 255, 12, 12, 12, 255]
    );
    assert_eq!(
        images.read_frame(0, 1).unwrap().rgba,
        [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
    );
}

#[test]
fn decodes_png_frames_in_mcap() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::from(image::RgbImage::from_pixel(2, 1, image::Rgb([128, 7, 23])))
        .write_to(&mut png, image::ImageOutputFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let mut message = image_header();
    put_cdr_string(&mut message, "rgb8; png compressed rgb8");
    message.resize(message.len().next_multiple_of(4), 0);
    message.extend((png.len() as u32).to_le_bytes());
    message.extend(png);
    mcap_part(
        &root.join("frames.mcap"), "sensor_msgs/msg/CompressedImage", "ros2msg",
        "std_msgs/Header header\nstring format\nuint8[] data\n===\nMSG: std_msgs/Header\nbuiltin_interfaces/Time stamp\nstring frame_id\n",
        START, &message,
    );
    let metadata = metadata(root, "mcap", "  relative_file_paths: [frames.mcap]\n", "");
    let log = parse_log(&metadata).unwrap();
    let images = log.images().unwrap();
    assert_eq!(images.tracks()[0].frame_at(0), Some(0));
    let frame = images.read_frame(0, 0).unwrap();
    assert_eq!((frame.width, frame.height), (2, 1));
    assert_eq!(frame.rgba, [128, 7, 23, 255, 128, 7, 23, 255]);
}
