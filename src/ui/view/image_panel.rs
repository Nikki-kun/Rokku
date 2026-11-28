use iced::{
    widget::{button, column, container, image, row, slider, text},
    Alignment, ContentFit, Element, Length,
};

use crate::app::{App, Message};
use crate::ui::{themed_text, TEXT_ERROR, TEXT_MUTED};

pub(super) fn frame(app: &App, track: usize, height: f32) -> Element<'_, Message> {
    let player = &app.image_player;
    let lang = app.settings.language;
    let cursor = app.cursor_time.unwrap_or_default();
    let target = player.frame_for_cursor(track, cursor);
    let displayed = target.and_then(|target| player.displayed_frame(track, target));
    let body: Element<'_, Message> = match displayed {
        Some((_, Ok(handle))) => image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Contain)
            .into(),
        Some((_, Err(error))) => text(error)
            .size(12)
            .style(|theme| themed_text(theme, TEXT_ERROR))
            .into(),
        None => text(if target.is_none() {
            lang.text("Waiting for the first frame", "Ожидание первого кадра")
        } else {
            lang.text("Loading frame…", "Загрузка кадра…")
        })
        .size(12)
        .style(|theme| themed_text(theme, TEXT_MUTED))
        .into(),
    };
    let mut content = column![container(body).center(Length::Fill)].spacing(4);
    if let Some(time) = displayed.and_then(|(index, _)| player.frame_time_ns(track, index)) {
        content = content.push(
            text(format!(
                "{:.3} {}",
                time as f64 / 1_000_000_000.0,
                lang.text("s", "с")
            ))
            .size(11)
            .style(|theme| themed_text(theme, TEXT_MUTED)),
        );
    }
    content.width(Length::Fill).height(height).into()
}

pub(super) fn playback_controls(app: &App) -> Option<Element<'_, Message>> {
    let player = &app.image_player;
    player.recording.as_ref()?;
    let lang = app.settings.language;
    let duration = player.duration_ms();
    let cursor = app.cursor_time.unwrap_or_default().clamp(0.0, duration);
    let scrubber = slider(0.0..=duration.max(0.1), cursor, move |time_ms: f64| {
        Message::SetCursorTime(time_ms.min(duration))
    })
    .step(0.1)
    .shift_step(10.0);

    Some(
        row![
            button(
                text(if player.is_playing() {
                    lang.text("Pause", "Пауза")
                } else {
                    lang.text("Play", "Воспроизвести")
                })
                .size(13)
            )
            .on_press_maybe((duration > 0.0).then_some(Message::ToggleVideoPlayback))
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
