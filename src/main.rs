#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod app;
mod chart;
mod chart_layout;
mod config;
mod language;
mod storage;
mod table;
mod ui;

fn main() -> iced::Result {
    #[cfg(any(debug_assertions, not(target_os = "windows")))]
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    #[cfg(any(debug_assertions, not(target_os = "windows")))]
    log::info!("Starting Rokku");

    iced::application(
        |app: &app::App| {
            app.settings
                .language
                .text(
                    "Rokku - Flight Log Viewer",
                    "Rokku — Просмотрщик логов полётов",
                )
                .to_string()
        },
        app::App::update,
        app::App::view,
    )
    .font(iced_fonts::NERD_FONT_BYTES)
    .window(iced::window::Settings {
        exit_on_close_request: false,
        ..iced::window::Settings::default()
    })
    .theme(app::App::theme)
    .subscription(app::App::subscription)
    .antialiasing(true)
    .run_with(app::App::new)
}
