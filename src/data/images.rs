use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::sync::Mutex;

use anyhow::{bail, ensure, Context, Result};

const MAX_DIMENSION: u32 = 8192;
const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub struct ImageRecording {
    file: Mutex<File>,
    tracks: Vec<ImageTrack>,
    duration_ns: u64,
}

impl ImageRecording {
    pub fn tracks(&self) -> &[ImageTrack] {
        &self.tracks
    }

    pub fn duration_ns(&self) -> u64 {
        self.duration_ns
    }

    pub fn read_frame(&self, track: usize, frame: usize) -> Result<ImageFrame> {
        let frame = self
            .tracks
            .get(track)
            .and_then(|track| track.frames.get(frame))
            .context("Image frame is outside the recording")?;
        let mut bytes = vec![0; frame.len];
        {
            let mut file = self
                .file
                .lock()
                .map_err(|_| anyhow::anyhow!("Image cache is unavailable"))?;
            file.seek(SeekFrom::Start(frame.offset))?;
            file.read_exact(&mut bytes)?;
        }
        frame.format.decode(bytes)
    }
}

#[derive(Debug)]
pub struct ImageTrack {
    pub topic: String,
    frames: Vec<FrameIndex>,
}

impl ImageTrack {
    /// Use the last frame recorded at or before the cursor, without interpolation.
    pub fn frame_at(&self, time_ns: u64) -> Option<usize> {
        self.frames
            .partition_point(|frame| frame.time_ns <= time_ns)
            .checked_sub(1)
    }

    pub fn frame_time_ns(&self, index: usize) -> Option<u64> {
        self.frames.get(index).map(|frame| frame.time_ns)
    }
}

#[derive(Debug)]
pub struct ImageFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
struct FrameIndex {
    time_ns: u64,
    offset: u64,
    len: usize,
    format: FrameFormat,
}

#[derive(Default)]
pub(crate) struct ImageRecordingBuilder {
    file: Option<File>,
    tracks: BTreeMap<String, Vec<FrameIndex>>,
}

impl ImageRecordingBuilder {
    pub(crate) fn push(
        &mut self,
        topic: &str,
        time_ns: u64,
        format: FrameFormat,
        bytes: &[u8],
    ) -> Result<()> {
        if self.file.is_none() {
            self.file = Some(tempfile::tempfile().context("Could not create the image cache")?);
        }
        let file = self.file.as_mut().unwrap();
        let offset = file.stream_position()?;
        file.write_all(bytes)
            .context("Could not write to the image cache")?;
        if let Some(track) = self.tracks.get_mut(topic) {
            track.push(FrameIndex {
                time_ns,
                offset,
                len: bytes.len(),
                format,
            });
        } else {
            self.tracks.insert(
                topic.to_owned(),
                vec![FrameIndex {
                    time_ns,
                    offset,
                    len: bytes.len(),
                    format,
                }],
            );
        }
        Ok(())
    }

    pub(crate) fn finish(self, start_ns: u64, end_ns: u64) -> Option<ImageRecording> {
        if self.tracks.is_empty() {
            return None;
        }
        let tracks = self
            .tracks
            .into_iter()
            .map(|(topic, mut frames)| {
                frames.sort_by_key(|frame| frame.time_ns);
                for frame in &mut frames {
                    frame.time_ns -= start_ns;
                }
                ImageTrack { topic, frames }
            })
            .collect();
        Some(ImageRecording {
            file: Mutex::new(self.file?),
            tracks,
            duration_ns: end_ns - start_ns,
        })
    }
}

#[derive(Debug)]
pub(crate) enum FrameFormat {
    Raw(RawLayout),
    Compressed(image::ImageFormat),
}

impl FrameFormat {
    pub(crate) fn compressed(data: &[u8]) -> Result<Self> {
        match image::guess_format(data)? {
            format @ (image::ImageFormat::Jpeg | image::ImageFormat::Png) => {
                Ok(Self::Compressed(format))
            }
            format => bail!("Unsupported compressed image format: {format:?}"),
        }
    }

