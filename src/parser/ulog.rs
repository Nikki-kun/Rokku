use std::{collections::HashMap, fs::File, io::BufReader, path::Path};

use anyhow::{Context, Result};
use ulog_rs::{format_message::FormatMessage, info_message::Field, ULogParser, ULogValue};

use super::pipeline::finish_parsed_log;
use crate::data::{LogInfoEntry, LogInfoKind, ParsedLog, Sample};

pub fn parse_ulog_columnar(path: &Path) -> Result<ParsedLog> {
    let file = File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    parse_ulog(BufReader::new(file))
}

fn parse_ulog(reader: impl std::io::Read) -> Result<ParsedLog> {
    let parser = ULogParser::parse_reader(reader)?;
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
                        &mut series,
                        format!("{stream}.{}", field.field_name),
                        value,
                        field,
                        parser.formats(),
                        time_ns,
                    );
                }
            }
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
    Ok(finish_parsed_log(series, info_entries))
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

fn append_value(
    series: &mut HashMap<String, Vec<Sample>>,
    path: String,
    value: &ULogValue,
    field: &Field,
    formats: &HashMap<String, FormatMessage>,
    time_ns: u64,
) {
    let mut push = |name, value: f64| {
        if value.is_finite() {
            series.entry(name).or_default().push((time_ns, value));
        }
    };
    macro_rules! array {
        ($values:expr, $convert:expr) => {
            for (index, &value) in $values.iter().enumerate() {
                push(format!("{path}[{index}]"), $convert(value));
            }
        };
    }
    match value {
        ULogValue::Int8(x) => push(path, *x as f64),
        ULogValue::UInt8(x) => push(path, *x as f64),
        ULogValue::Int16(x) => push(path, *x as f64),
        ULogValue::UInt16(x) => push(path, *x as f64),
        ULogValue::Int32(x) => push(path, *x as f64),
        ULogValue::UInt32(x) => push(path, *x as f64),
        ULogValue::Int64(x) => push(path, *x as f64),
        ULogValue::UInt64(x) => push(path, *x as f64),
        ULogValue::Float(x) => push(path, *x as f64),
        ULogValue::Double(x) => push(path, *x),
        ULogValue::Bool(x) => push(path, f64::from(*x)),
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
                append_fields(series, &path, values, format, formats, time_ns);
            }
        }
        ULogValue::MessageArray(messages) => {
            if let Some(format) = formats.get(&field.field_type) {
                for (index, values) in messages.iter().enumerate() {
                    append_fields(
                        series,
                        &format!("{path}[{index}]"),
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
    series: &mut HashMap<String, Vec<Sample>>,
    parent: &str,
    values: &[ULogValue],
    format: &FormatMessage,
    formats: &HashMap<String, FormatMessage>,
    time_ns: u64,
) {
    for (field, value) in value_fields(format).zip(values) {
        append_value(
            series,
            format!("{parent}.{}", field.field_name),
            value,
            field,
            formats,
            time_ns,
        );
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
            b"imu:uint16_t[2] axes;uint8_t _padding[1];uint64_t timestamp;",
        );
        for (instance, id, axes, time) in [(0u8, 1u16, [10u16, 20], 100u64), (1, 2, [30, 40], 200)]
        {
            let mut subscription = vec![instance];
            subscription.extend(id.to_le_bytes());
            subscription.extend(b"imu");
            record(&mut bytes, b'A', &subscription);
            let mut data = id.to_le_bytes().to_vec();
            data.extend(axes.into_iter().flat_map(u16::to_le_bytes));
            data.push(0);
            data.extend(time.to_le_bytes());
            record(&mut bytes, b'D', &data);
        }
        let log = parse_ulog(bytes.as_slice()).unwrap();
        assert_eq!(log.origin_ns(), Some(100_000));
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
    }
}
