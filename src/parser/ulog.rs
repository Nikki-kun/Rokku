use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
};

use anyhow::{Context, Result};
use ulog_rs::{format_message::FormatMessage, info_message::Field, ULogParser, ULogValue};

use super::{flight_modes::px4_mode_label, pipeline::finish_parsed_log};
use crate::data::{FlightModeChange, LogInfoEntry, LogInfoKind, ParsedLog, Sample};

pub fn parse_ulog_columnar(path: &Path) -> Result<ParsedLog> {
    let file = File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    parse_ulog(BufReader::new(file))
}

fn parse_ulog(reader: impl Read) -> Result<ParsedLog> {
    let parser = ULogParser::parse_reader(normalize_double_arrays(reader)?)?;
    let mut series = HashMap::new();
    let mut skipped_timestamps = 0;

    for sub in parser.subscriptions().values() {
        let stream = if sub.multi_id == 0 {
            sub.message_name.clone()
        } else {
            format!("{}[{}]", sub.message_name, sub.multi_id)
        };
        // ulog-rs strips padding before appending values to the columns.
        let fields: Vec<_> = value_fields(&sub.format).collect();
        let timestamp_index = fields
            .iter()
            .position(|field| field.field_name == "timestamp");
        let Some(timestamps) = timestamp_index.and_then(|index| sub.data.get(index)) else {
            skipped_timestamps += sub.data.first().map_or(0, Vec::len);
            continue;
        };
        let mut outputs: Vec<_> = fields
            .iter()
            .map(|field| SeriesOutput::new(format!("{stream}.{}", field.field_name)))
            .collect();
        for (sample_index, timestamp) in timestamps.iter().enumerate() {
            let Some(time_ns) = ulog_value_to_timestamp_ns(timestamp) else {
                skipped_timestamps += 1;
                continue;
            };
            for (column_index, (field, values)) in fields.iter().zip(&sub.data).enumerate() {
                if Some(column_index) == timestamp_index {
                    continue;
                }
                if let Some(value) = values.get(sample_index) {
                    append_value(
                        &mut outputs[column_index],
                        value,
                        field,
                        parser.formats(),
                        time_ns,
                    );
                }
            }
        }
        for output in outputs {
            output.collect_into(&mut series);
        }
    }

    let mut info_entries: Vec<LogInfoEntry> = Vec::new();
    info_entries.push(LogInfoEntry {
        kind: LogInfoKind::Metadata,
        name: "log.format".to_string(),
        value: "PX4 ULog".to_string(),
    });

    for (key, info) in parser.info_messages() {
        info_entries.push(LogInfoEntry {
            kind: LogInfoKind::Metadata,
            name: key.clone(),
            value: ulog_value_to_text(info.raw_value()),
        });
    }

    for (key, param) in parser.initial_params() {
        info_entries.push(LogInfoEntry {
            kind: LogInfoKind::Parameter,
            name: key.clone(),
            value: ulog_value_to_text(&param.value),
        });
    }

    if skipped_timestamps > 0 {
        info_entries.push(LogInfoEntry {
            kind: LogInfoKind::Metadata,
            name: "messages.invalid_or_missing_timestamp".into(),
            value: skipped_timestamps.to_string(),
        });
    }
    let mut parsed = finish_parsed_log(series, info_entries);
    if let Some((origin_ns, _)) = parsed.source_time_range {
        parsed.flight_mode_changes = px4_mode_changes(&parser, origin_ns);
    }
    Ok(parsed)
}

