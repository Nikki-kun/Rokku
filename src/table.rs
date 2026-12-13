use crate::language::Language;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde::{Deserialize, Deserializer, Serialize};

pub type TableRows = HashMap<TableId, Vec<TableRow>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TableId {
    Flights,
    Missions,
    Drones,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableColumnType {
    Text,
    Textarea,
    Number,
    Date,
    Select,
}

#[derive(Debug, Clone, Copy)]
pub struct TableColumnSchema {
    pub name: &'static str,
    pub display_name: &'static str,
    english_name: &'static str,
    pub column_type: TableColumnType,
    pub required: bool,
    pub reference: Option<TableId>,
    pub options: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct TableSchema {
    pub id: TableId,
    pub display_name: &'static str,
    english_name: &'static str,
    pub columns: &'static [TableColumnSchema],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableRow {
    #[serde(default)]
    pub id: RecordId,
    pub cells: HashMap<String, String>,
    #[serde(default, deserialize_with = "read_attachments")]
    pub files: Vec<Attachment>,
}

#[derive(Debug, Clone)]
pub struct TableFilters {
    pub query: String,
    pub selections: HashMap<&'static str, String>,
    pub date_column: String,
    pub date_from: String,
    pub date_to: String,
}

impl Default for TableFilters {
    fn default() -> Self {
        Self {
            query: String::new(),
            selections: HashMap::new(),
            date_column: "testDate".into(),
            date_from: String::new(),
            date_to: String::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DateRangeError {
    InvalidDate,
    Reversed,
}

impl DateRangeError {
    pub fn label(&self, language: Language) -> &'static str {
        match self {
            Self::InvalidDate => language.text(
                "Enter a valid date in YYYY-MM-DD format.",
                "Введите корректную дату в формате ГГГГ-ММ-ДД.",
            ),
            Self::Reversed => language.text(
                "The start date must be on or before the end date.",
                "Начальная дата должна быть не позже конечной.",
            ),
        }
    }
}

impl TableFilters {
    pub fn date_range(&self) -> Result<(Option<NaiveDate>, Option<NaiveDate>), DateRangeError> {
        let parse = |value: &str| {
            if value.trim().is_empty() {
                Ok(None)
            } else {
                parse_date(value)
                    .map(Some)
                    .ok_or(DateRangeError::InvalidDate)
            }
        };
        let from = parse(&self.date_from)?;
        let to = parse(&self.date_to)?;
        if matches!((from, to), (Some(from), Some(to)) if from > to) {
            return Err(DateRangeError::Reversed);
        }
        Ok((from, to))
    }

    pub fn matching_rows<'a>(
        &self,
        tables: &'a TableRows,
        table: TableId,
        language: Language,
    ) -> Vec<&'a TableRow> {
        let query = self.query.trim().to_lowercase();
        let columns = table_schema(table).columns;
        let search_labels: HashMap<_, _> = columns
            .iter()
            .filter(|column| !query.is_empty() && column.column_type == TableColumnType::Select)
            .map(|column| {
                let labels: HashMap<_, _> = column
                    .choices(tables, language)
                    .into_iter()
                    .map(|choice| (choice.value, choice.label))
                    .collect();
                (column.name, labels)
            })
            .collect();
        let Ok((from, to)) = self.date_range() else {
            return Vec::new();
        };

        tables
            .get(&table)
            .into_iter()
            .flatten()
            .filter(|row| {
                self.selections
                    .iter()
                    .all(|(column, value)| row.cells.get(*column) == Some(value))
            })
            .filter(|row| {
                (from.is_none() && to.is_none())
                    || row
                        .cells
                        .get(&self.date_column)
                        .and_then(|value| parse_date(value))
                        .is_some_and(|date| {
                            from.is_none_or(|from| date >= from) && to.is_none_or(|to| date <= to)
                        })
            })
            .filter(|row| {
                query.is_empty()
                    || columns.iter().any(|column| {
                        row.cells.get(column.name).is_some_and(|value| {
                            let label = search_labels
                                .get(column.name)
                                .and_then(|labels| labels.get(value))
                                .map(String::as_str)
                                .unwrap_or_else(|| column.fallback_label(value, language));
                            label.to_lowercase().contains(&query)
                        })
                    })
            })
            .collect()
    }
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    let value = value.trim();
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    (value.len() == 10 && date.format("%Y-%m-%d").to_string() == value).then_some(date)
}

#[derive(Debug)]
pub struct TableSort {
    pub column: &'static str,
    pub ascending: bool,
    positions: HashMap<RecordId, usize>,
}

impl TableSort {
    pub fn new(
        rows: &[TableRow],
        column: &TableColumnSchema,
        options: &[TableOption],
        language: Language,
        ascending: bool,
    ) -> Self {
        let labels: HashMap<_, _> = options
            .iter()
            .map(|option| (option.value.as_str(), option.label.as_str()))
            .collect();
        let mut keys: Vec<_> = rows
            .iter()
            .map(|row| {
                let raw = row.cells.get(column.name).map_or("", String::as_str);
                let label = labels
                    .get(raw)
                    .copied()
                    .unwrap_or_else(|| column.fallback_label(raw, language));
                let text = label.trim().to_lowercase();
                let number = (column.column_type == TableColumnType::Number)
                    .then(|| text.replace(',', ".").parse::<f64>().ok())
                    .flatten()
                    .filter(|number| number.is_finite());
                (row.id, text, number)
            })
            .collect();
        // ISO dates sort chronologically as text. Empty cells stay last in either direction.
        keys.sort_by(|(_, left, left_number), (_, right, right_number)| {
            let direction = |order: std::cmp::Ordering| {
                if ascending {
                    order
                } else {
                    order.reverse()
                }
            };
            left.is_empty()
                .cmp(&right.is_empty())
                .then_with(|| match (left_number, right_number) {
                    (Some(left), Some(right)) => direction(left.total_cmp(right)),
                    (None, None) => direction(left.cmp(right)),
                    _ => left_number.is_none().cmp(&right_number.is_none()),
                })
        });
        Self {
            column: column.name,
            ascending,
            positions: keys
                .into_iter()
                .enumerate()
                .map(|(position, (id, _, _))| (id, position))
                .collect(),
        }
    }

    pub fn position(&self, id: RecordId) -> usize {
        self.positions.get(&id).copied().unwrap_or(usize::MAX)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub id: RecordId,
    pub local_path: PathBuf,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RecordId(u128);

impl RecordId {
    pub fn new() -> std::io::Result<Self> {
        Ok(Self(crate::storage::random_id()?))
    }

    pub fn reference(self) -> String {
        format!("id:{}", String::from(self))
    }
}

impl From<RecordId> for String {
    fn from(id: RecordId) -> Self {
        format!("{:032x}", id.0)
    }
}

impl TryFrom<String> for RecordId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() != 32 {
            return Err("invalid record ID");
        }
        u128::from_str_radix(&value, 16)
            .map(Self)
            .map_err(|_| "invalid record ID")
    }
}

fn read_attachments<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Attachment>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StoredAttachment {
        Current(Attachment),
        Legacy(PathBuf),
    }
    Ok(Vec::<StoredAttachment>::deserialize(deserializer)?
        .into_iter()
        .map(|attachment| match attachment {
            StoredAttachment::Current(attachment) => attachment,
            StoredAttachment::Legacy(local_path) => Attachment {
                id: RecordId::default(),
                local_path,
            },
        })
        .collect())
}

fn migrate_ids(tables: &mut TableRows) -> std::io::Result<bool> {
    let mut changed = false;
    for row in tables.values_mut().flatten() {
        for id in std::iter::once(&mut row.id).chain(row.files.iter_mut().map(|file| &mut file.id))
        {
            if *id == RecordId::default() {
                *id = RecordId::new()?;
                changed = true;
            }
        }
    }
    Ok(changed)
}

pub fn decode_tables(raw: &str) -> anyhow::Result<(TableRows, bool)> {
    let mut tables: TableRows = serde_json::from_str(raw)?;
    let changed = migrate_ids(&mut tables)?;
    if changed {
        let mut references = HashMap::new();
        for (&table, rows) in &tables {
            let mut result = HashMap::new();
            for (index, row) in rows.iter().enumerate() {
                let label = reference_label(table, row, index, Language::Russian);
                result
                    .entry(label)
                    .and_modify(|id| *id = None)
                    .or_insert(Some(row.id));
            }
            references.insert(table, result);
        }
        for (&table, rows) in &mut tables {
            for column in table_schema(table).columns {
                let Some(aliases) = column.reference.and_then(|table| references.get(&table))
                else {
                    continue;
                };
                for value in rows
                    .iter_mut()
                    .filter_map(|row| row.cells.get_mut(column.name))
                {
                    if let Some(Some(id)) = aliases.get(value) {
                        *value = id.reference();
                    }
                }
            }
        }
    }
    Ok((tables, changed))
}

pub fn reference_options(
    tables: &TableRows,
    table: TableId,
    language: Language,
) -> Vec<TableOption> {
    tables
        .get(&table)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, row)| TableOption {
            value: row.id.reference(),
            label: reference_label(table, row, index, language),
        })
        .collect()
}

