use crate::language::Language;
use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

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
    pub cells: HashMap<String, String>,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct TableFileManagerTarget {
    pub table: TableId,
    pub row_index: usize,
}

const STATE_OPTIONS: &[&str] = &["Готов к вылету", "Уничтожен"];

#[derive(Clone, PartialEq, Eq)]
pub struct TableOption {
    pub value: String,
    pub label: String,
}

impl TableOption {
    pub fn plain(value: String) -> Self {
        Self {
            label: value.clone(),
            value,
        }
    }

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
}

impl TableSchema {
    pub fn label(&self, language: Language) -> &'static str {
        language.text(self.english_name, self.display_name)
    }
}
