use iced::{
    widget::{button, row, slider, text},
    Alignment, Element, Length,
};

use crate::app::{App, Message};
use crate::ui::{themed_text, TEXT_MUTED};

pub(super) fn view(app: &App) -> Option<Element<'_, Message>> {
    let lang = app.settings.language;
    let duration = app.playback_duration_ms()?;
    let cursor = app.cursor_time.unwrap_or_default().clamp(0.0, duration);
    let scrubber = slider(0.0..=duration.max(0.1), cursor, move |time_ms: f64| {
        Message::SetCursorTime(time_ms.min(duration))
    })
    .step(0.1)
    .shift_step(10.0);

    Some(
        row![
            button(
                text(if app.playback.is_playing() {
                    lang.text("Pause", "Пауза")
                } else {
                    lang.text("Play", "Воспроизвести")
                })
                .size(13)
            )
            .on_press_maybe((duration > 0.0).then_some(Message::TogglePlayback))
            .style(button::secondary),
            scrubber,
            text(format!(
                "{:.3} / {:.3} {}",
                cursor / 1000.0,
                duration / 1000.0,
                lang.text("s", "с")
            ))
            .size(12)
            .style(|theme| themed_text(theme, TEXT_MUTED)),
        ]
        .align_y(Alignment::Center)
        .spacing(10)
        .width(Length::Fill)
        .into(),
    )
}