fn px4_mode_changes(parser: &ULogParser<impl Read>, origin_ns: u64) -> Vec<FlightModeChange> {
    let Some(status) = parser
        .subscriptions()
        .values()
        .find(|sub| sub.message_name == "vehicle_status" && sub.multi_id == 0)
    else {
        return Vec::new();
    };
    let column = |name| {
        value_fields(&status.format)
            .position(|field| field.field_name == name)
            .and_then(|index| status.data.get(index))
    };
    let (Some(timestamps), Some(modes)) = (column("timestamp"), column("nav_state")) else {
        return Vec::new();
    };
    let activations = column("nav_state_timestamp");
    let release = parser
        .info_messages()
        .get("ver_sw_release")
        .and_then(|info| {
            let ULogValue::UInt32(version) = info.raw_value() else {
                return None;
            };
            let [major, minor, ..] = version.to_be_bytes();
            Some((major, minor))
        });
    let mut samples: Vec<_> = timestamps
        .iter()
        .zip(modes)
        .enumerate()
        .filter_map(|(index, (time, mode))| {
            let time_ns = ulog_value_to_timestamp_ns(time)?;
            let ULogValue::UInt8(mode) = *mode else {
                return None;
            };
            let activation = activations
                .and_then(|values| values.get(index))
                .and_then(ulog_value_to_timestamp_ns);
            Some((time_ns, mode, activation))
        })
        .collect();
    samples.sort_by_key(|&(time_ns, _, _)| time_ns);

    let mut previous = None;
    let mut changes = Vec::new();
    for (time_ns, mode, activation) in samples {
        let last = previous.replace((time_ns, mode));
        if last.is_some_and(|(_, last_mode)| last_mode == mode) {
            continue;
        }
        // A missing, unset, or stale activation timestamp falls back to the status sample.
        let event_ns = activation
            .filter(|&time| {
                time > 0 && time <= time_ns && last.is_none_or(|(last, _)| time >= last)
            })
            .unwrap_or(time_ns);
        changes.push(FlightModeChange {
            time_ns: event_ns.saturating_sub(origin_ns),
            label: px4_mode_label(mode, release),
        });
    }
    changes
}

// ulog-rs 0.0.4 rejects double arrays. Expand their format declarations to
// indexed scalar fields with the same byte layout and the same chart names.
fn normalize_double_arrays(mut reader: impl Read) -> io::Result<impl Read> {
    let mut header = [0; 16];
    reader.read_exact(&mut header)?;
    let mut definitions = header.to_vec();
    if header[..7] == [0x55, 0x4c, 0x6f, 0x67, 0x01, 0x12, 0x35] && header[7] <= 1 {
        loop {
            let mut message_header = [0; 3];
            reader.read_exact(&mut message_header)?;
            let size = u16::from_le_bytes([message_header[0], message_header[1]]) as usize;
            let kind = message_header[2];
            if kind == b'A' {
                definitions.extend(message_header);
                break;
            }
            let mut payload = vec![0; size];
            reader.read_exact(&mut payload)?;
            if kind == b'F' {
                if let Ok(format) = std::str::from_utf8(&payload) {
                    if let Some(expanded) = expand_double_arrays(format) {
                        payload = expanded.into_bytes();
                    }
                }
            }
            let length = u16::try_from(payload.len()).map_err(io::Error::other)?;
            definitions.extend(length.to_le_bytes());
            definitions.push(kind);
            definitions.extend(payload);
        }
    }
    Ok(io::Cursor::new(definitions).chain(reader))
}

fn expand_double_arrays(format: &str) -> Option<String> {
    if !format.contains("double[") {
        return None;
    }
    let (name, fields) = format.split_once(':')?;
    let mut expanded = format!("{name}:");
    for field in fields.split_terminator(';') {
        let mut parts = field.split_whitespace();
        let size = parts
            .next()
            .and_then(|kind| kind.strip_prefix("double[")?.strip_suffix(']'))
            .and_then(|size| size.parse::<u16>().ok());
        if let (Some(size), Some(name)) = (size, parts.next()) {
            for index in 0..size {
                use std::fmt::Write;
                write!(expanded, "double {name}[{index}];").unwrap();
            }
        } else {
            expanded.push_str(field);
            expanded.push(';');
        }
    }
    Some(expanded)
}

fn value_fields(format: &FormatMessage) -> impl Iterator<Item = &Field> {
    format
        .fields
        .iter()
        .filter(|field| !field.field_name.starts_with("_padding"))
}

fn ulog_value_to_timestamp_ns(value: &ULogValue) -> Option<u64> {
    let micros = match value {
        ULogValue::UInt64(micros) => *micros,
        ULogValue::Int64(micros) => u64::try_from(*micros).ok()?,
        _ => return None,
    };
    micros.checked_mul(1000)
}

struct SeriesOutput {
    path: String,
    samples: Vec<Sample>,
    children: Vec<SeriesOutput>,
}

impl SeriesOutput {
    fn new(path: String) -> Self {
        Self {
            path,
            samples: Vec::new(),
            children: Vec::new(),
        }
    }

    fn push(&mut self, time: u64, value: f64) {
        if value.is_finite() {
            self.samples.push((time, value));
        }
    }

    fn array_element(&mut self, index: usize) -> &mut Self {
        if index == self.children.len() {
            self.children
                .push(Self::new(format!("{}[{index}]", self.path)));
        }
        &mut self.children[index]
    }

    fn collect_into(self, series: &mut HashMap<String, Vec<Sample>>) {
        if !self.samples.is_empty() {
            match series.entry(self.path) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(self.samples);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().extend(self.samples)
                }
            }
        }
        for child in self.children {
            child.collect_into(series);
        }
    }
}

