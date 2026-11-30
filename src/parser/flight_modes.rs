use flightlog_core::{ColumnData, Log};

use crate::data::FlightModeChange;

pub(super) fn ardupilot_changes(log: &Log, origin_ns: u64) -> Vec<FlightModeChange> {
    let Some(table) = log.table("MODE") else {
        return Vec::new();
    };
    let Some(ColumnData::UInt64(timestamps)) = table.column("TimeUS").map(|c| &c.data) else {
        return Vec::new();
    };
    let Some(ColumnData::UInt8(modes)) = table
        .column("ModeNum")
        .or_else(|| table.column("Mode"))
        .map(|c| &c.data)
    else {
        return Vec::new();
    };

    let vehicle = ArduPilotVehicle::from_log(log);
    let mut entries: Vec<_> = timestamps.iter().zip(modes).collect();
    entries.sort_by_key(|&(&time_us, _)| time_us);
    entries.dedup_by_key(|&mut (_, &mode)| mode);
    entries
        .into_iter()
        .filter_map(|(&time_us, &mode)| {
            let time_ns = time_us.checked_mul(1000)?.saturating_sub(origin_ns);
            Some(FlightModeChange {
                time_ns,
                label: vehicle
                    .and_then(|vehicle| vehicle.mode_name(mode))
                    .map_or_else(|| format!("Mode {mode}"), str::to_owned),
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
enum ArduPilotVehicle {
    Rover,
    Copter,
    Plane,
    Tracker,
    Sub,
    Blimp,
}

impl ArduPilotVehicle {
    fn from_log(log: &Log) -> Option<Self> {
        // VER.BU identifies the firmware family even when it uses a custom banner.
        if let Some(ColumnData::UInt8(builds)) = log
            .table("VER")
            .and_then(|t| t.column("BU"))
            .map(|c| &c.data)
        {
            match builds.first() {
                Some(1) => return Some(Self::Rover),
                Some(2 | 13) => return Some(Self::Copter),
                Some(3) => return Some(Self::Plane),
                Some(4) => return Some(Self::Tracker),
                Some(7) => return Some(Self::Sub),
                Some(12) => return Some(Self::Blimp),
                _ => {}
            }
        }

        // Older versions identify the firmware in the startup MSG banner.
        let messages = &log.table("MSG")?.column("Message")?.data;
        (0..messages.len()).find_map(|row| {
            let banner = messages.get_str(row)?.split_whitespace().next()?;
            match banner {
                "ArduRover" | "APM:Rover" => Some(Self::Rover),
                "ArduCopter" | "APM:Copter" => Some(Self::Copter),
                "ArduPlane" | "APM:Plane" => Some(Self::Plane),
                "AntennaTracker" => Some(Self::Tracker),
                "ArduSub" => Some(Self::Sub),
                "Blimp" => Some(Self::Blimp),
                _ => None,
            }
        })
    }

    fn mode_name(self, mode: u8) -> Option<&'static str> {
        Some(match (self, mode) {
            (Self::Copter | Self::Sub, 0) | (Self::Plane, 2) => "Stabilize",
            (Self::Copter | Self::Sub | Self::Rover, 1) | (Self::Plane, 4) => "Acro",
            (Self::Copter | Self::Sub, 2) => "Alt Hold",
            (Self::Copter | Self::Sub, 3) | (Self::Plane | Self::Rover | Self::Tracker, 10) => {
                "Auto"
            }
            (Self::Copter | Self::Sub | Self::Tracker, 4) | (Self::Plane | Self::Rover, 15) => {
                "Guided"
            }
            (Self::Copter | Self::Rover, 5) | (Self::Plane, 12) | (Self::Blimp, 3) => "Loiter",
            (Self::Copter, 6) | (Self::Plane | Self::Rover, 11) | (Self::Blimp, 4) => "RTL",
            (Self::Copter | Self::Sub, 7) | (Self::Plane, 1) | (Self::Rover, 9) => "Circle",
            (Self::Copter, 9) | (Self::Blimp, 0) => "Land",
            (Self::Copter, 11) => "Drift",
            (Self::Copter, 13) => "Sport",
            (Self::Copter, 14) => "Flip",
            (Self::Copter, 15) | (Self::Plane, 8) => "Autotune",
            (Self::Copter | Self::Sub, 16) => "PosHold",
            (Self::Copter, 17) => "Brake",
            (Self::Copter, 18) => "Throw",
            (Self::Copter, 19) | (Self::Plane, 14) => "Avoid ADS-B",
            (Self::Copter, 20) => "Guided NoGPS",
            (Self::Copter, 21) | (Self::Rover, 12) => "Smart RTL",
            (Self::Copter, 22) => "FlowHold",
            (Self::Copter, 23) | (Self::Rover, 6) => "Follow",
            (Self::Copter, 24) => "ZigZag",
            (Self::Copter, 25) => "System ID",
            (Self::Copter, 26) => "Autorotate",
            (Self::Copter, 27) => "Auto RTL",
            (Self::Copter, 28) => "Turtle",
            (Self::Plane | Self::Rover | Self::Tracker, 0) | (Self::Sub, 19) | (Self::Blimp, 1) => {
                "Manual"
            }
            (Self::Plane, 3) => "Training",
            (Self::Plane, 5) => "FBWA",
            (Self::Plane, 6) => "FBWB",
            (Self::Plane, 7) => "Cruise",
            (Self::Plane, 13) => "Takeoff",
            (Self::Plane | Self::Rover | Self::Tracker, 16) => "Initializing",
            (Self::Plane, 17) => "QStabilize",
            (Self::Plane, 18) => "QHover",
            (Self::Plane, 19) => "QLoiter",
            (Self::Plane, 20) => "QLand",
            (Self::Plane, 21) => "QRTL",
            (Self::Plane, 22) => "QAutotune",
            (Self::Plane, 23) => "QAcro",
            (Self::Plane, 24) => "Thermal",
            (Self::Plane, 25) => "Loiter Alt QLand",
            (Self::Plane, 26) => "AutoLand",
            (Self::Plane, 27) => "Glide",
            (Self::Rover, 3) => "Steering",
            (Self::Rover, 4) | (Self::Blimp, 6) => "Hold",
            (Self::Rover, 7) => "Simple",
            (Self::Rover, 8) => "Dock",
            (Self::Sub, 9) => "Surface",
            (Self::Sub, 20) => "Motor Detect",
            (Self::Sub, 21) => "SurfTrak",
            (Self::Tracker, 1) => "Stop",
            (Self::Tracker, 2) => "Scan",
            (Self::Tracker, 3) => "Servo Test",
            (Self::Blimp, 2) => "Velocity",
            (Self::Blimp, 5) => "Auto",
            (_, 30) => "Offboard",
            _ => return None,
        })
    }
}

pub(super) fn px4_mode_label(mode: u8, release: Option<(u8, u8)>) -> String {
    let name = match mode {
        0 => "Manual",
        1 => "Altitude",
        2 => "Position",
        3 => "Mission",
        4 => "Hold",
        5 => "Return",
        6 => "Position Slow",
        7 if release >= Some((1, 18)) => "Guided Course",
        8 if release >= Some((1, 17)) => "Altitude Cruise",
        8 if release.is_some_and(|v| v <= (1, 13)) => "Engine Failure Land",
        9 if release >= Some((1, 18)) => "Manual Parking",
        10 => "Acro",
        12 => "Descend",
        13 => "Termination",
        14 => "Offboard",
        15 => "Stabilized",
        17 => "Takeoff",
        18 => "Land",
        19 => "Follow Target",
        20 => "Precision Land",
        21 => "Orbit",
        22 => "VTOL Takeoff",
        23..=30 => return format!("External {}", mode - 22),
        _ => return format!("Mode {mode}"),
    };
    name.into()
}
