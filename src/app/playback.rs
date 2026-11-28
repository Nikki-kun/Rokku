use std::time::Instant;

#[derive(Default)]
pub struct Playback {
    playing_from: Option<(Instant, f64)>,
}

impl Playback {
    pub fn is_playing(&self) -> bool {
        self.playing_from.is_some()
    }

    pub fn pause(&mut self) {
        self.playing_from = None;
    }

    pub fn toggle(&mut self, cursor_ms: f64, duration_ms: f64, now: Instant) -> f64 {
        if self.is_playing() {
            self.pause();
            return cursor_ms;
        }
        let start = if cursor_ms >= duration_ms {
            0.0
        } else {
            cursor_ms.max(0.0)
        };
        if duration_ms > 0.0 {
            self.playing_from = Some((now, start));
        }
        start
    }

    pub fn seek(&mut self, cursor_ms: f64, now: Instant) {
        if self.is_playing() {
            self.playing_from = Some((now, cursor_ms));
        }
    }

    pub fn tick(&mut self, duration_ms: f64, now: Instant) -> Option<f64> {
        let (start, start_ms) = self.playing_from?;
        let elapsed = now.checked_duration_since(start)?;
        let time_ms = start_ms + elapsed.as_secs_f64() * 1000.0;
        if time_ms >= duration_ms {
            self.pause();
        }
        Some(time_ms.min(duration_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn seeks_during_playback_and_pauses_at_the_recording_end() {
        let mut playback = Playback::default();
        let start = Instant::now();
        let seek_at = start + Duration::from_millis(250);
        assert_eq!(playback.toggle(100.0, 1_000.0, start), 100.0);
        assert_eq!(playback.tick(1_000.0, seek_at), Some(350.0));
        playback.seek(900.0, seek_at);
        assert_eq!(playback.tick(1_000.0, start), None);
        assert_eq!(
            playback.tick(1_000.0, start + Duration::from_millis(450)),
            Some(1_000.0)
        );
        assert!(!playback.is_playing());
        assert_eq!(playback.toggle(1_000.0, 1_000.0, seek_at), 0.0);
        assert!(playback.is_playing());
    }
}