fn append_value(
    output: &mut SeriesOutput,
    value: &ULogValue,
    field: &Field,
    formats: &HashMap<String, FormatMessage>,
    time_ns: u64,
) {
    macro_rules! array {
        ($values:expr, $convert:expr) => {
            for (index, &value) in $values.iter().enumerate() {
                output.array_element(index).push(time_ns, $convert(value));
            }
        };
    }
    match value {
        ULogValue::Int8(x) => output.push(time_ns, *x as f64),
        ULogValue::UInt8(x) => output.push(time_ns, *x as f64),
        ULogValue::Int16(x) => output.push(time_ns, *x as f64),
        ULogValue::UInt16(x) => output.push(time_ns, *x as f64),
        ULogValue::Int32(x) => output.push(time_ns, *x as f64),
        ULogValue::UInt32(x) => output.push(time_ns, *x as f64),
        ULogValue::Int64(x) => output.push(time_ns, *x as f64),
        ULogValue::UInt64(x) => output.push(time_ns, *x as f64),
        ULogValue::Float(x) => output.push(time_ns, *x as f64),
        ULogValue::Double(x) => output.push(time_ns, *x),
        ULogValue::Bool(x) => output.push(time_ns, f64::from(*x)),
        ULogValue::Int8Array(values) => array!(values, |x| x as f64),
        ULogValue::UInt8Array(values) => array!(values, |x| x as f64),
        ULogValue::Int16Array(values) => array!(values, |x| x as f64),
        ULogValue::UInt16Array(values) => array!(values, |x| x as f64),
        ULogValue::Int32Array(values) => array!(values, |x| x as f64),
        ULogValue::UInt32Array(values) => array!(values, |x| x as f64),
        ULogValue::Int64Array(values) => array!(values, |x| x as f64),
        ULogValue::UInt64Array(values) => array!(values, |x| x as f64),
        ULogValue::FloatArray(values) => array!(values, |x| x as f64),
        ULogValue::DoubleArray(values) => array!(values, |x| x),
        ULogValue::BoolArray(values) => array!(values, f64::from),
        ULogValue::Message(values) => {
            if let Some(format) = formats.get(&field.field_type) {
                append_fields(output, values, format, formats, time_ns);
            }
        }
        ULogValue::MessageArray(messages) => {
            if let Some(format) = formats.get(&field.field_type) {
                for (index, values) in messages.iter().enumerate() {
                    append_fields(
                        output.array_element(index),
                        values,
                        format,
                        formats,
                        time_ns,
                    );
                }
            }
        }
        ULogValue::Char(_) | ULogValue::CharArray(_) => {}
    }
}

fn append_fields(
    parent: &mut SeriesOutput,
    values: &[ULogValue],
    format: &FormatMessage,
    formats: &HashMap<String, FormatMessage>,
    time_ns: u64,
) {
    if parent.children.is_empty() {
        parent.children.extend(
            value_fields(format)
                .map(|field| SeriesOutput::new(format!("{}.{}", parent.path, field.field_name))),
        );
    }
    for ((field, value), output) in value_fields(format).zip(values).zip(&mut parent.children) {
        append_value(output, value, field, formats, time_ns);
    }
}

fn ulog_value_to_text(v: &ULogValue) -> String {
    match v {
        ULogValue::Int8(x) => x.to_string(),
        ULogValue::UInt8(x) => x.to_string(),
        ULogValue::Int16(x) => x.to_string(),
        ULogValue::UInt16(x) => x.to_string(),
        ULogValue::Int32(x) => x.to_string(),
        ULogValue::UInt32(x) => x.to_string(),
        ULogValue::Int64(x) => x.to_string(),
        ULogValue::UInt64(x) => x.to_string(),
        ULogValue::Float(x) => format!("{:.6}", x),
        ULogValue::Double(x) => format!("{:.6}", x),
        ULogValue::Bool(x) => x.to_string(),
        ULogValue::Char(x) => x.to_string(),
        ULogValue::CharArray(s) => s.clone(),
        ULogValue::Int8Array(v) => format!("{:?}", v),
        ULogValue::UInt8Array(v) => format!("{:?}", v),
        ULogValue::Int16Array(v) => format!("{:?}", v),
        ULogValue::UInt16Array(v) => format!("{:?}", v),
        ULogValue::Int32Array(v) => format!("{:?}", v),
        ULogValue::UInt32Array(v) => format!("{:?}", v),
        ULogValue::Int64Array(v) => format!("{:?}", v),
        ULogValue::UInt64Array(v) => format!("{:?}", v),
        ULogValue::FloatArray(v) => format!("{:?}", v),
        ULogValue::DoubleArray(v) => format!("{:?}", v),
        ULogValue::BoolArray(v) => format!("{:?}", v),
        ULogValue::Message(v) => format!("{:?}", v),
        ULogValue::MessageArray(v) => format!("{:?}", v),
    }
}

