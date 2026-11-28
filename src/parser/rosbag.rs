mod schema;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, ensure, Context, Result};
use mcapdecode_core::{TopicDecoder, Value};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

use crate::data::images::{FrameFormat, ImageRecordingBuilder, RawLayout};
use crate::data::{LogInfoEntry, LogInfoKind, ParsedLog, Sample};

use super::pipeline::finish_parsed_log;
use schema::Definitions;

const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_ARRAY_ELEMENTS: usize = 128;

#[derive(Deserialize)]
struct MetadataFile {
    rosbag2_bagfile_information: BagMetadata,
}

#[derive(Deserialize)]
struct BagMetadata {
    #[serde(default = "default_metadata_version")]
    version: u32,
    storage_identifier: String,
    #[serde(default)]
    relative_file_paths: Vec<PathBuf>,
    #[serde(default)]
    files: Vec<BagFile>,
    #[serde(default)]
    topics_with_message_count: Vec<TopicMetadataEntry>,
    #[serde(default)]
    compression_format: String,
    #[serde(default)]
    compression_mode: String,
}

fn default_metadata_version() -> u32 {
    4
}

#[derive(Deserialize)]
struct BagFile {
    path: PathBuf,
}

#[derive(Deserialize)]
struct TopicMetadataEntry {
    topic_metadata: TopicMetadata,
}

