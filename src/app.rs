use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::{event, keyboard, mouse, window, Subscription, Task};

use crate::chart_layout::{ChartLayout, ChartResize, SplitBounds, SplitPath, CHART_CARD_PADDING};
use crate::config::{self, AppConfig, LocalProfile};
use crate::language::{localized_format, Language};
use crate::table::{self, Attachment, RecordId, TableFilters, TableRows, TableSort};
pub use crate::table::{table_schema, TableColumnType, TableFileManagerTarget, TableId, TableRow};
use crate::ui::{
    charts_view, graph_builder_empty_view, loading_view, profile_view, settings_view, welcome_view,
};
use rokku::data::{LogInfoEntry, LogSource, ParamGroup, ParsedLog};
use rokku::parser::parse_log;

mod image_player;
mod playback;
use image_player::{ImagePlayer, LoadedFrame};
use playback::Playback;

const SIDEBAR_WIDTH: f32 = 50.0;
const SIDEBAR_GAP: f32 = 16.0;
const OUTER_PADDING: f32 = 12.0;
const MAIN_CONTENT_PADDING: f32 = 16.0;
const PARAMS_PANEL_WIDTH: f32 = 280.0;
const DATA_PANEL_SPACER: f32 = 24.0;
const DATA_PANEL_SPACING: f32 = 10.0;
const CHARTS_COLUMN_PADDING: f32 = 20.0;
pub const CHARTS_SCROLL_RIGHT_PADDING: f32 = 16.0;
const SCROLLBAR_COMPENSATION: f32 = 12.0;

