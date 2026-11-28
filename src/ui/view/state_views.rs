use iced::{
    widget::{button, column, mouse_area, row, text, Container, Space},
    Alignment, Element, Length,
};
use iced_fonts::{nerd::to_text, nerd::Nerd};

use crate::app::{App, Message, SidebarItem};
use crate::ui::{
    drop_zone_container, themed_container, themed_text, ACCENT_COLOR, TEXT_DIM, TEXT_ERROR,
    TEXT_HIGHLIGHT, TEXT_MUTED, TEXT_PRIMARY,
};

use super::persistent_sidebar;

pub fn welcome_view(app: &App) -> Element<'_, Message> {
    let welcome_content = column![
        Space::with_height(Length::FillPortion(2)),
        text("Rokku")
            .size(42)
            .style(|theme| themed_text(theme, ACCENT_COLOR)),
        text(app.settings.language.text(
            "ArduPilot, PX4 and ROS 2 Log Viewer",
            "Просмотрщик логов ArduPilot, PX4 и ROS 2"
        ))
        .size(16)
        .style(|theme| themed_text(theme, TEXT_MUTED)),
        Space::with_height(8),
        text(app.settings.language.text(
            "Open a recording to plot its data",
            "Откройте запись, чтобы построить графики"
        ))
        .size(13)
        .style(|theme| themed_text(theme, TEXT_DIM)),
        Space::with_height(20),
        button(
            app.settings
                .language
                .text("Open log viewer", "Открыть графопостроитель")
        )
        .on_press(Message::SidebarSelected(SidebarItem::GraphBuilder))
        .style(button::secondary),
        Space::with_height(Length::FillPortion(3)),
    ]
    .spacing(4)
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(40);

    row![
        persistent_sidebar(app),
        Space::with_width(16),
        Container::new(welcome_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(themed_container)
    ]
    .spacing(0)
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub fn graph_builder_empty_view(app: &App) -> Element<'_, Message> {
    let drop_zone = mouse_area(
        Container::new(
            column![
                to_text(Nerd::Folder)
                    .size(48)
                    .style(|theme| themed_text(theme, TEXT_HIGHLIGHT)),
                Space::with_height(12),
                text(app.settings.language.text(
                    "Drop a .bin, .ulg, or ROS 2 bag metadata file (.yaml, .yml) here",
                    "Перетащите сюда файл .bin, .ulg или метаданные ROS 2 bag (.yaml, .yml)"
                ))
                .size(16)
                .style(|theme| themed_text(theme, TEXT_PRIMARY)),
                text(
                    app.settings
                        .language
                        .text("or click to choose a file", "или нажмите для выбора файла")
                )
                .size(13)
                .style(|theme| themed_text(theme, TEXT_MUTED)),
            ]
            .spacing(4)
            .align_x(Alignment::Center)
            .padding(40),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(drop_zone_container),
    )
    .on_press(Message::OpenFilePicker)
    .interaction(iced::mouse::Interaction::Pointer);

    let error_block: Element<Message> = if let Some(ref err) = app.load_error {
        column![
            text(
                app.settings
                    .language
                    .text("Failed to load:", "Ошибка загрузки:")
            )
            .size(12)
            .style(|theme| themed_text(theme, TEXT_ERROR)),
            text(err.as_str())
                .size(12)
                .style(|theme| themed_text(theme, TEXT_PRIMARY)),
        ]
        .spacing(4)
        .into()
    } else {
        text("").into()
    };

    let content = column![
        text(app.settings.language.text("Log Viewer", "Графопостроитель"))
            .size(24)
            .style(|theme| themed_text(theme, ACCENT_COLOR)),
        Space::with_height(8),
        error_block,
        Space::with_height(Length::Fill),
        drop_zone,
    ]
    .spacing(4)
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(24);

    row![
        persistent_sidebar(app),
        Space::with_width(16),
        Container::new(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(themed_container)
    ]
    .spacing(0)
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub fn loading_view(app: &App) -> Element<'_, Message> {
    let content = column![
        Space::with_height(Length::Fill),
        text(
            app.settings
                .language
                .text("Loading and parsing log...", "Загрузка и парсинг лога...")
        )
        .size(16)
        .style(|theme| themed_text(theme, TEXT_HIGHLIGHT)),
        Space::with_height(8),
        text(
            app.settings
                .language
                .text("Please wait", "Пожалуйста, подождите")
        )
        .size(13)
        .style(|theme| themed_text(theme, TEXT_MUTED)),
        Space::with_height(Length::Fill),
    ]
    .spacing(4)
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    row![
        persistent_sidebar(app),
        Space::with_width(16),
        Container::new(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(themed_container)
    ]
    .spacing(0)
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