    fn decode(&self, data: Vec<u8>) -> Result<ImageFrame> {
        match self {
            Self::Raw(layout) => Ok(layout.decode(&data)),
            Self::Compressed(format) => {
                let source = Cursor::new(data.as_slice());
                let dimensions =
                    image::io::Reader::with_format(source, *format).into_dimensions()?;
                rgba_len(dimensions.0, dimensions.1)?;
                let mut reader = image::io::Reader::with_format(Cursor::new(data), *format);
                let mut limits = image::io::Limits::default();
                limits.max_image_width = Some(MAX_DIMENSION);
                limits.max_image_height = Some(MAX_DIMENSION);
                limits.max_alloc = Some(MAX_RGBA_BYTES as u64);
                reader.limits(limits);
                let image = reader.decode()?.into_rgba8();
                Ok(ImageFrame {
                    width: image.width(),
                    height: image.height(),
                    rgba: image.into_raw(),
                })
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Pixels {
    Mono,
    Mono16 { big_endian: bool },
    Rgb,
    Bgr,
    Rgba,
    Bgra,
}

impl Pixels {
    fn bytes(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Mono16 { .. } => 2,
            Self::Rgb | Self::Bgr => 3,
            Self::Rgba | Self::Bgra => 4,
        }
    }

    fn rgba(self, pixel: &[u8]) -> [u8; 4] {
        match self {
            Self::Mono => [pixel[0], pixel[0], pixel[0], 255],
            Self::Mono16 { big_endian } => {
                let high = pixel[usize::from(!big_endian)];
                [high, high, high, 255]
            }
            Self::Rgb => [pixel[0], pixel[1], pixel[2], 255],
            Self::Bgr => [pixel[2], pixel[1], pixel[0], 255],
            Self::Rgba => [pixel[0], pixel[1], pixel[2], pixel[3]],
            Self::Bgra => [pixel[2], pixel[1], pixel[0], pixel[3]],
        }
    }
}

#[derive(Debug)]
pub(crate) struct RawLayout {
    width: u32,
    height: u32,
    stride: usize,
    pixels: Pixels,
}

impl RawLayout {
    pub(crate) fn new(
        width: u32,
        height: u32,
        stride: u32,
        encoding: &str,
        big_endian: bool,
        size: usize,
    ) -> Result<Self> {
        let pixels = match encoding {
            "mono8" | "8UC1" => Pixels::Mono,
            "mono16" => Pixels::Mono16 { big_endian },
            "rgb8" => Pixels::Rgb,
            "bgr8" => Pixels::Bgr,
            "rgba8" => Pixels::Rgba,
            "bgra8" => Pixels::Bgra,
            _ => bail!("Unsupported ROS 2 image encoding: {encoding}"),
        };
        rgba_len(width, height)?;
        let stride = stride as usize;
        ensure!(
            stride >= width as usize * pixels.bytes(),
            "Image row is shorter than its width"
        );
        ensure!(
            stride.checked_mul(height as usize) == Some(size),
            "Image data size does not match its stride and height"
        );
        Ok(Self {
            width,
            height,
            stride,
            pixels,
        })
    }

    fn decode(&self, bytes: &[u8]) -> ImageFrame {
        let mut rgba = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        let pixel_size = self.pixels.bytes();
        for row in bytes.chunks_exact(self.stride) {
            for pixel in row[..self.width as usize * pixel_size].chunks_exact(pixel_size) {
                rgba.extend_from_slice(&self.pixels.rgba(pixel));
            }
        }
        ImageFrame {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

fn rgba_len(width: u32, height: u32) -> Result<usize> {
    ensure!(
        (1..=MAX_DIMENSION).contains(&width) && (1..=MAX_DIMENSION).contains(&height),
        "Unsupported frame dimensions {width} × {height}"
    );
    let len = width as usize * height as usize * 4;
    ensure!(len <= MAX_RGBA_BYTES, "Decoded image exceeds 64 MiB");
    Ok(len)
}