fn compute_chart_widget_width(window_width: f32) -> f32 {
    let occupied_width = (OUTER_PADDING * 2.0)
        + SIDEBAR_WIDTH
        + SIDEBAR_GAP
        + (MAIN_CONTENT_PADDING * 2.0)
        + PARAMS_PANEL_WIDTH
        + DATA_PANEL_SPACER
        + (DATA_PANEL_SPACING * 2.0)
        + (CHARTS_COLUMN_PADDING * 2.0)
        + CHARTS_SCROLL_RIGHT_PADDING
        + (CHART_CARD_PADDING * 2.0)
        + SCROLLBAR_COMPENSATION;
    (window_width - occupied_width).max(100.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarItem {
    GraphBuilder,
    Table,
    Profile,
    Settings,
}

#[derive(Debug, Clone)]
pub enum Message {
    FileDropped(PathBuf),
    OpenFilePicker,
    FileSelected(Option<PathBuf>),
    ParseComplete(u64, PathBuf, Result<Arc<ParsedLog>, String>),
    ChartLoaded(String, u64, Result<ChartPoints, String>),
    AddChart(String),
    RemoveChart(usize),
    ChartDragStart(String),
    ChartDragEntered(String),
    ChartDragLeft(String),
    ChartDroppedOn(String),
    ChartDroppedIntoOwnRow,
    ChartResizeStarted {
        path: SplitPath,
        bounds: SplitBounds,
        pointer_x: f32,
        ratio: f32,
    },
    ChartResizeMoved(f32),
    ChartPointerReleased,
    SetCursorTime(f64),
    AddVideoCard(usize),
    RemoveVideoCard(usize),
    TogglePlayback,
    PlaybackTick(Instant),
    VideoFramesLoaded(u64, Vec<LoadedFrame>),
    WindowResized((iced::window::Id, iced::Size)),
    ParamSearchChanged(String),
    ParamGroupToggled(String),
    ChartZoom(String, mouse::ScrollDelta),
    ChartPanStart(String),
    ChartPanMove(String, f64, f32),
    ChartPanEnd,
    ToggleLogInfo,
    LogInfoSearchChanged(String),
    SidebarSelected(SidebarItem),
    SettingsLanguageChanged(Language),
    SettingsPaletteChanged(String),
    SettingsServerAddressChanged(String),
    SettingsSaveServerAddress,
    SettingsSaved(Result<(), String>),
    SettingsStrictTableFileBindingChanged(bool),
    SettingsMaxChartPointsChanged(String),
    SettingsShowFlightModeMarkersChanged(bool),
    SettingsOpenConfigRequested,
    SettingsOpenConfigFinished(Result<(), String>),
    TableSelected(TableId),
    TableSortRequested(TableId, &'static str),
    TableFiltersToggled,
    TableFilterChanged(TableFilterChange),
    TableFiltersApplied,
    TableFiltersReset,
    TableAddRow(TableId),
    TableRemoveRow(TableId, RecordId),
    TableCellChanged {
        table: TableId,
        row_id: RecordId,
        column: String,
        value: String,
    },
    TableOpenFileManager(TableId, RecordId),
    TableCloseFileManager,
    TableAddFiles(TableId, RecordId),
    TableFilesSelected(TableId, RecordId, Vec<PathBuf>),
    TableRemoveFile(TableId, RecordId, RecordId),
    TableOpenFileInGraph(TableId, RecordId, RecordId),
    SaveTableDataFinished(Result<(), String>),
    RetryTableSave,
    WindowCloseRequested(window::Id),
    DiscardUnsavedTablesAndClose,
    ProfileNameChanged(String),
    ProfileEmailChanged(String),
    ProfileBioChanged(String),
    ProfileAvatarPick,
    ProfileAvatarSelected(Option<PathBuf>),
    ProfileSaveChanges,
    EscapeToWelcome,
}

#[derive(Debug, Clone, Copy)]
pub enum ProfileStatus {
    InvalidEmail,
    MissingProfileFields,
    Saved,
    SaveFailed,
}

impl ProfileStatus {
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::InvalidEmail => {
                language.text("Enter a valid email address", "Введите корректный email")
            }
            Self::MissingProfileFields => language.text(
                "Name and email cannot be empty",
                "Имя и email не могут быть пустыми",
            ),
            Self::Saved => language.text("Profile changes saved", "Изменения профиля сохранены"),
            Self::SaveFailed => language.text(
                "Could not save local profile",
                "Не удалось сохранить локальный профиль",
            ),
        }
    }

    pub fn is_error(self) -> bool {
        !matches!(self, Self::Saved)
    }
}

pub type ChartPoints = Arc<[(f64, f64)]>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartQuery {
    pub range: (f64, f64),
    limit: usize,
}

#[derive(Default)]
struct ChartData {
    pending: Option<(u64, ChartQuery)>,
    ready: Option<(ChartQuery, ChartPoints)>,
    failed: Option<(ChartQuery, String)>,
}

pub struct App {
    pub file_path: String,
    pub records: Option<Arc<dyn LogSource>>,
    load_request_id: u64,
    parse_in_flight: bool,
    pending_parse: Option<(u64, PathBuf)>,
    chart_request_id: u64,
    chart_data: HashMap<String, ChartData>,
    pub parameters: Vec<String>,
    pub parameter_groups: Vec<ParamGroup>,
    pub expanded_groups: std::collections::HashSet<String>,
    pub param_search: String,
    pub active_charts: Vec<String>,
    pub chart_layout: Vec<ChartLayout>,
    pub chart_drag: Option<String>,
    pub chart_drop_target: Option<String>,
    pub chart_resize: Option<ChartResize>,
    pub chart_zoom: HashMap<String, (f64, f64)>,
    pub chart_pan_state: Option<(String, Option<f32>)>,
    pub cursor_time: Option<f64>,
    pub image_player: ImagePlayer,
    pub playback: Playback,
    pub load_error: Option<String>,
    pub is_loading: bool,
    chart_width: f32,
    pub active_sidebar: SidebarItem,
    pub show_welcome: bool,
    pub show_log_info: bool,
    pub log_info_entries: Vec<LogInfoEntry>,
    pub log_info_search: String,
    pub settings: AppConfig,
    pub settings_status: Option<String>,
    config_read_error: Option<String>,
    settings_save_in_flight: bool,
    settings_dirty: bool,
    profile_save_pending: bool,
    pub server_address_input: String,
    _table_lock: Option<fs::File>,
    pub attachment_error: Option<String>,
    pub max_chart_points_input: String,
    pub active_table: TableId,
    pub table_rows: TableRows,
    pub table_sorts: HashMap<TableId, TableSort>,
    pub table_filters: HashMap<TableId, TableFilters>,
    pub table_filter_draft: Option<TableFilters>,
    pub table_read_error: Option<String>,
    pub table_save_error: Option<String>,
    table_dirty: bool,
    table_save_in_flight: bool,
    pub close_after_save: Option<window::Id>,
    pub active_file_manager: Option<TableFileManagerTarget>,
    pub profile_name: String,
    pub profile_email: String,
    pub profile_bio: String,
    pub profile_avatar_path: Option<String>,
    pub profile_status: Option<ProfileStatus>,
}

#[derive(Debug, Clone)]
pub enum TableFilterChange {
    Query(String),
    Selection(&'static str, String),
    DateColumn(String),
    DateFrom(String),
    DateTo(String),
}

impl App {
    pub fn visible_table_rows(&self, table: TableId) -> Vec<&TableRow> {
        let mut rows: Vec<_> = match self.table_filters.get(&table) {
            Some(filters) => filters.matching_rows(&self.table_rows, table, self.settings.language),
            None => self.table_rows.get(&table).into_iter().flatten().collect(),
        };
        if let Some(sort) = self.table_sorts.get(&table) {
            rows.sort_by_key(|row| sort.position(row.id));
        }
        rows
    }

    fn table_data_path() -> PathBuf {
        if let Some(parent) = config::config_path().parent() {
            parent.join("tables.json")
        } else {
            PathBuf::from("tables.json")
        }
    }

    fn load_table_rows() -> Result<(TableRows, bool), String> {
        let path = Self::table_data_path();
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((TableRows::new(), false))
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        table::decode_tables(&raw).map_err(|error| format!("{}: {error:#}", path.display()))
    }

    fn table_changed(&mut self) -> Task<Message> {
        self.table_dirty = true;
        self.start_table_save()
    }

    fn start_table_save(&mut self) -> Task<Message> {
        if !self.table_dirty || self.table_save_in_flight || self.table_read_error.is_some() {
            return Task::none();
        }
        self.table_dirty = false;
        self.table_save_in_flight = true;
        self.table_save_error = None;
        let table_rows = self.table_rows.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let path = Self::table_data_path();
                    let raw = serde_json::to_vec_pretty(&table_rows)
                        .map_err(|error| error.to_string())?;
                    crate::storage::replace_file(&path, &raw)
                        .map_err(|error| format!("{}: {error}", path.display()))
                })
                .await
                .map_err(|error| error.to_string())?
            },
            Message::SaveTableDataFinished,
        )
    }

    fn table_row_mut(&mut self, table: TableId, id: RecordId) -> Option<&mut TableRow> {
        self.table_rows
            .get_mut(&table)?
            .iter_mut()
            .find(|row| row.id == id)
    }

    pub fn theme(&self) -> iced::Theme {
        match self.settings.palette.as_str() {
            "onedark" => iced::Theme::custom(
                "One Dark".to_string(),
                iced::theme::Palette {
                    background: iced::Color::from_rgb8(0x28, 0x2c, 0x34),
                    text: iced::Color::from_rgb8(0xab, 0xb2, 0xbf),
                    primary: iced::Color::from_rgb8(0x61, 0xaf, 0xef),
                    success: iced::Color::from_rgb8(0x98, 0xc3, 0x79),
                    danger: iced::Color::from_rgb8(0xe0, 0x6c, 0x75),
                },
            ),
            _ => iced::Theme::custom(
                "Gruvbox Dark".to_string(),
                iced::theme::Palette {
                    background: iced::Color::from_rgb8(0x28, 0x28, 0x28),
                    text: iced::Color::from_rgb8(0xeb, 0xdb, 0xb2),
                    primary: iced::Color::from_rgb8(0xd7, 0x99, 0x21),
                    success: iced::Color::from_rgb8(0x98, 0x97, 0x1a),
                    danger: iced::Color::from_rgb8(0xcc, 0x24, 0x1d),
                },
            ),
        }
    }

    fn save_settings(&mut self) -> Task<Message> {
        if let Some(error) = &self.config_read_error {
            self.settings_status = Some(error.clone());
            return Task::none();
        }
        self.settings_dirty = true;
        self.start_settings_save()
    }

    fn start_settings_save(&mut self) -> Task<Message> {
        if self.settings_save_in_flight || !self.settings_dirty {
            return Task::none();
        }
        self.settings_dirty = false;
        self.settings_save_in_flight = true;
        let snapshot = self.settings.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || config::save_config(&snapshot))
                    .await
                    .map_err(|error| error.to_string())?
            },
            Message::SettingsSaved,
        )
    }

    fn settings_saved(&mut self, result: Result<(), String>) -> Task<Message> {
        self.settings_save_in_flight = false;
        let language = self.settings.language;
        let path = config::config_path();
        let failed = result.is_err();
        self.settings_status = Some(match result {
            Ok(()) => localized_format!(
                language,
                "Settings saved: {}",
                "Настройки сохранены: {}",
                path.display()
            ),
            Err(error) => error,
        });
        if self.settings_dirty {
            return self.start_settings_save();
        }
        if std::mem::take(&mut self.profile_save_pending) {
            self.profile_status = Some(if failed {
                ProfileStatus::SaveFailed
            } else {
                ProfileStatus::Saved
            });
        }
        if failed && self.close_after_save.take().is_some() {
            self.show_welcome = false;
            self.active_sidebar = SidebarItem::Settings;
        }
        self.close_if_saved()
    }

    fn close_if_saved(&mut self) -> Task<Message> {
        if self.settings_save_in_flight || self.table_save_in_flight || self.table_dirty {
            return Task::none();
        }
        self.close_after_save
            .take()
            .map_or_else(Task::none, window::close)
    }

    fn open_config_in_system(path: &PathBuf, language: Language) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        {
            let status = Command::new("cmd")
                .arg("/C")
                .arg("start")
                .arg("")
                .arg(path.as_os_str())
                .status()
                .map_err(|e| {
                    localized_format!(
                        language,
                        "Could not launch the configuration editor: {}",
                        "Не удалось запустить открытие конфига: {}",
                        e
                    )
                })?;
            if status.success() {
                return Ok(());
            }
            return Err(localized_format!(
                language,
                "The open command exited with code: {:?}",
                "Команда открытия завершилась с кодом: {:?}",
                status.code()
            ));
        }

        #[cfg(target_os = "linux")]
        {
            let status = Command::new("xdg-open")
                .arg(path.as_os_str())
                .status()
                .map_err(|e| {
                    localized_format!(
                        language,
                        "Could not launch xdg-open: {}",
                        "Не удалось запустить xdg-open: {}",
                        e
                    )
                })?;
            if status.success() {
                return Ok(());
            }
            return Err(localized_format!(
                language,
                "xdg-open exited with code: {:?}",
                "Команда xdg-open завершилась с кодом: {:?}",
                status.code()
            ));
        }

        #[cfg(target_os = "macos")]
        {
            let status = Command::new("open")
                .arg(path.as_os_str())
                .status()
                .map_err(|e| {
                    localized_format!(
                        language,
                        "Could not launch open: {}",
                        "Не удалось запустить open: {}",
                        e
                    )
                })?;
            if status.success() {
                return Ok(());
            }
            return Err(localized_format!(
                language,
                "open exited with code: {:?}",
                "Команда open завершилась с кодом: {:?}",
                status.code()
            ));
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            Err(language
                .text(
                    "Opening the configuration is unsupported on this OS",
                    "Открытие конфига не поддерживается на этой ОС",
                )
                .to_string())
        }
    }

    fn open_config_file_task(&mut self) -> Task<Message> {
        let path = config::config_path();
        if !path.exists() && self.config_read_error.is_none() && !self.settings_save_in_flight {
            if let Err(error) = config::save_config(&self.settings) {
                self.settings_status = Some(error);
                return Task::none();
            }
        }
        let language = self.settings.language;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || Self::open_config_in_system(&path, language))
                    .await
                    .unwrap_or_else(|e| {
                        Err(localized_format!(
                            language,
                            "Could not open the configuration: {}",
                            "Ошибка открытия конфига: {}",
                            e
                        ))
                    })
            },
            Message::SettingsOpenConfigFinished,
        )
    }

    fn open_file_picker_task(language: Language) -> Task<Message> {
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    rfd::FileDialog::new()
                        .add_filter(
                            language.text("Supported logs", "Поддерживаемые логи"),
                            &["bin", "ulg", "yaml", "yml"],
                        )
                        .add_filter("ROS 2 bag", &["yaml", "yml"])
                        .set_title(language.text("Choose a log file", "Выберите файл лога"))
                        .pick_file()
                })
                .await
                .ok()
                .flatten()
            },
            Message::FileSelected,
        )
    }

    fn open_table_files_picker_task(
        table: TableId,
        row_id: RecordId,
        language: Language,
    ) -> Task<Message> {
        Task::perform(
            async move {
                let files = tokio::task::spawn_blocking(move || {
                    rfd::FileDialog::new()
                        .set_title(
                            language
                                .text("Choose files to attach", "Выберите файлы для прикрепления"),
                        )
                        .pick_files()
                })
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
                (table, row_id, files)
            },
            |(table, row_id, files)| Message::TableFilesSelected(table, row_id, files),
        )
    }

    fn open_avatar_picker_task(language: Language) -> Task<Message> {
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    rfd::FileDialog::new()
                        .add_filter(
                            language.text("Images", "Изображения"),
                            &["png", "jpg", "jpeg", "webp"],
                        )
                        .set_title(language.text("Choose an avatar", "Выберите аватар"))
                        .pick_file()
                })
                .await
                .ok()
                .flatten()
            },
            Message::ProfileAvatarSelected,
        )
    }

    pub fn new() -> (Self, Task<Message>) {
        let (settings, settings_status) = match config::load_config() {
            Ok(cfg) => (cfg, None),
            Err(e) => {
                log::warn!("{}", e);
                (
                    AppConfig::default(),
                    Some(localized_format!(
                        Language::default(),
                        "Could not load the configuration. Defaults are in use: {}",
                        "Конфиг не загружен, использованы значения по умолчанию: {}",
                        e
                    )),
                )
            }
        };
        let (lock, tables) = match crate::storage::lock_tables(&Self::table_data_path()) {
            Ok(lock) => (Some(lock), Self::load_table_rows()),
            Err(error) => (None, Err(localized_format!(
                settings.language,
                "Could not lock the tables. Close the other Rokku instance if it is open: {}",
                "Не удалось заблокировать таблицы. Закройте другой экземпляр Rokku, если он открыт: {}",
                error
            ))),
        };
        let mut app = Self::with_settings(settings, settings_status, tables);
        app._table_lock = lock;
        let task = app.start_table_save();
        (app, task)
    }

    fn with_settings(
        mut settings: AppConfig,
        settings_status: Option<String>,
        tables: Result<(TableRows, bool), String>,
    ) -> Self {
        settings.palette = config::normalize_palette(&settings.palette);
        let max_chart_points_input = settings.max_chart_points.to_string();
        let (table_rows, table_dirty, table_read_error) = match tables {
            Ok((rows, migrated)) => (rows, migrated, None),
            Err(error) => (TableRows::new(), false, Some(error)),
        };
        let profile = settings.local_profile.clone().unwrap_or_default();
        Self {
            file_path: String::new(),
            records: None,
            load_request_id: 0,
            parse_in_flight: false,
            pending_parse: None,
            chart_request_id: 0,
            chart_data: HashMap::new(),
            parameters: Vec::new(),
            parameter_groups: Vec::new(),
            expanded_groups: std::collections::HashSet::new(),
            param_search: String::new(),
            active_charts: Vec::new(),
            chart_layout: Vec::new(),
            chart_drag: None,
            chart_drop_target: None,
            chart_resize: None,
            chart_zoom: HashMap::new(),
            chart_pan_state: None,
            cursor_time: None,
            image_player: ImagePlayer::default(),
            playback: Playback::default(),
            load_error: None,
            is_loading: false,
            chart_width: compute_chart_widget_width(1200.0),
            active_sidebar: SidebarItem::GraphBuilder,
            show_welcome: true,
            show_log_info: false,
            log_info_entries: Vec::new(),
            log_info_search: String::new(),
            server_address_input: settings.server_address.clone(),
            settings,
            config_read_error: settings_status.clone(),
            settings_status,
            settings_save_in_flight: false,
            settings_dirty: false,
            profile_save_pending: false,
            _table_lock: None,
            attachment_error: None,
            max_chart_points_input,
            active_table: TableId::Flights,
            table_rows,
            table_sorts: HashMap::new(),
            table_filters: HashMap::new(),
            table_filter_draft: None,
            table_read_error,
            table_save_error: None,
            table_dirty,
            table_save_in_flight: false,
            close_after_save: None,
            active_file_manager: None,
            profile_name: profile.name,
            profile_email: profile.email,
            profile_bio: profile.bio,
            profile_avatar_path: profile.avatar_path,
            profile_status: None,
        }
    }

    pub fn subscription(state: &App) -> Subscription<Message> {
        let global_events = event::listen_with(move |event, status, _window| match event {
            iced::Event::Window(window::Event::FileDropped(path)) => {
                Some(Message::FileDropped(path))
            }
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => {
                if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                    Some(Message::EscapeToWelcome)
                } else {
                    None
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if status == event::Status::Ignored =>
            {
                Some(Message::ChartPointerReleased)
            }
            iced::Event::Touch(iced::touch::Event::FingerLifted { .. })
                if status == event::Status::Ignored =>
            {
                Some(Message::ChartPointerReleased)
            }
            iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => {
                Some(Message::ChartPointerReleased)
            }
            iced::Event::Window(window::Event::Unfocused) => Some(Message::ChartPointerReleased),
            _ => None,
        });
        let resize = window::resize_events().map(Message::WindowResized);
        Subscription::batch([
            global_events,
            resize,
            window::close_requests().map(Message::WindowCloseRequested),
            if state.playback.is_playing() {
                iced::time::every(Duration::from_millis(16)).map(Message::PlaybackTick)
            } else {
                Subscription::none()
            },
        ])
    }

    fn apply_parse_result(&mut self, path: PathBuf, result: Result<Arc<ParsedLog>, String>) {
        self.is_loading = false;
        match result {
            Ok(records) => {
                let n_params = records.parameters().len();
                log::info!("Parsed {} parameters from {}", n_params, path.display());
                self.file_path = path.to_string_lossy().to_string();
                self.parameters = records.parameters().to_vec();
                self.parameter_groups = records.parameter_groups().to_vec();
                self.image_player.set_recording(records.images().cloned());
                self.playback.pause();
                self.records = Some(records);
                self.chart_data.clear();
                self.log_info_entries = self
                    .records
                    .as_ref()
                    .map(|r| r.info_entries().to_vec())
                    .unwrap_or_default();
                self.show_log_info = false;
                self.log_info_search.clear();
                self.load_error = None;
                self.active_charts.clear();
                self.chart_layout.clear();
                self.chart_zoom.clear();
                self.cancel_chart_interaction();
                self.expanded_groups.clear();
                self.cursor_time = Some(0.0);
            }
            Err(e) => {
                log::error!("Parse failed: {}", e);
                self.load_error = Some(e);
            }
        }
    }

    fn request_parse(&mut self, path: PathBuf) -> Task<Message> {
        self.cancel_chart_interaction();
        self.playback.pause();
        self.show_welcome = false;
        self.active_sidebar = SidebarItem::GraphBuilder;
        self.is_loading = true;
        self.load_error = None;
        self.load_request_id += 1;
        self.pending_parse = Some((self.load_request_id, path));
        self.start_pending_parse()
    }

    fn start_pending_parse(&mut self) -> Task<Message> {
        if self.parse_in_flight {
            return Task::none();
        }
        let Some((id, path)) = self.pending_parse.take() else {
            return Task::none();
        };
        self.parse_in_flight = true;
        let language = self.settings.language;
        log::info!("Loading log file: {}", path.display());
        Task::perform(
            async move {
                let path_clone = path.clone();
                let result = tokio::task::spawn_blocking(move || {
                    parse_log(&path_clone)
                        .map(Arc::new)
                        .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|_| {
                    Err(language
                        .text("Log parsing was interrupted", "Парсинг прерван")
                        .to_string())
                });
                (path, result)
            },
            move |(path, result)| Message::ParseComplete(id, path, result),
        )
    }

    pub fn playback_duration_ms(&self) -> Option<f64> {
        Some(self.records.as_deref()?.duration_ns()? as f64 / 1_000_000.0)
    }

    fn chart_time_range(source: &dyn LogSource, field: &str) -> Option<(f64, f64)> {
        Some((
            0.0,
            (source.series_end_ns(field)? as f64 / 1_000_000.0).max(0.001),
        ))
    }

    pub fn chart_query(&self, field: &str) -> Option<ChartQuery> {
        let source = self.records.as_deref()?;
        let range = self
            .chart_zoom
            .get(field)
            .copied()
            .or_else(|| Self::chart_time_range(source, field))?;
        let card_width =
            ChartLayout::dashboard_width(&self.chart_layout, self.chart_width + CHART_CARD_PADDING * 2.0);
        let card_width =
            ChartLayout::card_width_in(&self.chart_layout, field, card_width).unwrap_or(card_width);
        let width = (card_width - CHART_CARD_PADDING * 2.0).max(1.0);
        // A few pixels of resizing do not merit a new downsampling pass.
        let width = (width as usize).div_ceil(128).saturating_mul(128);
        let limit = self
            .settings
            .max_chart_points
            .clamp(10, 100_000)
            .min(width.saturating_mul(2).max(10));
        Some(ChartQuery { range, limit })
    }

    fn cancel_chart_interaction(&mut self) {
        self.chart_drag = None;
        self.chart_drop_target = None;
        self.chart_resize = None;
        self.chart_pan_state = None;
    }

    pub fn chart_display(
        &self,
        field: &str,
        query: ChartQuery,
    ) -> (Option<&ChartPoints>, Option<&str>) {
        let Some(data) = self.chart_data.get(field) else {
            return (None, None);
        };
        let points = data.ready.as_ref().map(|(_, points)| points);
        let error = data
            .failed
            .as_ref()
            .filter(|(failed_query, _)| *failed_query == query)
            .map(|(_, error)| error.as_str());
        (points, error)
    }

    pub fn chart_sample(&self, field: &str, time_ms: f64) -> Option<f64> {
        self.records
            .as_ref()?
            .sample_at(field, (time_ms * 1_000_000.0).round() as u64)
    }

    fn refresh_charts(&mut self) -> Task<Message> {
        let active = self.active_charts.clone();
        Task::batch(active.iter().map(|field| self.refresh_chart(field)))
    }

    fn refresh_chart(&mut self, field: &str) -> Task<Message> {
        let Some(source) = self.records.clone() else {
            return Task::none();
        };
        let Some(query) = self.chart_query(field) else {
            return Task::none();
        };
        let data = self.chart_data.entry(field.to_owned()).or_default();
        if data.pending.is_some()
            || data
                .ready
                .as_ref()
                .is_some_and(|(ready, _)| *ready == query)
            || data
                .failed
                .as_ref()
                .is_some_and(|(failed, _)| *failed == query)
        {
            return Task::none();
        }
        self.chart_request_id += 1;
        let id = self.chart_request_id;
        data.pending = Some((id, query));
        let field = field.to_owned();
        let worker_field = field.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let start = (query.range.0 * 1_000_000.0).floor() as u64;
                    let end = (query.range.1 * 1_000_000.0).ceil() as u64;
                    source
                        .query_series(&worker_field, start..=end, query.limit)
                        .map(|points| {
                            points
                                .into_iter()
                                .map(|(ns, value)| (ns as f64 / 1_000_000.0, value))
                                .collect()
                        })
                        .map_err(|error| format!("{error:#}"))
                })
                .await
                .map_err(|error| error.to_string())?
            },
            move |result| Message::ChartLoaded(field.clone(), id, result),
        )
    }

    pub fn update(state: &mut App, message: Message) -> Task<Message> {
        match message {
            Message::FileDropped(path) => state.request_parse(path),
            Message::OpenFilePicker => {
                state.show_welcome = false;
                state.active_sidebar = SidebarItem::GraphBuilder;
                App::open_file_picker_task(state.settings.language)
            }
            Message::FileSelected(path) => {
                if let Some(p) = path {
                    state.request_parse(p)
                } else {
                    Task::none()
                }
            }
            Message::ParseComplete(id, path, result) => {
                state.parse_in_flight = false;
                if id == state.load_request_id {
                    state.apply_parse_result(path, result);
                }
                state.start_pending_parse()
            }
            Message::ChartLoaded(field, id, result) => {
                let Some(data) = state.chart_data.get_mut(&field) else {
                    return Task::none();
                };
                if let Some((pending_id, query)) = data.pending {
                    if pending_id == id {
                        data.pending = None;
                        match result {
                            Ok(points) => {
                                data.ready = Some((query, points));
                                data.failed = None;
                            }
                            Err(error) => data.failed = Some((query, error)),
                        }
                        return state.refresh_chart(&field);
                    }
                }
                Task::none()
            }
            Message::AddChart(param) => {
                if !state.active_charts.contains(&param) {
                    state.active_charts.push(param.clone());
                    state.chart_layout.push(ChartLayout::Chart(param.clone()));
                    return state.refresh_chart(&param);
                }
                Task::none()
            }
            Message::RemoveChart(idx) => {
                if idx < state.active_charts.len() {
                    let param = state.active_charts[idx].clone();
                    state.active_charts.remove(idx);
                    ChartLayout::remove(&mut state.chart_layout, &param);
                    state.chart_zoom.remove(&param);
                    state.chart_data.remove(&param);
                    state.cancel_chart_interaction();
                    return state.refresh_charts();
                }
                Task::none()
            }
            Message::ChartDragStart(param) => {
                if (state.active_charts.contains(&param)
                    || state
                        .image_player
                        .track_index(&param)
                        .is_some_and(|track| state.image_player.has_open_track(track)))
                    && state.chart_drag.is_none()
                    && state.chart_resize.is_none()
                {
                    state.cancel_chart_interaction();
                    state.chart_drag = Some(param);
                }
                Task::none()
            }
            Message::ChartDragEntered(param) => {
                if state.chart_drag.as_ref().is_some_and(|source| source != &param) {
                    state.chart_drop_target = Some(param);
                }
                Task::none()
            }
            Message::ChartDragLeft(param) => {
                if state.chart_drop_target.as_ref() == Some(&param) {
                    state.chart_drop_target = None;
                }
                Task::none()
            }
            Message::ChartDroppedOn(target) => {
                let source = state.chart_drag.take();
                state.cancel_chart_interaction();
                if let Some(source) = source {
                    if ChartLayout::move_next_to(&mut state.chart_layout, &source, &target) {
                        return state.refresh_charts();
                    }
                }
                Task::none()
            }
            Message::ChartDroppedIntoOwnRow => {
                let Some(source) = state.chart_drag.take() else {
                    return Task::none();
                };
                state.cancel_chart_interaction();
                if ChartLayout::detach(&mut state.chart_layout, &source) {
                    return state.refresh_charts();
                }
                Task::none()
            }
            Message::ChartResizeStarted {
                path,
                bounds,
                pointer_x,
                ratio,
            } => {
                if bounds.can_resize() && state.chart_drag.is_none() && state.chart_resize.is_none() {
                    state.cancel_chart_interaction();
                    state.chart_resize = Some(ChartResize::new(path, bounds, pointer_x, ratio));
                }
                Task::none()
            }
            Message::ChartResizeMoved(x) => {
                if let Some(resize) = &mut state.chart_resize {
                    resize.move_to(x);
                }
                Task::none()
            }
            Message::ChartPointerReleased => {
                let resize = state.chart_resize.take();
                state.cancel_chart_interaction();
                if let Some(resize) = resize {
                    if ChartLayout::set_split_ratio(
                        &mut state.chart_layout,
                        &resize.path,
                        resize.ratio,
                    ) {
                        return state.refresh_charts();
                    }
                }
                Task::none()
            }
            Message::SetCursorTime(t) => {
                state.cursor_time = Some(t);
                state.playback.seek(t, Instant::now());
                state.image_player.refresh(t)
            }
            Message::AddVideoCard(track) => {
                let Some(topic) = state.image_player.track_topic(track).map(str::to_owned) else {
                    return Task::none();
                };
                if !state.image_player.open_track(track) {
                    return Task::none();
                }
                // Image topic names are distinct from the topic.field keys of charts.
                state.chart_layout.push(ChartLayout::Chart(topic));
                state.image_player.refresh(state.cursor_time.unwrap_or_default())
            }
            Message::RemoveVideoCard(track) => {
                let Some(topic) = state.image_player.track_topic(track).map(str::to_owned) else {
                    return Task::none();
                };
                if !state.image_player.close_track(track) {
                    return Task::none();
                }
                ChartLayout::remove(&mut state.chart_layout, &topic);
                state.cancel_chart_interaction();
                state.refresh_charts()
            }
            Message::TogglePlayback => {
                let duration = state.playback_duration_ms().unwrap_or_default();
                let t = state.playback.toggle(
                    state.cursor_time.unwrap_or_default(),
                    duration,
                    Instant::now(),
                );
                state.cursor_time = Some(t);
                state.image_player.refresh(t)
            }
            Message::PlaybackTick(now) => {
                let duration = state.playback_duration_ms().unwrap_or_default();
                let Some(t) = state.playback.tick(duration, now) else {
                    return Task::none();
                };
                state.cursor_time = Some(t);
                state.image_player.refresh(t)
            }
            Message::VideoFramesLoaded(id, frames) => {
                state
                    .image_player
                    .complete(id, frames, state.cursor_time.unwrap_or_default())
            }
            Message::WindowResized((_, size)) => {
                let width = compute_chart_widget_width(size.width);
                if state.chart_width != width {
                    state.chart_resize = None;
                }
                state.chart_width = width;
                state.refresh_charts()
            }
            Message::ParamSearchChanged(s) => {
                state.param_search = s;
                Task::none()
            }
            Message::ParamGroupToggled(name) => {
                if state.expanded_groups.contains(&name) {
                    state.expanded_groups.remove(&name);
                } else {
                    state.expanded_groups.insert(name);
                }
                Task::none()
            }
            Message::ChartZoom(param, delta) => {
                let delta_y = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y,
                };
                if delta_y == 0.0 {
                    return Task::none();
                }
                let Some(ref records) = state.records else {
                    return Task::none();
                };
                let Some((data_min, data_max)) = Self::chart_time_range(records.as_ref(), &param)
                else {
                    return Task::none();
                };
                let full_range = (data_max - data_min).max(0.001);
                let pivot = state
                    .cursor_time
                    .unwrap_or(data_min)
                    .clamp(data_min, data_max);
                let (v_start, v_end) = state
                    .chart_zoom
                    .get(&param)
                    .copied()
                    .unwrap_or((data_min, data_max));
                let current_range = (v_end - v_start).max(0.001);
                let zoom_factor = if delta_y > 0.0 { 1.0 / 1.15 } else { 1.15 };
                let new_range = (current_range * zoom_factor).clamp(0.001, full_range);
                let half = new_range / 2.0;
                let mut new_start = pivot - half;
                let mut new_end = pivot + half;
                if new_end - new_start > full_range {
                    new_start = data_min;
                    new_end = data_max;
                } else {
                    if new_start < data_min {
                        new_start = data_min;
                        new_end = (data_min + new_range).min(data_max);
                    }
                    if new_end > data_max {
                        new_end = data_max;
                        new_start = (data_max - new_range).max(data_min);
                    }
                }
                if (new_end - new_start) >= full_range * 0.99 {
                    state.chart_zoom.remove(&param);
                } else {
                    state.chart_zoom.insert(param.clone(), (new_start, new_end));
                }
                state.refresh_chart(&param)
            }
            Message::ChartPanStart(param) => {
                if state.chart_zoom.contains_key(&param) {
                    state.chart_pan_state = Some((param, None));
                }
                Task::none()
            }
            Message::ChartPanMove(param, delta_time, current_x) => {
                if let Some((ref pan_param, _)) = state.chart_pan_state {
                    if pan_param != &param {
                        return Task::none();
                    }
                    state.chart_pan_state = Some((param.clone(), Some(current_x)));
                    let Some(ref records) = state.records else {
                        return Task::none();
                    };
                    let Some((data_min, data_max)) =
                        Self::chart_time_range(records.as_ref(), &param)
                    else {
                        return Task::none();
                    };
                    let Some((v_start, v_end)) = state.chart_zoom.get(&param).copied() else {
                        return Task::none();
                    };
                    let current_range = (v_end - v_start).max(0.001);
                    let mut new_start = v_start - delta_time;
                    let mut new_end = v_end - delta_time;
                    if new_start < data_min {
                        new_start = data_min;
                        new_end = (data_min + current_range).min(data_max);
                    }
                    if new_end > data_max {
                        new_end = data_max;
                        new_start = (data_max - current_range).max(data_min);
                    }
                    state.chart_zoom.insert(param.clone(), (new_start, new_end));
                    return state.refresh_chart(&param);
                }
                Task::none()
            }
            Message::ChartPanEnd => {
                state.chart_pan_state = None;
                Task::none()
            }
            Message::ToggleLogInfo => {
                state.show_log_info = !state.show_log_info;
                state.playback.pause();
                if !state.show_log_info {
                    state.log_info_search.clear();
                }
                Task::none()
            }
            Message::LogInfoSearchChanged(value) => {
                state.log_info_search = value;
                Task::none()
            }
            Message::SidebarSelected(item) => {
                state.cancel_chart_interaction();
                state.playback.pause();
                state.show_welcome = false;
                state.active_sidebar = item;
                Task::none()
            }
            Message::SettingsLanguageChanged(language) => {
                state.settings.language = language;
                state.save_settings()
            }
            Message::SettingsPaletteChanged(value) => {
                state.settings.palette = config::normalize_palette(&value);
                state.save_settings()
            }
            Message::SettingsServerAddressChanged(value) => {
                state.server_address_input = value;
                Task::none()
            }
            Message::SettingsSaveServerAddress => {
                state.settings.server_address = state.server_address_input.trim().to_owned();
                state.save_settings()
            }
            Message::SettingsSaved(result) => state.settings_saved(result),
            Message::SettingsStrictTableFileBindingChanged(value) => {
                state.settings.strict_table_file_binding = value;
                state.save_settings()
            }
            Message::SettingsShowFlightModeMarkersChanged(value) => {
                state.settings.show_flight_mode_markers = value;
                state.save_settings()
            }
            Message::SettingsMaxChartPointsChanged(value) => {
                state.max_chart_points_input = value;
                let parsed_points = state
                    .max_chart_points_input
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|v| *v >= 10 && *v <= 100_000);
                if let Some(parsed_points) = parsed_points {
                    state.settings.max_chart_points = parsed_points;
                    Task::batch([state.save_settings(), state.refresh_charts()])
                } else {
                    state.settings_status = Some(
                        state
                            .settings
                            .language
                            .text(
                                "MAX_CHART_POINTS must be a number from 10 to 100000",
                                "MAX_CHART_POINTS должен быть числом от 10 до 100000",
                            )
                            .to_string(),
                    );
                    Task::none()
                }
            }
            Message::SettingsOpenConfigRequested => state.open_config_file_task(),
            Message::SettingsOpenConfigFinished(result) => {
                match result {
                    Ok(()) => {
                        let path = config::config_path();
                        state.settings_status = Some(localized_format!(
                            state.settings.language,
                            "Configuration opened: {}",
                            "Открыт конфиг: {}",
                            path.display()
                        ));
                    }
                    Err(e) => {
                        state.settings_status = Some(e);
                    }
                }
                Task::none()
            }
            Message::TableSelected(table) => {
                if state.active_table != table && state.table_filter_draft.is_some() {
                    state.table_filter_draft =
                        Some(state.table_filters.get(&table).cloned().unwrap_or_default());
                }
                state.active_table = table;
                Task::none()
            }
            Message::TableSortRequested(table, name) => {
                let Some(column) = table_schema(table)
                    .columns
                    .iter()
                    .find(|column| column.name == name)
                else {
                    return Task::none();
                };
                let ascending = !state
                    .table_sorts
                    .get(&table)
                    .is_some_and(|sort| sort.column == name && sort.ascending);
                let rows = state.table_rows.get(&table).map_or(&[][..], Vec::as_slice);
                let language = state.settings.language;
                let choices = column.choices(&state.table_rows, language);
                state.table_sorts.insert(
                    table,
                    TableSort::new(rows, column, &choices, language, ascending),
                );
                Task::none()
            }
            Message::TableFiltersToggled => {
                state.table_filter_draft = state.table_filter_draft.is_none().then(|| {
                    state
                        .table_filters
                        .get(&state.active_table)
                        .cloned()
                        .unwrap_or_default()
                });
                Task::none()
            }
            Message::TableFilterChanged(change) => {
                if let Some(filters) = &mut state.table_filter_draft {
                    match change {
                        TableFilterChange::Query(value) => filters.query = value,
                        TableFilterChange::Selection(column, value) if value.is_empty() => {
                            filters.selections.remove(column);
                        }
                        TableFilterChange::Selection(column, value) => {
                            filters.selections.insert(column, value);
                        }
                        TableFilterChange::DateColumn(column) => filters.date_column = column,
                        TableFilterChange::DateFrom(value) => filters.date_from = value,
                        TableFilterChange::DateTo(value) => filters.date_to = value,
                    }
                }
                Task::none()
            }
            Message::TableFiltersApplied => {
                if let Some(filters) = &state.table_filter_draft {
                    if let Ok((from, to)) = filters.date_range() {
                        if from.is_none()
                            && to.is_none()
                            && filters.selections.is_empty()
                            && filters.query.trim().is_empty()
                        {
                            state.table_filters.remove(&state.active_table);
                        } else {
                            state
                                .table_filters
                                .insert(state.active_table, filters.clone());
                        }
                    }
                }
                Task::none()
            }
            Message::TableFiltersReset => {
                state.table_filters.remove(&state.active_table);
                state.table_filter_draft = Some(TableFilters::default());
                Task::none()
            }
            Message::TableAddRow(table) => {
                if state.table_read_error.is_some() {
                    return Task::none();
                }
                let id = match RecordId::new() {
                    Ok(id) => id,
                    Err(error) => {
                        state.table_save_error = Some(error.to_string());
                        return Task::none();
                    }
                };
                let cells = table_schema(table)
                    .columns
                    .iter()
                    .map(|column| (column.name.to_owned(), String::new()))
                    .collect();
                state.table_rows.entry(table).or_default().push(TableRow {
                    id,
                    cells,
                    files: Vec::new(),
                });
                if state.table_filters.remove(&table).is_some()
                    && state.active_table == table
                    && state.table_filter_draft.is_some()
                {
                    state.table_filter_draft = Some(TableFilters::default());
                }
                state.table_changed()
            }
            Message::TableRemoveRow(table, row_id) => {
                let Some(rows) = state.table_rows.get_mut(&table) else {
                    return Task::none();
                };
                let Some(index) = rows.iter().position(|row| row.id == row_id) else {
                    return Task::none();
                };
                rows.remove(index);
                if state
                    .active_file_manager
                    .is_some_and(|target| target.table == table && target.row_id == row_id)
                {
                    state.active_file_manager = None;
                }
                state.table_changed()
            }
            Message::TableCellChanged {
                table,
                row_id,
                column,
                value,
            } => {
                let Some(row) = state.table_row_mut(table, row_id) else {
                    return Task::none();
                };
                if row.cells.get(&column) == Some(&value) {
                    return Task::none();
                }
                row.cells.insert(column, value);
                state.table_changed()
            }
            Message::TableOpenFileManager(table, row_id) => {
                state.attachment_error = None;
                state.active_file_manager = Some(TableFileManagerTarget { table, row_id });
                Task::none()
            }
            Message::TableCloseFileManager => {
                state.active_file_manager = None;
                Task::none()
            }
            Message::TableAddFiles(table, row_id) => {
                App::open_table_files_picker_task(table, row_id, state.settings.language)
            }
            Message::TableFilesSelected(table, row_id, files) => {
                state.attachment_error = None;
                if state.settings.strict_table_file_binding {
                    let conflict = state.table_rows.iter().any(|(&other_table, rows)| {
                        rows.iter()
                            .filter(|row| other_table != table || row.id != row_id)
                            .flat_map(|row| &row.files)
                            .any(|file| files.contains(&file.local_path))
                    });
                    if conflict {
                        state.attachment_error = Some(
                            state
                                .settings
                                .language
                                .text(
                                    "A selected path is already attached to another record.",
                                    "Один из выбранных путей уже привязан к другой записи.",
                                )
                                .to_owned(),
                        );
                        return Task::none();
                    }
                }
                let Some(row) = state.table_row_mut(table, row_id) else {
                    return Task::none();
                };
                let mut attachments: Vec<Attachment> = Vec::new();
                for local_path in files {
                    if row
                        .files
                        .iter()
                        .chain(&attachments)
                        .any(|file| file.local_path == local_path)
                    {
                        continue;
                    }
                    match RecordId::new() {
                        Ok(id) => attachments.push(Attachment { id, local_path }),
                        Err(error) => {
                            state.table_save_error = Some(error.to_string());
                            return Task::none();
                        }
                    }
                }
                if attachments.is_empty() {
                    return Task::none();
                }
                row.files.extend(attachments);
                state.table_changed()
            }
            Message::TableRemoveFile(table, row_id, file_id) => {
                let Some(row) = state.table_row_mut(table, row_id) else {
                    return Task::none();
                };
                let Some(index) = row.files.iter().position(|file| file.id == file_id) else {
                    return Task::none();
                };
                row.files.remove(index);
                state.table_changed()
            }
            Message::TableOpenFileInGraph(table, row_id, file_id) => {
                let Some(path) = state
                    .table_rows
                    .get(&table)
                    .and_then(|rows| rows.iter().find(|row| row.id == row_id))
                    .and_then(|row| row.files.iter().find(|file| file.id == file_id))
                    .map(|file| file.local_path.clone())
                else {
                    return Task::none();
                };
                state.request_parse(path)
            }
            Message::SaveTableDataFinished(result) => {
                state.table_save_in_flight = false;
                match result {
                    Ok(()) if state.table_dirty => state.start_table_save(),
                    Ok(()) => {
                        state.table_save_error = None;
                        state.close_if_saved()
                    }
                    Err(error) => {
                        state.table_dirty = true;
                        state.table_save_error = Some(error);
                        Task::none()
                    }
                }
            }
            Message::RetryTableSave => state.start_table_save(),
            Message::WindowCloseRequested(id) => {
                if state.table_save_in_flight || state.table_dirty || state.settings_save_in_flight
                {
                    state.close_after_save = Some(id);
                    state.start_table_save()
                } else {
                    window::close(id)
                }
            }
            Message::DiscardUnsavedTablesAndClose => {
                state.table_dirty = false;
                state.table_save_error = None;
                state.close_if_saved()
            }
            Message::ProfileNameChanged(value) => {
                state.profile_name = value;
                Task::none()
            }
            Message::ProfileEmailChanged(value) => {
                state.profile_email = value;
                Task::none()
            }
            Message::ProfileBioChanged(value) => {
                state.profile_bio = value;
                Task::none()
            }
            Message::ProfileAvatarPick => App::open_avatar_picker_task(state.settings.language),
            Message::ProfileAvatarSelected(path) => {
                if let Some(path) = path {
                    state.profile_avatar_path = Some(path.to_string_lossy().into_owned());
                }
                Task::none()
            }
            Message::ProfileSaveChanges => {
                if state.profile_name.trim().is_empty() || state.profile_email.trim().is_empty() {
                    state.profile_status = Some(ProfileStatus::MissingProfileFields);
                    return Task::none();
                }
                if !state.profile_email.contains('@') {
                    state.profile_status = Some(ProfileStatus::InvalidEmail);
                    return Task::none();
                }
                if state.config_read_error.is_some() {
                    state.profile_status = Some(ProfileStatus::SaveFailed);
                    return Task::none();
                }
                state.settings.local_profile = Some(LocalProfile {
                    name: state.profile_name.trim().to_owned(),
                    email: state.profile_email.trim().to_owned(),
                    bio: state.profile_bio.clone(),
                    avatar_path: state.profile_avatar_path.clone(),
                });
                state.profile_status = None;
                state.profile_save_pending = true;
                state.save_settings()
            }
            Message::EscapeToWelcome => {
                let was_dragging = state.chart_drag.is_some() || state.chart_resize.is_some();
                state.cancel_chart_interaction();
                if was_dragging {
                    return Task::none();
                }
                state.show_welcome = true;
                state.playback.pause();
                state.active_file_manager = None;
                state.load_request_id += 1;
                state.pending_parse = None;
                state.is_loading = false;
                Task::none()
            }
        }
    }

    pub fn view(&self) -> iced::Element<'_, Message> {
        if self.close_after_save.is_some() && self.table_save_error.is_some() {
            return crate::ui::table_view(self);
        }
        if self.is_loading {
            return loading_view(self);
        }
        if self.show_welcome {
            return welcome_view(self);
        }
        match self.active_sidebar {
            SidebarItem::GraphBuilder => {
                if self.records.is_none() {
                    graph_builder_empty_view(self)
                } else {
                    charts_view(self)
                }
            }
            SidebarItem::Table => crate::ui::table_view(self),
            SidebarItem::Profile => profile_view(self),
            SidebarItem::Settings => settings_view(self),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::with_settings(AppConfig::default(), None, Ok((TableRows::new(), false)))
    }

    #[test]
    fn each_table_sorts_independently_without_reordering_stored_records() {
        let mut app = app();
        app.table_rows = table::decode_tables(
            r#"{
            "Flights":[
                {"cells":{"mission":"Zebra"}},
                {"cells":{"mission":"alfa"}}
            ],
            "Missions":[
                {"id":"00000000000000000000000000000001","cells":{"missionObjective":"Zebra"}},
                {"id":"00000000000000000000000000000002","cells":{"missionObjective":"alfa"}}
            ],
            "Drones":[
                {"cells":{"factoryNumber":"Z-1"}},
                {"cells":{"factoryNumber":"a-1"}}
            ]
        }"#,
        )
        .unwrap()
        .0;

        for (table, column) in [
            (TableId::Flights, "mission"),
            (TableId::Missions, "missionObjective"),
            (TableId::Drones, "factoryNumber"),
        ] {
            let first = app.table_rows[&table][0].id;
            let second = app.table_rows[&table][1].id;
            let _ = App::update(&mut app, Message::TableSortRequested(table, column));
            assert_eq!(app.table_sorts[&table].position(second), 0);
            let _ = App::update(&mut app, Message::TableSortRequested(table, column));
            assert_eq!(app.table_sorts[&table].position(first), 0);
            assert_eq!(app.table_rows[&table][0].id, first);
        }
        assert!(app.table_sorts.values().all(|sort| !sort.ascending));
        assert!(!app.table_save_in_flight);
        assert!(!app.table_dirty);
    }

    #[test]
    fn filters_combine_date_metadata_and_choices_with_sorting() {
        let mut app = app();
        app.table_rows = table::decode_tables(
            r#"{
                "Flights":[
                    {"cells":{"testDate":"2026-10-10","mission":"Inspection","state":"Готов к вылету","flightTime":"12"}},
                    {"cells":{"testDate":"2026-10-01","mission":"Inspection","state":"Готов к вылету","flightTime":"2"}},
                    {"cells":{"testDate":"2026-09-30","mission":"Inspection","state":"Готов к вылету","flightTime":"1"}},
                    {"cells":{"testDate":"2026-10-02","mission":"Mapping","state":"Готов к вылету","flightTime":"3"}},
                    {"cells":{"testDate":"2026-10-05","mission":"Inspection","state":"Уничтожен","flightTime":"5"}}
                ],
                "Missions":[{"cells":{"missionObjective":"Inspection"}},{"cells":{"missionObjective":"Mapping"}}]
            }"#,
        )
        .unwrap()
        .0;
        let flights = TableId::Flights;
        let missions = TableId::Missions;
        let _ = App::update(&mut app, Message::TableFiltersToggled);
        for change in [
            TableFilterChange::Query("INSPECT".into()),
            TableFilterChange::Selection("state", "Готов к вылету".into()),
            TableFilterChange::DateFrom("2026-10-01".into()),
            TableFilterChange::DateTo("2026-10-10".into()),
        ] {
            let _ = App::update(&mut app, Message::TableFilterChanged(change));
        }
        assert_eq!(app.visible_table_rows(flights).len(), 5);
        let _ = App::update(&mut app, Message::TableFiltersApplied);
        let _ = App::update(&mut app, Message::TableSortRequested(flights, "flightTime"));
        {
            let rows = app.visible_table_rows(flights);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].cells["flightTime"], "2");
            assert_eq!(rows[1].cells["flightTime"], "12");
        }
        let _ = App::update(
            &mut app,
            Message::TableFilterChanged(TableFilterChange::DateFrom("2026-10-11".into())),
        );
        let _ = App::update(&mut app, Message::TableFiltersApplied);
        assert_eq!(app.visible_table_rows(flights).len(), 2);

        let _ = App::update(&mut app, Message::TableSelected(missions));
        assert_eq!(app.visible_table_rows(missions).len(), 2);
        let _ = App::update(&mut app, Message::TableFiltersReset);
        let _ = App::update(&mut app, Message::TableSelected(flights));
        assert_eq!(
            app.table_filter_draft.as_ref().unwrap().date_from,
            "2026-10-01"
        );
        let _ = App::update(&mut app, Message::TableFiltersToggled);
        assert!(app.table_filter_draft.is_none());
        assert_eq!(app.visible_table_rows(flights).len(), 2);
        let _ = App::update(&mut app, Message::TableFiltersToggled);
        let _ = App::update(&mut app, Message::TableFiltersReset);
        assert_eq!(app.visible_table_rows(flights).len(), 5);
        assert!(!app.table_save_in_flight);
        assert!(!app.table_dirty);
    }

    #[test]
    fn configuration_read_error_prevents_a_save() {
        let mut app = App::with_settings(
            AppConfig::default(),
            Some("invalid TOML".into()),
            Ok((TableRows::new(), false)),
        );
        let _ = App::update(&mut app, Message::SettingsPaletteChanged("onedark".into()));
        assert!(!app.settings_dirty);
        assert!(!app.settings_save_in_flight);
        assert_eq!(app.settings_status.as_deref(), Some("invalid TOML"));
    }

    #[test]
    fn cancelling_the_avatar_picker_preserves_the_existing_avatar() {
        let mut app = app();
        app.profile_avatar_path = Some("avatar.png".into());
        let _ = App::update(&mut app, Message::ProfileAvatarSelected(None));
        assert_eq!(app.profile_avatar_path.as_deref(), Some("avatar.png"));
    }

    #[test]
    fn strict_binding_blocks_a_path_in_another_record() {
        let mut app = app();
        let table = TableId::Flights;
        let _ = App::update(&mut app, Message::TableAddRow(table));
        let _ = App::update(&mut app, Message::TableAddRow(table));
        let first = app.table_rows[&table][0].id;
        let second = app.table_rows[&table][1].id;
        let path = PathBuf::from("flight.ulg");
        let _ = App::update(
            &mut app,
            Message::TableFilesSelected(table, first, vec![path.clone()]),
        );
        app.settings.strict_table_file_binding = true;
        let _ = App::update(
            &mut app,
            Message::TableFilesSelected(table, second, vec![path.clone()]),
        );
        assert!(app.table_rows[&table][1].files.is_empty());
        assert!(app.attachment_error.is_some());
        app.settings.strict_table_file_binding = false;
        let _ = App::update(
            &mut app,
            Message::TableFilesSelected(table, second, vec![path]),
        );
        assert_eq!(app.table_rows[&table][1].files.len(), 1);
    }

    #[test]
    fn server_address_draft_only_queues_a_save_on_submit() {
        let mut app = app();
        let initial = app.settings.server_address.clone();
        let _ = App::update(
            &mut app,
            Message::SettingsServerAddressChanged("http://new:8080".into()),
        );
        assert_eq!(app.settings.server_address, initial);
        assert!(!app.settings_save_in_flight);
        let _ = App::update(&mut app, Message::SettingsSaveServerAddress);
        assert_eq!(app.settings.server_address, "http://new:8080");
        assert!(app.settings_save_in_flight);
        let _ = App::update(&mut app, Message::SettingsPaletteChanged("onedark".into()));
        assert!(app.settings_dirty);
        let _ = App::update(&mut app, Message::SettingsSaved(Ok(())));
        assert!(app.settings_save_in_flight);
        assert!(!app.settings_dirty);
    }

    #[test]
    fn chart_moves_into_nested_splits_and_reclaims_space_when_removed() {
        use ChartLayout::{Chart, Split};

        let chart = |field: &str| Chart(field.into());
        let split = |left, right| Split {
            left: Box::new(left),
            right: Box::new(right),
            ratio: 0.5,
        };
        let mut app = app();
        app.records = Some(Arc::<ParsedLog>::default());
        app.settings.max_chart_points = 5_000;
        for field in ["A", "B", "C", "D"] {
            app.chart_zoom.insert(field.into(), (0.0, 100.0));
            let _ = App::update(&mut app, Message::AddChart(field.into()));
        }
        let full_width_query = app.chart_query("B").unwrap();
        assert_eq!(
            app.chart_layout,
            vec![chart("A"), chart("B"), chart("C"), chart("D")]
        );

        let _ = App::update(&mut app, Message::SetCursorTime(37.5));
        let move_chart = |app: &mut App, source: &str, target: &str| {
            let _ = App::update(app, Message::ChartDragStart(source.into()));
            let _ = App::update(app, Message::ChartDroppedOn(target.into()));
        };
        move_chart(&mut app, "B", "A");
        move_chart(&mut app, "C", "B");
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), split(chart("B"), chart("C"))), chart("D")]
        );
        assert!(app.chart_query("B").unwrap().limit < full_width_query.limit);
        assert_eq!(app.cursor_time, Some(37.5));

        let _ = App::update(&mut app, Message::ChartDragStart("B".into()));
        let _ = App::update(&mut app, Message::ChartDroppedIntoOwnRow);
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), chart("C")), chart("B"), chart("D")]
        );
        assert_eq!(app.chart_query("B"), Some(full_width_query));
        assert_eq!(app.cursor_time, Some(37.5));
        assert_eq!(app.active_charts, ["A", "B", "C", "D"]);
        assert!(app.chart_drag.is_none());

        let _ = App::update(&mut app, Message::ChartDroppedIntoOwnRow);
        let _ = App::update(&mut app, Message::ChartDragStart("B".into()));
        let _ = App::update(&mut app, Message::ChartDroppedIntoOwnRow);
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), chart("C")), chart("B"), chart("D")]
        );

        move_chart(&mut app, "B", "D");
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), chart("C")), split(chart("D"), chart("B"))]
        );
        let _ = App::update(&mut app, Message::RemoveChart(3));
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), chart("C")), chart("B")]
        );
        assert_eq!(app.chart_query("B"), Some(full_width_query));

        move_chart(&mut app, "A", "A");
        let _ = App::update(&mut app, Message::ChartDragStart("C".into()));
        let _ = App::update(&mut app, Message::ChartDragEntered("B".into()));
        let _ = App::update(&mut app, Message::ChartPointerReleased);
        assert_eq!(
            app.chart_layout,
            vec![split(chart("A"), chart("C")), chart("B")]
        );
        assert!(app.chart_drag.is_none());
        assert!(app.chart_drop_target.is_none());
    }

    #[test]
    fn chart_divider_previews_and_commits_only_the_selected_split() {
        use crate::chart_layout::{SplitSide, MIN_CARD_WIDTH};

        let mut app = app();
        app.records = Some(Arc::<ParsedLog>::default());
        app.settings.max_chart_points = 5_000;
        let _ = App::update(
            &mut app,
            Message::WindowResized((
                window::Id::unique(),
                iced::Size::new(2_000.0, 900.0),
            )),
        );
        for field in ["A", "B", "C"] {
            app.chart_zoom.insert(field.into(), (0.0, 100.0));
            let _ = App::update(&mut app, Message::AddChart(field.into()));
        }
        for (source, target) in [("B", "A"), ("C", "B")] {
            let _ = App::update(&mut app, Message::ChartDragStart(source.into()));
            let _ = App::update(&mut app, Message::ChartDroppedOn(target.into()));
        }
        let original_a = app.chart_query("A").unwrap();
        let original_b = app.chart_query("B").unwrap();
        let original_c = app.chart_query("C").unwrap();
        let _ = App::update(&mut app, Message::SetCursorTime(20.0));
        let ChartLayout::Split { left, right, ratio } = &app.chart_layout[0] else {
            panic!("Expected two side-by-side regions");
        };
        let (_, width) =
            SplitBounds::new(app.chart_width + 2.0 * CHART_CARD_PADDING, left, right).widths(*ratio);
        let ChartLayout::Split { left, right, ratio } = &**right else {
            panic!("Expected a nested split");
        };
        let bounds = SplitBounds::new(width, left, right);
        let start = Message::ChartResizeStarted {
            path: SplitPath {
                row: 0,
                sides: vec![SplitSide::Right],
            },
            bounds,
            pointer_x: 400.0,
            ratio: *ratio,
        };

        let _ = App::update(&mut app, start.clone());
        let _ = App::update(&mut app, Message::ChartResizeMoved(260.0));
        let preview_ratio = app.chart_resize.as_ref().unwrap().ratio;
        let (left, right) = bounds.widths(preview_ratio);
        assert!((right - left - 280.0).abs() < 0.001);
        assert_eq!(app.chart_query("B"), Some(original_b));

        let _ = App::update(&mut app, Message::ChartResizeMoved(-10_000.0));
        let preview_ratio = app.chart_resize.as_ref().unwrap().ratio;
        let (left, _) = bounds.widths(preview_ratio);
        assert!((left - MIN_CARD_WIDTH).abs() < 0.001);

        let _ = App::update(&mut app, Message::EscapeToWelcome);
        assert!(app.chart_resize.is_none());
        assert_eq!(app.chart_query("B"), Some(original_b));

        let _ = App::update(&mut app, start);
        let _ = App::update(&mut app, Message::ChartResizeMoved(260.0));
        let _ = App::update(&mut app, Message::ChartPointerReleased);
        assert!(app.chart_resize.is_none());
        assert_eq!(app.chart_query("A"), Some(original_a));
        assert!(app.chart_query("B").unwrap().limit < original_b.limit);
        assert!(app.chart_query("C").unwrap().limit > original_c.limit);
        assert_eq!(app.cursor_time, Some(20.0));
    }


    #[test]
    fn video_cards_share_the_chart_layout_and_can_be_reopened() {
        let directory = tempfile::tempdir().unwrap();
        let metadata = directory.path().join("metadata.yaml");
        fs::write(
                &metadata,
                "rosbag2_bagfile_information:\n  storage_identifier: mcap\n  relative_file_paths: [video.mcap]\n",
            ).unwrap();
        let file = fs::File::create(directory.path().join("video.mcap")).unwrap();
        let mut writer = mcap::Writer::new(file).unwrap();
        let schema = writer
            .add_schema(
                "sensor_msgs/msg/CompressedImage",
                "ros2msg",
                b"uint8[] data\n",
            )
            .unwrap();
        let channel_id = writer
            .add_channel(schema, "/camera", "cdr", &Default::default())
            .unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1, 1)
            .write_to(&mut png, image::ImageOutputFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut message = vec![0, 1, 0, 0];
        message.extend((png.len() as u32).to_le_bytes());
        message.extend(png);
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id,
                    sequence: 0,
                    log_time: 10,
                    publish_time: 10,
                },
                &message,
            )
            .unwrap();
        writer.finish().unwrap();
        drop(writer);

        let mut app = app();
        let log = Arc::new(parse_log(&metadata).unwrap());
        app.apply_parse_result(metadata, Ok(log));
        assert!(app.chart_layout.is_empty());
        let _ = App::update(&mut app, Message::AddChart("A.value".to_owned()));
        let _ = App::update(&mut app, Message::AddVideoCard(0));
        let _ = App::update(&mut app, Message::AddVideoCard(0));
        assert_eq!(app.chart_layout.len(), 2);
        assert!(app.image_player.has_open_track(0));

        let _ = App::update(&mut app, Message::ChartDragStart("/camera".to_owned()));
        let _ = App::update(&mut app, Message::ChartDroppedOn("A.value".to_owned()));
        assert!(matches!(
            app.chart_layout.as_slice(),
            [ChartLayout::Split { .. }]
        ));

        let _ = App::update(&mut app, Message::RemoveVideoCard(0));
        assert_eq!(app.chart_layout, [ChartLayout::Chart("A.value".to_owned())]);
        assert!(!app.image_player.has_open_track(0));
        let _ = App::update(&mut app, Message::AddVideoCard(0));
        assert_eq!(app.chart_layout.len(), 2);
        assert!(app.image_player.has_open_track(0));
    }

    #[test]
    fn chart_keeps_its_last_rendered_points_during_zoom_and_resize() {
        let mut app = app();
        let field = "GPS.Lat";
        app.records = Some(Arc::<ParsedLog>::default());
        app.settings.max_chart_points = 5_000;
        app.chart_zoom.insert(field.into(), (0.0, 100.0));
        let _ = App::update(&mut app, Message::AddChart(field.into()));
        let (id, first_query) = app.chart_data[field].pending.unwrap();
        assert_eq!(app.chart_display(field, first_query), (None, None));
        let first_points: ChartPoints = Arc::from([(0.0, 0.0), (100.0, 1.0)]);
        let _ = App::update(
            &mut app,
            Message::ChartLoaded(field.into(), id, Ok(first_points.clone())),
        );

        app.chart_zoom.insert(field.into(), (10.0, 70.0));
        let _ = app.refresh_chart(field);
        let (zoom_id, zoom_query) = app.chart_data[field].pending.unwrap();
        assert_eq!(
            app.chart_display(field, zoom_query),
            (Some(&first_points), None)
        );

        let window = window::Id::unique();
        let _ = App::update(
            &mut app,
            Message::WindowResized((window, iced::Size::new(1500.0, 900.0))),
        );
        let resized_query = app.chart_query(field).unwrap();
        assert_ne!(zoom_query.limit, resized_query.limit);
        assert_eq!(
            app.chart_display(field, resized_query),
            (Some(&first_points), None)
        );
        let _ = App::update(
            &mut app,
            Message::WindowResized((window, iced::Size::new(1501.0, 901.0))),
        );
        assert_eq!(app.chart_query(field), Some(resized_query));
        assert_eq!(app.chart_data[field].pending, Some((zoom_id, zoom_query)));

        let zoom_points: ChartPoints = Arc::from([(10.0, 0.25), (70.0, 0.75)]);
        let _ = App::update(
            &mut app,
            Message::ChartLoaded(field.into(), zoom_id, Ok(zoom_points.clone())),
        );
        let (resize_id, pending_resize) = app.chart_data[field].pending.unwrap();
        assert_eq!(pending_resize, resized_query);
        assert_eq!(
            app.chart_display(field, resized_query),
            (Some(&zoom_points), None)
        );

        let _ = App::update(
            &mut app,
            Message::ChartLoaded(field.into(), resize_id, Err("read error".into())),
        );
        assert!(app.chart_data[field].pending.is_none());
        assert_eq!(
            app.chart_display(field, resized_query),
            (Some(&zoom_points), Some("read error"))
        );
    }

    #[test]
    fn stale_open_result_cannot_replace_or_clear_the_latest_recording() {
        let mut app = app();
        let first = PathBuf::from("first.ulg");
        let latest = PathBuf::from("latest.ulg");
        let _first_task = App::update(&mut app, Message::FileDropped(first.clone()));
        let first_id = app.load_request_id;
        let _latest_task = App::update(&mut app, Message::FileDropped(latest.clone()));
        let latest_id = app.load_request_id;
        assert_eq!(app.pending_parse, Some((latest_id, latest.clone())));

        let _ = App::update(
            &mut app,
            Message::ParseComplete(first_id, first, Err("failed".into())),
        );
        assert!(app.is_loading);
        assert!(app.load_error.is_none());
        assert!(app.pending_parse.is_none());

        let _ = App::update(
            &mut app,
            Message::ParseComplete(latest_id, latest, Ok(Arc::default())),
        );
        assert_eq!(app.file_path, "latest.ulg");
        assert!(app.records.is_some());

        let _ = App::update(&mut app, Message::FileDropped(PathBuf::from("invalid.ulg")));
        let current = app.load_request_id;
        let _ = App::update(
            &mut app,
            Message::ParseComplete(current, PathBuf::from("invalid.ulg"), Err("bad log".into())),
        );
        assert_eq!(app.file_path, "latest.ulg");
        assert_eq!(app.load_error.as_deref(), Some("bad log"));
    }

    #[test]
    fn table_edits_queue_the_latest_snapshot_behind_an_active_write() {
        let mut app = app();
        let _first_save = App::update(&mut app, Message::TableAddRow(TableId::Flights));
        let id = app.table_rows[&TableId::Flights][0].id;
        for value in ["old", "latest"] {
            let _ = App::update(
                &mut app,
                Message::TableCellChanged {
                    table: TableId::Flights,
                    row_id: id,
                    column: "note".into(),
                    value: value.into(),
                },
            );
            assert!(app.table_save_in_flight);
            assert!(app.table_dirty);
        }
        let _ = App::update(&mut app, Message::SaveTableDataFinished(Ok(())));
        assert!(app.table_save_in_flight);
        assert!(!app.table_dirty);
        assert_eq!(app.table_rows[&TableId::Flights][0].cells["note"], "latest");
        let _ = App::update(
            &mut app,
            Message::SaveTableDataFinished(Err("disk full".into())),
        );
        assert!(app.table_dirty);
        assert_eq!(app.table_save_error.as_deref(), Some("disk full"));
        let _ = App::update(&mut app, Message::RetryTableSave);
        let _ = App::update(&mut app, Message::SaveTableDataFinished(Ok(())));
        assert!(!app.table_dirty);
        assert!(app.table_save_error.is_none());
    }

    #[test]
    fn attachment_dialog_result_for_a_deleted_row_cannot_attach_to_its_neighbor() {
        let mut app = app();
        let _ = App::update(&mut app, Message::TableAddRow(TableId::Flights));
        let _ = App::update(&mut app, Message::TableAddRow(TableId::Flights));
        let removed = app.table_rows[&TableId::Flights][0].id;
        let _ = App::update(&mut app, Message::TableRemoveRow(TableId::Flights, removed));
        let _ = App::update(
            &mut app,
            Message::TableFilesSelected(TableId::Flights, removed, vec![PathBuf::from("new.ulg")]),
        );
        assert!(app.table_rows[&TableId::Flights][0].files.is_empty());
    }
}