#[derive(Deserialize)]
struct TopicMetadata {
    name: String,
    #[serde(rename = "type")]
    message_type: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Compression {
    None,
    File,
    Message,
}

pub(super) fn parse_rosbag(path: &Path) -> Result<ParsedLog> {
    let file = File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    let MetadataFile {
        rosbag2_bagfile_information: metadata,
    } = serde_yaml_ng::from_reader(BufReader::new(file))
        .with_context(|| format!("Invalid ROS 2 bag metadata in {}", path.display()))?;

    let directory = path.parent().context("Missing ROS 2 bag directory")?;
    let storage = metadata.storage_identifier.as_str();
    ensure!(
        matches!(storage, "mcap" | "sqlite3"),
        "Unsupported ROS 2 bag storage: {storage}"
    );
    let compression = match (
        metadata.compression_mode.to_ascii_lowercase().as_str(),
        metadata.compression_format.as_str(),
    ) {
        ("" | "none", _) => Compression::None,
        ("file", "zstd") => Compression::File,
        ("message", "zstd") => Compression::Message,
        (mode, format) => bail!("Unsupported ROS 2 bag compression: {mode} ({format})"),
    };

    let files = metadata.storage_files(directory)?;
    let definitions = Definitions::new(directory);
    let mut bag = Bag::default();
    let declared_types: HashMap<_, _> = metadata
        .topics_with_message_count
        .iter()
        .map(|entry| {
            let topic = &entry.topic_metadata;
            (topic.name.as_str(), topic.message_type.as_str())
        })
        .collect();
    for file in &files {
        let result = match storage {
            "mcap" => read_mcap(file, compression, &definitions, &declared_types, &mut bag),
            _ => read_sqlite(file, compression, &definitions, &mut bag),
        };
        result.with_context(|| format!("Could not read ROS 2 bag part {}", file.display()))?;
    }

    Ok(bag.finish(storage, &files))
}

impl BagMetadata {
    fn storage_files(&self, directory: &Path) -> Result<Vec<PathBuf>> {
        let paths: Vec<&Path> = if self.relative_file_paths.is_empty() {
            self.files.iter().map(|file| file.path.as_path()).collect()
        } else {
            self.relative_file_paths
                .iter()
                .map(PathBuf::as_path)
                .collect()
        };
        ensure!(!paths.is_empty(), "ROS 2 metadata lists no storage files");

        let mut seen = HashSet::new();
        let mut files = Vec::new();
        for path in paths {
            let mut resolved = directory.join(path);
            // Metadata v1–v3 can prefix relative paths with the original bag directory.
            if self.version < 4 && path.is_relative() && !resolved.is_file() {
                let mut components = path.components();
                if matches!(components.next(), Some(std::path::Component::Normal(_))) {
                    let moved = directory.join(components.as_path());
                    if moved.is_file() {
                        resolved = moved;
                    }
                }
            }
            ensure!(
                resolved.is_file(),
                "ROS 2 bag part is missing: {}",
                resolved.display()
            );
            let canonical = resolved.canonicalize().with_context(|| {
                format!("Could not resolve ROS 2 bag part {}", resolved.display())
            })?;
            if seen.insert(canonical) {
                files.push(resolved);
            }
        }
        Ok(files)
    }
}

fn read_mcap(
    path: &Path,
    compression: Compression,
    definitions: &Definitions,
    declared_types: &HashMap<&str, &str>,
    bag: &mut Bag,
) -> Result<()> {
    let file = BufReader::new(File::open(path)?);
    let source: Box<dyn Read> = if compression == Compression::File {
        Box::new(zstd::stream::Decoder::with_buffer(file)?)
    } else {
        Box::new(file)
    };
    let options =
        mcap::sans_io::LinearReaderOptions::default().with_record_length_limit(256 * 1024 * 1024);
    let mut channels = HashMap::new();
    for message in mcap::io::MessageReader::new_with_options(source, options) {
        let message = message?;
        let channel = &message.channel;
        let message_type = channel
            .schema
            .as_ref()
            .map(|schema| schema.name.as_str())
            .or_else(|| declared_types.get(channel.topic.as_str()).copied());
        let decoder = channels.entry(channel.id).or_insert_with(|| {
            let embedded = channel
                .schema
                .as_ref()
                .map(|schema| (schema.encoding.as_str(), schema.data.as_ref()));
            make_decoder(
                &channel.message_encoding,
                message_type,
                embedded,
                definitions,
            )
        });
        bag.read_message(
            &channel.topic,
            message_type,
            message.log_time,
            &message.data,
            decoder,
            compression,
        );
    }
    Ok(())
}

fn read_sqlite(
    path: &Path,
    compression: Compression,
    definitions: &Definitions,
    bag: &mut Bag,
) -> Result<()> {
    // SQLite requires random access. Keep a decompressed copy for this part only.
    let temp = if compression == Compression::File {
        let mut temp = tempfile::NamedTempFile::new()?;
        let mut decoder = zstd::stream::read::Decoder::new(File::open(path)?)?;
        io::copy(&mut decoder, &mut temp)?;
        Some(temp)
    } else {
        None
    };
    let path = temp.as_ref().map_or(path, |file| file.path());
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

    let mut embedded = HashMap::new();
    let has_definitions: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'message_definitions')",
        [],
        |row| row.get(0),
    )?;
    if has_definitions {
        let mut statement = connection.prepare("SELECT topic_type, encoding, encoded_message_definition FROM message_definitions ORDER BY id")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let encoding: String = row.get(1)?;
            let data = row.get_ref(2)?.as_bytes()?;
            if !data.is_empty() {
                embedded
                    .entry(name)
                    .or_insert_with(|| (encoding, data.to_vec()));
            }
        }
    }

    let mut topics = HashMap::new();
    let mut statement =
        connection.prepare("SELECT id, name, type, serialization_format FROM topics")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let topic: String = row.get(1)?;
        let message_type: String = row.get(2)?;
        let encoding: String = row.get(3)?;
        let embedded = embedded
            .get(&message_type)
            .map(|(format, data)| (format.as_str(), data.as_slice()));
        let decoder = make_decoder(&encoding, Some(&message_type), embedded, definitions);
        topics.insert(id, (topic, message_type, decoder));
    }

    let mut statement = connection.prepare("SELECT topic_id, timestamp, data FROM messages")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let (topic, message_type, decoder) = topics
            .get(&id)
            .with_context(|| format!("Message references missing SQLite topic ID {id}"))?;
        let timestamp: u64 = row.get(1)?;
        let data = row.get_ref(2)?.as_blob()?;
        bag.read_message(
            topic,
            Some(message_type),
            timestamp,
            data,
            decoder,
            compression,
        );
    }
    Ok(())
}

