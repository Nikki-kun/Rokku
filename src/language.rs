use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Russian];

    pub fn text(self, english: &'static str, russian: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Russian => russian,
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text("English", "Русский"))
    }
}

macro_rules! localized_format {
    ($language:expr, $english:literal, $russian:literal $(, $value:expr)* $(,)?) => {
        match $language {
            $crate::language::Language::English => format!($english $(, $value)*),
            $crate::language::Language::Russian => format!($russian $(, $value)*),
        }
    };
}

pub(crate) use localized_format;