#[cfg(test)]
mod tests {
    use crate::data::LogSource;

    use super::*;

    fn record(log: &mut Vec<u8>, kind: u8, bytes: &[u8]) {
        log.extend(u16::try_from(bytes.len()).unwrap().to_le_bytes());
        log.push(kind);
        log.extend(bytes);
    }

    #[test]
    fn keeps_instances_and_array_elements_and_reads_timestamp_before_values() {
        let mut bytes = vec![0x55, 0x4c, 0x6f, 0x67, 0x01, 0x12, 0x35, 1];
        bytes.extend(0u64.to_le_bytes());
        record(&mut bytes, b'B', &[0; 40]);
        record(
            &mut bytes,
            b'F',
            b"imu:uint16_t[2] axes;double[2] position;uint8_t _padding[1];uint64_t timestamp;",
        );
        for (instance, id, axes, time) in [(0u8, 1u16, [10u16, 20], 100u64), (1, 2, [30, 40], 200)]
        {
            let mut subscription = vec![instance];
            subscription.extend(id.to_le_bytes());
            subscription.extend(b"imu");
            record(&mut bytes, b'A', &subscription);
            let mut data = id.to_le_bytes().to_vec();
            data.extend(axes.into_iter().flat_map(u16::to_le_bytes));
            data.extend((f64::from(id) + 0.25).to_le_bytes());
            data.extend((f64::from(id) + 0.5).to_le_bytes());
            data.push(0);
            data.extend(time.to_le_bytes());
            record(&mut bytes, b'D', &data);
        }
        let log = parse_ulog(bytes.as_slice()).unwrap();
        assert_eq!(log.origin_ns(), Some(100_000));
        assert_eq!(log.duration_ns(), Some(100_000));
        assert_eq!(
            log.query_series("imu.axes[0]", 0..=u64::MAX, 10).unwrap(),
            [(0, 10.0)]
        );
        assert_eq!(
            log.query_series("imu.axes[1]", 0..=u64::MAX, 10).unwrap(),
            [(0, 20.0)]
        );
        assert_eq!(
            log.query_series("imu[1].axes[0]", 0..=u64::MAX, 10)
                .unwrap(),
            [(100_000, 30.0)]
        );
        assert_eq!(
            log.query_series("imu[1].axes[1]", 0..=u64::MAX, 10)
                .unwrap(),
            [(100_000, 40.0)]
        );
        assert_eq!(log.sample_at("imu.position[0]", 0), Some(1.25));
        assert_eq!(log.sample_at("imu[1].position[1]", 100_000), Some(2.5));
    }

    #[test]
    fn marks_px4_active_mode_changes_at_their_activation_time() {
        let mut bytes = vec![0x55, 0x4c, 0x6f, 0x67, 0x01, 0x12, 0x35, 1];
        bytes.extend(0u64.to_le_bytes());
        record(&mut bytes, b'B', &[0; 40]);
        record(
            &mut bytes,
            b'F',
            b"vehicle_status:uint64_t timestamp;uint64_t nav_state_timestamp;uint8_t nav_state;uint8_t nav_state_user_intention;",
        );
        record(&mut bytes, b'A', b"\x00\x01\x00vehicle_status");
        for (time, activation, mode) in [
            (100u64, 90u64, 15u8),
            (200, 90, 15),
            (310, 285, 14),
            (400, 285, 14),
            (500, 285, 2),
            (600, 0, 99),
        ] {
            let mut data = 1u16.to_le_bytes().to_vec();
            data.extend(time.to_le_bytes());
            data.extend(activation.to_le_bytes());
            data.extend([mode, 3]);
            record(&mut bytes, b'D', &data);
        }
        let log = parse_ulog(bytes.as_slice()).unwrap();
        let changes: Vec<_> = log
            .flight_mode_changes()
            .iter()
            .map(|change| (change.time_ns, change.label.as_str()))
            .collect();
        assert_eq!(
            changes,
            [
                (0, "Stabilized"),
                (185_000, "Offboard"),
                (400_000, "Position"),
                (500_000, "Mode 99"),
            ]
        );
    }
}