type Decoder = Result<Box<dyn TopicDecoder>, String>;

fn make_decoder(
    encoding: &str,
    message_type: Option<&str>,
    embedded: Option<(&str, &[u8])>,
    definitions: &Definitions,
) -> Decoder {
    if encoding != "cdr" {
        return Err(format!("Unsupported serialization: {encoding}"));
    }
    let message_type = message_type.ok_or("Missing ROS 2 message type")?;
    definitions
        .decoder(message_type, embedded)
        .map_err(|err| format!("{err:#}"))
}

enum ImageMessage {
    Raw,
    Compressed,
}

impl ImageMessage {
    fn for_type(message_type: Option<&str>) -> Option<Self> {
        match message_type? {
            "sensor_msgs/msg/Image" | "sensor_msgs/Image" => Some(Self::Raw),
            "sensor_msgs/msg/CompressedImage" | "sensor_msgs/CompressedImage" => {
                Some(Self::Compressed)
            }
            _ => None,
        }
    }

    fn frame(&self, value: &Value) -> Result<FrameFormat> {
        match self {
            Self::Raw => Ok(FrameFormat::Raw(RawLayout::new(
                value.get("width")?.try_u32()?,
                value.get("height")?.try_u32()?,
                value.get("step")?.try_u32()?,
                value.get("encoding")?.try_str()?,
                value.get("is_bigendian")?.try_u8()? != 0,
                value.get("data")?.try_bytes()?.len(),
            )?)),
            Self::Compressed => FrameFormat::compressed(value.get("data")?.try_bytes()?),
        }
    }
}

#[derive(Default)]
struct TopicStats {
    messages: u64,
    skipped: u64,
    first_error: Option<String>,
    unavailable_frames: u64,
    first_frame_error: Option<String>,
}

#[derive(Default)]
struct Bag {
    series: HashMap<String, Vec<Sample>>,
    topics: BTreeMap<(String, String), TopicStats>,
    time_range: Option<(u64, u64)>,
    arrays_truncated: bool,
    images: ImageRecordingBuilder,
}

