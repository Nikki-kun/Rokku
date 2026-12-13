use iced::{
    widget::{button, column, pick_list, row, text, text_input, Column, Container},
    Alignment, Element, Length,
};

use crate::app::{table_schema, App, Message, TableColumnType, TableFilterChange};
use crate::table::{TableFilters, TableOption};
use crate::ui::{chart_card_container, themed_text, TEXT_ERROR, TEXT_MUTED};

pub(super) fn panel<'a>(app: &'a App, filters: &'a TableFilters) -> Element<'a, Message> {
    let language = app.settings.language;
    let columns = table_schema(app.active_table).columns;
    let field = |label: &str, input: Element<'a, Message>| {
        column![
            text(label.to_owned())
                .size(12)
                .style(|theme| themed_text(theme, TEXT_MUTED)),
            input,
        ]
        .spacing(4)
        .width(Length::Fill)
    };
    let mut selectors = row![].spacing(10);
    for column in columns
        .iter()
        .filter(|column| column.column_type == TableColumnType::Select)
    {
        let all = TableOption {
            label: language.text("Any", "Любое значение").into(),
            value: String::new(),
        };
        let mut choices = vec![all.clone()];
        choices.extend(column.choices(&app.table_rows, language));
        let selected = match filters.selections.get(column.name) {
            None => all,
            Some(value) => choices
                .iter()
                .find(|choice| choice.value == *value)
                .cloned()
                .unwrap_or_else(|| TableOption {
                    label: column.fallback_label(value, language).into(),
                    value: value.clone(),
                }),
        };
        selectors = selectors.push(field(
            column.label(language),
            pick_list(choices, Some(selected), move |choice| {
                Message::TableFilterChanged(TableFilterChange::Selection(column.name, choice.value))
            })
            .padding(8)
            .width(Length::Fill)
            .into(),
        ));
    }

    let dates: Vec<_> = columns
        .iter()
        .filter(|column| column.column_type == TableColumnType::Date)
        .map(|column| TableOption {
            label: column.label(language).into(),
            value: column.name.into(),
        })
        .collect();
    let mut content = Column::new().spacing(10).push(selectors);
    if !dates.is_empty() {
        let selected = dates
            .iter()
            .find(|date| date.value == filters.date_column)
            .cloned();
        content = content.push(
            row![
                field(
                    language.text("Date field", "Поле даты"),
                    pick_list(dates, selected, |choice| Message::TableFilterChanged(
                        TableFilterChange::DateColumn(choice.value)
                    ))
                    .padding(8)
                    .width(Length::Fill)
                    .into(),
                ),
                field(
                    language.text("From", "Дата с"),
                    text_input("YYYY-MM-DD", &filters.date_from)
                        .on_input(|value| {
                            Message::TableFilterChanged(TableFilterChange::DateFrom(value))
                        })
                        .padding(8)
                        .into(),
                ),
                field(
                    language.text("To", "Дата по"),
                    text_input("YYYY-MM-DD", &filters.date_to)
                        .on_input(|value| {
                            Message::TableFilterChanged(TableFilterChange::DateTo(value))
                        })
                        .padding(8)
                        .into(),
                ),
            ]
            .spacing(10),
        );
    }

    let error = filters.date_range().err();
    content = content.push(
        row![
            field(
                language.text("Search metadata", "Поиск по метаданным"),
                text_input(
                    language.text("Search table values", "Поиск по значениям таблицы"),
                    &filters.query,
                )
                .on_input(|value| Message::TableFilterChanged(TableFilterChange::Query(value)))
                .on_submit_maybe(error.is_none().then_some(Message::TableFiltersApplied))
                .padding(8)
                .into(),
            ),
            button(language.text("Reset", "Сбросить"))
                .on_press(Message::TableFiltersReset)
                .style(button::secondary)
                .padding([8, 12]),
            button(language.text("Apply", "Применить"))
                .on_press_maybe(error.is_none().then_some(Message::TableFiltersApplied))
                .style(button::primary)
                .padding([8, 12]),
        ]
        .spacing(10)
        .align_y(Alignment::End),
    );
    if let Some(error) = error {
        content = content.push(
            text(error.label(language))
                .size(12)
                .style(|theme| themed_text(theme, TEXT_ERROR)),
        );
    }

    Container::new(content)
        .padding(12)
        .width(Length::Fill)
        .style(chart_card_container)
        .into()
}