fn reference_label(table: TableId, row: &TableRow, index: usize, language: Language) -> String {
    let fallback = |english, russian| format!("{} {}", language.text(english, russian), index + 1);
    let cell = |name| {
        row.cells
            .get(name)
            .filter(|value| !value.trim().is_empty())
            .map(String::as_str)
    };
    match table {
        TableId::Missions => cell("missionObjective")
            .map(str::to_owned)
            .unwrap_or_else(|| fallback("Mission", "Миссия")),
        TableId::Drones => match (
            cell("factoryNumber").map(str::trim),
            cell("alternativeNumber").map(str::trim),
        ) {
            (Some(factory), Some(alternative)) => format!("{factory} ({alternative})"),
            (Some(number), None) | (None, Some(number)) => number.to_owned(),
            (None, None) => fallback("Aircraft", "Борт"),
        },
        TableId::Flights => cell("mission")
            .filter(|value| !value.starts_with("id:"))
            .map(str::to_owned)
            .unwrap_or_else(|| fallback("Flight", "Полет")),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TableFileManagerTarget {
    pub table: TableId,
    pub row_id: RecordId,
}

const STATE_OPTIONS: &[&str] = &["Готов к вылету", "Уничтожен"];

#[derive(Clone, PartialEq, Eq)]
pub struct TableOption {
    pub value: String,
    pub label: String,
}

impl TableOption {
    pub fn aircraft_status(value: &str, language: Language) -> Self {
        let label = match value {
            "Готов к вылету" => language.text("Ready to fly", "Готов к вылету"),
            "Уничтожен" => language.text("Destroyed", "Уничтожен"),
            _ => value,
        };
        Self {
            value: value.to_owned(),
            label: label.to_owned(),
        }
    }
}

impl fmt::Display for TableOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

const FLIGHTS_COLUMNS: &[TableColumnSchema] = &[
    TableColumnSchema {
        name: "mission",
        display_name: "Миссия",
        english_name: "Mission",
        column_type: TableColumnType::Select,
        required: true,
        reference: Some(TableId::Missions),
        options: &[],
    },
    TableColumnSchema {
        name: "drone",
        display_name: "Борт",
        english_name: "Aircraft",
        column_type: TableColumnType::Select,
        required: true,
        reference: Some(TableId::Drones),
        options: &[],
    },
    TableColumnSchema {
        name: "state",
        display_name: "Состояние",
        english_name: "Status",
        column_type: TableColumnType::Select,
        required: false,
        reference: None,
        options: STATE_OPTIONS,
    },
    TableColumnSchema {
        name: "catapultNumber",
        display_name: "Номер катапульты",
        english_name: "Catapult number",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "dateShipment",
        display_name: "Дата отгрузки",
        english_name: "Shipment date",
        column_type: TableColumnType::Date,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "whoAccepted",
        display_name: "Кто принял",
        english_name: "Received by",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "testDate",
        display_name: "Дата испытаний",
        english_name: "Test date",
        column_type: TableColumnType::Date,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "bvsLayout",
        display_name: "Компоновка БВС",
        english_name: "UAV configuration",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "curbWeight",
        display_name: "Снаряженная масса (кг)",
        english_name: "Operating weight (kg)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "testTeam",
        display_name: "Группа испытателей",
        english_name: "Test crew",
        column_type: TableColumnType::Textarea,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "polygon",
        display_name: "Полигон",
        english_name: "Test site",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "versionSVP",
        display_name: "Версия СВП",
        english_name: "SVP version",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "versionFPO",
        display_name: "Версия ФПО",
        english_name: "FPO version",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "petrol",
        display_name: "Бензин АИ-92 (л)",
        english_name: "AI-92 gasoline (L)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "oil",
        display_name: "Масло 2Т (л)",
        english_name: "Two-stroke oil (L)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "result",
        display_name: "Результат полета",
        english_name: "Flight outcome",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "flightTime",
        display_name: "Время полета (мин)",
        english_name: "Flight time (min)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "takeoffSpeed",
        display_name: "Обороты на взлетном",
        english_name: "Takeoff RPM",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "windTemperature",
        display_name: "Температура ветра (°C)",
        english_name: "Wind temperature (°C)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "humidity",
        display_name: "Влажность (%)",
        english_name: "Humidity (%)",
        column_type: TableColumnType::Number,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "precipitation",
        display_name: "Осадки",
        english_name: "Precipitation",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "availabilityReport",
        display_name: "Наличие отчета",
        english_name: "Report available",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "transferCertificate",
        display_name: "Акт передачи",
        english_name: "Handover document",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "comments",
        display_name: "Комментарии",
        english_name: "Comments",
        column_type: TableColumnType::Textarea,
        required: false,
        reference: None,
        options: &[],
    },
];

const MISSIONS_COLUMNS: &[TableColumnSchema] = &[
    TableColumnSchema {
        name: "missionObjective",
        display_name: "Цель миссии",
        english_name: "Mission objective",
        column_type: TableColumnType::Textarea,
        required: true,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "drone",
        display_name: "Борт",
        english_name: "Aircraft",
        column_type: TableColumnType::Select,
        required: true,
        reference: Some(TableId::Drones),
        options: &[],
    },
];

const DRONES_COLUMNS: &[TableColumnSchema] = &[
    TableColumnSchema {
        name: "factoryNumber",
        display_name: "Заводской номер",
        english_name: "Serial number",
        column_type: TableColumnType::Text,
        required: true,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "alternativeNumber",
        display_name: "Альтернативный номер",
        english_name: "Alternate number",
        column_type: TableColumnType::Text,
        required: false,
        reference: None,
        options: &[],
    },
    TableColumnSchema {
        name: "state",
        display_name: "Состояние",
        english_name: "Status",
        column_type: TableColumnType::Select,
        required: false,
        reference: None,
        options: STATE_OPTIONS,
    },
];

const FLIGHTS_SCHEMA: TableSchema = TableSchema {
    id: TableId::Flights,
    display_name: "Полеты",
    english_name: "Flights",
    columns: FLIGHTS_COLUMNS,
};

const MISSIONS_SCHEMA: TableSchema = TableSchema {
    id: TableId::Missions,
    display_name: "Миссии",
    english_name: "Missions",
    columns: MISSIONS_COLUMNS,
};

const DRONES_SCHEMA: TableSchema = TableSchema {
    id: TableId::Drones,
    display_name: "Борты",
    english_name: "Aircraft",
    columns: DRONES_COLUMNS,
};

pub fn table_schema(table: TableId) -> &'static TableSchema {
    match table {
        TableId::Flights => &FLIGHTS_SCHEMA,
        TableId::Missions => &MISSIONS_SCHEMA,
        TableId::Drones => &DRONES_SCHEMA,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_filter_validates_calendar_dates_and_accepts_open_bounds() {
        let mut filters = TableFilters {
            date_from: "2025-02-29".into(),
            ..TableFilters::default()
        };
        assert_eq!(filters.date_range(), Err(DateRangeError::InvalidDate));
        filters.date_from = "2024-02-29".into();
        assert_eq!(
            filters.date_range(),
            Ok((NaiveDate::from_ymd_opt(2024, 2, 29), None))
        );
        filters.date_to = "2024-02-28".into();
        assert_eq!(filters.date_range(), Err(DateRangeError::Reversed));
    }

    #[test]
    fn sorting_uses_numeric_values_and_leaves_blanks_last() {
        let column = FLIGHTS_COLUMNS
            .iter()
            .find(|column| column.name == "curbWeight")
            .unwrap();
        let rows: Vec<_> = ["12", "2,5", "", "-1", "unknown"]
            .into_iter()
            .enumerate()
            .map(|(index, value)| TableRow {
                id: RecordId(index as u128 + 1),
                cells: [(column.name.to_owned(), value.to_owned())].into(),
                files: Vec::new(),
            })
            .collect();
        for (ascending, expected) in [
            (true, [2, 1, 4, 0, 3]),
            (false, [0, 1, 4, 2, 3]),
        ] {
            let sort = TableSort::new(&rows, column, &[], Language::English, ascending);
            let positions: Vec<_> = rows.iter().map(|row| sort.position(row.id)).collect();
            assert_eq!(positions, expected);
        }
    }

    #[test]
    fn legacy_rows_and_paths_survive_migration_with_stable_ids() {
        let legacy = r#"{
            "Flights":[{"cells":{"mission":"Inspection","drone":"Duplicate"},"files":["test.ulg"]}],
            "Missions":[{"cells":{"missionObjective":"Inspection"},"files":[]}],
            "Drones":[{"cells":{"factoryNumber":"Duplicate"}},{"cells":{"factoryNumber":"Duplicate"}}]
        }"#;
        let (tables, migrated) = decode_tables(legacy).unwrap();
        assert!(migrated);
        let flight = &tables[&TableId::Flights][0];
        let mission_id = tables[&TableId::Missions][0].id;
        assert_eq!(flight.cells["mission"], mission_id.reference());
        assert_eq!(flight.cells["drone"], "Duplicate");
        assert_eq!(flight.files[0].local_path, PathBuf::from("test.ulg"));

        let (reopened, migrated) = decode_tables(&serde_json::to_string(&tables).unwrap()).unwrap();
        assert!(!migrated);
        assert_eq!(reopened[&TableId::Flights][0].id, flight.id);
        assert_eq!(
            reopened[&TableId::Flights][0].files[0].id,
            flight.files[0].id
        );
        let mut renamed = reopened;
        renamed.get_mut(&TableId::Missions).unwrap()[0]
            .cells
            .insert("missionObjective".into(), "Renamed".into());
        let options = reference_options(&renamed, TableId::Missions, Language::English);
        assert_eq!(options[0].value, flight.cells["mission"]);
        assert_eq!(options[0].label, "Renamed");
    }

    #[test]
    fn every_table_has_non_empty_schema() {
        for table in [TableId::Flights, TableId::Missions, TableId::Drones] {
            let schema = table_schema(table);
            assert_eq!(schema.id, table);
            assert!(!schema.display_name.trim().is_empty());
            assert!(!schema.columns.is_empty());
        }
    }

    #[test]
    fn flight_schema_contains_required_links() {
        let schema = table_schema(TableId::Flights);
        let mission = schema.columns.iter().find(|c| c.name == "mission");
        let drone = schema.columns.iter().find(|c| c.name == "drone");

        assert!(mission.is_some());
        assert!(drone.is_some());
        assert_eq!(mission.unwrap().reference, Some(TableId::Missions));
        assert_eq!(drone.unwrap().reference, Some(TableId::Drones));
    }

    #[test]
    fn drones_state_column_uses_select_options() {
        let schema = table_schema(TableId::Drones);
        let state = schema
            .columns
            .iter()
            .find(|c| c.name == "state")
            .expect("state column");

        assert_eq!(state.column_type, TableColumnType::Select);
        assert!(state.options.contains(&"Готов к вылету"));
        assert!(state.options.contains(&"Уничтожен"));
    }

    #[test]
    fn aircraft_status_translation_preserves_the_stored_value() {
        let value = STATE_OPTIONS[0];
        let english = TableOption::aircraft_status(value, Language::English);
        let russian = TableOption::aircraft_status(value, Language::Russian);

        assert_eq!(english.to_string(), "Ready to fly");
        assert_eq!(russian.to_string(), "Готов к вылету");
        assert_eq!(english.value, value);
        assert_eq!(russian.value, value);
    }
}

impl TableColumnSchema {
    pub fn label(&self, language: Language) -> &'static str {
        language.text(self.english_name, self.display_name)
    }

    pub fn choices(&self, tables: &TableRows, language: Language) -> Vec<TableOption> {
        if let Some(table) = self.reference {
            reference_options(tables, table, language)
        } else {
            self.options
                .iter()
                .map(|value| TableOption::aircraft_status(value, language))
                .collect()
        }
    }

    pub fn fallback_label<'a>(&self, value: &'a str, language: Language) -> &'a str {
        if self.reference.is_some() && value.starts_with("id:") {
            language.text("Missing record", "Запись отсутствует")
        } else {
            value
        }
    }
}

impl TableSchema {
    pub fn label(&self, language: Language) -> &'static str {
        language.text(self.english_name, self.display_name)
    }
}