impl Bag {
    fn read_message(
        &mut self,
        topic: &str,
        message_type: Option<&str>,
        timestamp: u64,
        data: &[u8],
        decoder: &Decoder,
        compression: Compression,
    ) {
        self.time_range = Some(
            self.time_range
                .map_or((timestamp, timestamp), |(start, end)| {
                    (start.min(timestamp), end.max(timestamp))
                }),
        );
        let stats = self
            .topics
            .entry((
                topic.to_owned(),
                message_type.unwrap_or("unknown").to_owned(),
            ))
            .or_default();
        stats.messages += 1;

        let decoded = decoder
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))
            .and_then(|decoder| {
                let inflated;
                let data = if compression == Compression::Message {
                    inflated = zstd::bulk::decompress(data, MAX_MESSAGE_BYTES)?;
                    inflated.as_slice()
                } else {
                    data
                };
                ensure!(
                    data.len() <= MAX_MESSAGE_BYTES,
                    "ROS 2 message exceeds 64 MiB"
                );
                ensure!(
                    data.starts_with(&[0, 1]),
                    "Unsupported CDR encapsulation (expected little-endian CDR1)"
                );
                Ok(decoder.decode(data)?)
            });
        match decoded {
            Ok(value) => {
                let image_message = ImageMessage::for_type(message_type);
                if let Some(image_message) = &image_message {
                    let result = (|| -> Result<()> {
                        let format = image_message.frame(&value)?;
                        let pixels = value.get("data")?.try_bytes()?;
                        self.images.push(topic, timestamp, format, pixels)
                    })();
                    if let Err(error) = result {
                        stats.unavailable_frames += 1;
                        if stats.first_frame_error.is_none() {
                            stats.first_frame_error = Some(format!("{error:#}"));
                        }
                    }
                }
                self.add_value(
                    &mut topic.to_owned(),
                    timestamp,
                    &value,
                    image_message.is_some(),
                );
            }
            Err(error) => {
                stats.skipped += 1;
                if stats.first_error.is_none() {
                    stats.first_error = Some(format!("{error:#}"));
                }
            }
        }
    }

    fn add_value(&mut self, path: &mut String, timestamp: u64, value: &Value, omit_pixels: bool) {
        use std::fmt::Write;

        let prefix_len = path.len();
        match value {
            Value::Struct(value) => {
                if let Ok(fields) = value.fields() {
                    for (name, field) in fields {
                        if omit_pixels && name == "data" {
                            continue;
                        }
                        path.push('.');
                        path.push_str(name);
                        self.add_value(path, timestamp, field, false);
                        path.truncate(prefix_len);
                    }
                }
            }
            Value::List(values) | Value::Array(values) => {
                self.arrays_truncated |= values.len() > MAX_ARRAY_ELEMENTS;
                for (index, item) in values.iter().take(MAX_ARRAY_ELEMENTS).enumerate() {
                    let _ = write!(path, "[{index}]");
                    self.add_value(path, timestamp, item, false);
                    path.truncate(prefix_len);
                }
            }
            Value::Uint8List(values) => {
                self.arrays_truncated |= values.len() > MAX_ARRAY_ELEMENTS;
                for (index, item) in values.iter().take(MAX_ARRAY_ELEMENTS).enumerate() {
                    let _ = write!(path, "[{index}]");
                    self.add_sample(path, timestamp, f64::from(*item));
                    path.truncate(prefix_len);
                }
            }
            Value::Bool(value) => self.add_sample(path, timestamp, f64::from(u8::from(*value))),
            value => {
                if let Ok(value) = value.try_lossy_f64() {
                    self.add_sample(path, timestamp, value);
                }
            }
        }
    }

    fn add_sample(&mut self, name: &str, timestamp: u64, value: f64) {
        if value.is_finite() {
            if let Some(series) = self.series.get_mut(name) {
                series.push((timestamp, value));
            } else {
                self.series
                    .insert(name.to_owned(), vec![(timestamp, value)]);
            }
        }
    }

    fn finish(self, storage: &str, files: &[PathBuf]) -> ParsedLog {
        let mut entries = vec![
            info("log.format", format!("ROS 2 bag ({storage})")),
            info("bag.files", files.len().to_string()),
            info(
                "bag.messages",
                self.topics
                    .values()
                    .map(|topic| topic.messages)
                    .sum::<u64>()
                    .to_string(),
            ),
        ];
        let skipped = self.topics.values().map(|topic| topic.skipped).sum::<u64>();
        if skipped > 0 {
            entries.push(info("bag.skipped_messages", skipped.to_string()));
        }
        if self.arrays_truncated {
            entries.push(info(
                "bag.chart_array_limit",
                MAX_ARRAY_ELEMENTS.to_string(),
            ));
        }
        for ((name, message_type), topic) in self.topics {
            entries.push(info(
                format!("topic {name} ({message_type})"),
                topic.messages.to_string(),
            ));
            if let Some(error) = topic.first_error {
                entries.push(info(
                    format!("topic {name} ({message_type}) skipped"),
                    format!("{}: {error}", topic.skipped),
                ));
            }
            if let Some(error) = topic.first_frame_error {
                entries.push(info(
                    format!("topic {name} ({message_type}) unavailable frames"),
                    format!("{}: {error}", topic.unavailable_frames),
                ));
            }
        }
        let mut parsed = finish_parsed_log(self.series, entries);
        parsed.source_time_range = self.time_range;
        if let Some((start, end)) = self.time_range {
            parsed.image_recording = self.images.finish(start, end).map(Arc::new);
        }
        parsed
    }
}

fn info(name: impl Into<String>, value: String) -> LogInfoEntry {
    LogInfoEntry {
        kind: LogInfoKind::Metadata,
        name: name.into(),
        value,
    }
}

#[cfg(test)]
mod tests;
