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
    }
}
