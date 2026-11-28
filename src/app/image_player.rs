use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use iced::widget::image::Handle;
use iced::Task;
use rokku::data::ImageRecording;

use super::Message;

#[derive(Debug, Clone)]
pub struct LoadedFrame {
    track: usize,
    index: usize,
    image: Result<Handle, String>,
}

#[derive(Default)]
pub struct ImagePlayer {
    pub recording: Option<Arc<ImageRecording>>,
    open_tracks: HashSet<usize>,
    displayed: Vec<Option<LoadedFrame>>,
    playing_from: Option<(Instant, f64)>,
    pending: Option<u64>,
    request_id: u64,
}

impl ImagePlayer {
    pub fn set_recording(&mut self, recording: Option<Arc<ImageRecording>>) {
        self.open_tracks.clear();
        self.displayed = vec![None; recording.as_ref().map_or(0, |r| r.tracks().len())];
        self.recording = recording;
        self.pending = None;
        self.pause();
    }

    pub fn track_index(&self, topic: &str) -> Option<usize> {
        self.recording
            .as_ref()?
            .tracks()
            .iter()
            .position(|track| track.topic == topic)
    }

    pub fn track_topic(&self, index: usize) -> Option<&str> {
        Some(self.recording.as_ref()?.tracks().get(index)?.topic.as_str())
    }

    pub fn frame_time_ns(&self, track: usize, frame: usize) -> Option<u64> {
        self.recording
            .as_ref()?
            .tracks()
            .get(track)?
            .frame_time_ns(frame)
    }

    pub fn has_open_track(&self, index: usize) -> bool {
        self.open_tracks.contains(&index)
    }

    pub fn open_track(&mut self, index: usize) -> bool {
        index < self.displayed.len() && self.open_tracks.insert(index)
    }

    pub fn close_track(&mut self, index: usize) -> bool {
        if !self.open_tracks.remove(&index) {
            return false;
        }
        self.displayed[index] = None;
        true
    }

    pub fn duration_ms(&self) -> f64 {
        self.recording
            .as_ref()
            .map_or(0.0, |r| r.duration_ns() as f64 / 1_000_000.0)
    }

    pub fn is_playing(&self) -> bool {
        self.playing_from.is_some()
    }

    pub fn pause(&mut self) {
        self.playing_from = None;
    }

    pub fn toggle_playback(&mut self, cursor_ms: f64, now: Instant) -> f64 {
        if self.is_playing() {
            self.pause();
            return cursor_ms;
        }
        let duration = self.duration_ms();
        let start = if cursor_ms >= duration {
            0.0
        } else {
            cursor_ms.max(0.0)
        };
        if duration > 0.0 {
            self.playing_from = Some((now, start));
        }
        start
    }

    pub fn seek(&mut self, cursor_ms: f64, now: Instant) -> Task<Message> {
        if self.is_playing() {
            self.playing_from = Some((now, cursor_ms));
        }
        self.refresh(cursor_ms)
    }

    pub fn tick(&mut self, now: Instant) -> Option<f64> {
        let (start, start_ms) = self.playing_from?;
        if now < start {
            return None;
        }
        let time_ms = start_ms + now.duration_since(start).as_secs_f64() * 1000.0;
        let duration = self.duration_ms();
        if time_ms >= duration {
            self.pause();
        }
        Some(time_ms.min(duration))
    }

    pub fn frame_for_cursor(&self, track: usize, cursor_ms: f64) -> Option<usize> {
        self.recording
            .as_ref()?
            .tracks()
            .get(track)?
            .frame_at(cursor_ns(cursor_ms))
    }

    pub fn displayed_frame(
        &self,
        track: usize,
        target: usize,
    ) -> Option<(usize, &Result<Handle, String>)> {
        let frame = self.displayed.get(track)?.as_ref()?;
        (frame.index <= target).then_some((frame.index, &frame.image))
    }

    pub fn refresh(&mut self, cursor_ms: f64) -> Task<Message> {
        let Some(recording) = self
            .recording
            .as_ref()
            .filter(|_| !self.open_tracks.is_empty() && self.pending.is_none())
        else {
            return Task::none();
        };
        let time_ns = cursor_ns(cursor_ms);
        let requests: Vec<_> = recording
            .tracks()
            .iter()
            .enumerate()
            .filter(|(track, _)| self.has_open_track(*track))
            .filter_map(|(track, stream)| {
                let index = stream.frame_at(time_ns)?;
                if self.displayed[track]
                    .as_ref()
                    .is_some_and(|frame| frame.index == index)
                {
                    return None;
                }
                Some((track, index))
            })
            .collect();
        if requests.is_empty() {
            return Task::none();
        }
        self.request_id += 1;
        let id = self.request_id;
        self.pending = Some(id);
        let recording = Arc::clone(recording);

        Task::perform(
            async move {
                let requested = requests.clone();
                tokio::task::spawn_blocking(move || {
                    requested
                        .into_iter()
                        .map(|(track, index)| {
                            let image = recording
                                .read_frame(track, index)
                                .map(|frame| {
                                    Handle::from_rgba(frame.width, frame.height, frame.rgba)
                                })
                                .map_err(|error| format!("{error:#}"));
                            LoadedFrame {
                                track,
                                index,
                                image,
                            }
                        })
                        .collect()
                })
                .await
                .unwrap_or_else(|error| {
                    let error = error.to_string();
                    requests
                        .into_iter()
                        .map(|(track, index)| LoadedFrame {
                            track,
                            index,
                            image: Err(error.clone()),
                        })
                        .collect()
                })
            },
            move |frames| Message::VideoFramesLoaded(id, frames),
        )
    }

    pub fn complete(&mut self, id: u64, frames: Vec<LoadedFrame>, cursor_ms: f64) -> Task<Message> {
        if self.pending != Some(id) {
            return Task::none();
        }
        self.pending = None;
        for frame in frames {
            let track = frame.track;
            if self.has_open_track(track)
                && self
                    .frame_for_cursor(track, cursor_ms)
                    .is_some_and(|target| frame.index <= target)
            {
                self.displayed[track] = Some(frame);
            }
        }
        self.refresh(cursor_ms)
    }
}

fn cursor_ns(cursor_ms: f64) -> u64 {
    (cursor_ms * 1_000_000.0).round() as u64
}
