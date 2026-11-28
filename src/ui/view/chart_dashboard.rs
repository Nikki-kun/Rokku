use iced::{
    mouse,
    widget::{
        button, column, mouse_area, responsive, row, text, tooltip, Column, Container, Space,
    },
    Alignment, Element, Length,
};
use iced_fonts::{nerd::Nerd, NERD_FONT};
use plotters_iced::ChartWidget;

use crate::app::{App, ChartQuery, Message};
use crate::chart::{plot_insets, LogChart};
use crate::chart_layout::{ChartLayout, CHART_CARD_PADDING, CHART_SPACING};
use crate::ui::{
    chart_card_container, chart_remove_button, themed_container, themed_text, ACCENT_COLOR,
    TEXT_ERROR, TEXT_INFO, TEXT_MUTED, TEXT_PRIMARY,
};

const PLOT_HEIGHT: f32 = 300.0;

pub(super) fn dashboard(app: &App) -> Element<'_, Message> {
    let cursor = app.cursor_time.unwrap_or(0.0);
    let values: Vec<_> = app
        .active_charts
        .iter()
        .map(|field| (field.as_str(), app.chart_sample(field, cursor)))
        .collect();
    Column::with_children(
        app.chart_layout
            .iter()
            .map(|node| layout_node(app, node, &values)),
    )
    .spacing(CHART_SPACING)
    .width(Length::Fill)
    .into()
}

fn layout_node<'a>(
    app: &'a App,
    node: &'a ChartLayout,
    values: &[(&'a str, Option<f64>)],
) -> Element<'a, Message> {
    match node {
        ChartLayout::Chart(field) => chart_card(app, field, values),
        ChartLayout::Split(left, right) => row![
            layout_node(app, left, values),
            layout_node(app, right, values)
        ]
        .spacing(CHART_SPACING)
        .width(Length::Fill)
        .into(),
    }
}

fn chart_card<'a>(
    app: &'a App,
    field: &'a str,
    values: &[(&'a str, Option<f64>)],
) -> Element<'a, Message> {
    let dragging = app.chart_drag.is_some();
    let is_source = app.chart_drag.as_deref() == Some(field);
    let is_target = app.chart_drop_target.as_deref() == Some(field);
    let index = app.active_charts.iter().position(|param| param == field);

    let handle = mouse_area(
        Container::new(
            text(iced_fonts::nerd::icon_to_string(Nerd::Drag))
                .font(NERD_FONT)
                .size(16)
                .style(move |theme| {
                    themed_text(theme, if is_source { ACCENT_COLOR } else { TEXT_MUTED })
                }),
        )
        .padding([6, 4]),
    );
    let handle: Element<'_, Message> = if dragging {
        handle.interaction(mouse::Interaction::Grabbing).into()
    } else {
        tooltip(
            handle
                .interaction(mouse::Interaction::Grab)
                .on_press(Message::ChartDragStart(field.to_owned())),
            Container::new(
                text(app.settings.language.text(
                    "Drag onto another chart to place them side by side",
                    "Перетащите на другой график, чтобы поставить их рядом",
                ))
                .size(12),
            )
            .padding(6)
            .style(themed_container),
            tooltip::Position::Top,
        )
        .into()
    };
    let title = row![
        handle,
        text(field)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::None)
            .size(14)
            .style(|theme| themed_text(theme, TEXT_PRIMARY)),
        button(
            text(iced_fonts::nerd::icon_to_string(Nerd::TrashCan))
                .font(NERD_FONT)
                .size(14)
        )
        .on_press_maybe(index.filter(|_| !dragging).map(Message::RemoveChart))
        .style(chart_remove_button)
        .padding([6, 8]),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut content = column![title].spacing(12);
    if let Some(query) = app.chart_query(field) {
        let (points, error) = app.chart_display(field, query);
        if let Some(error) = error {
            content = content.push(
                text(error)
                    .size(12)
                    .style(|theme| themed_text(theme, TEXT_ERROR)),
            );
        } else if points.is_none() {
            content = content.push(
                text(
                    app.settings
                        .language
                        .text("Loading chart data…", "Загрузка данных графика…"),
                )
                .size(12)
                .style(|theme| themed_text(theme, TEXT_MUTED)),
            );
        }
        let cursor = app.cursor_time.unwrap_or(0.0);
        let values = values.to_vec();
        let plot = responsive(move |size| {
            if size.width < 2.0 {
                return Space::new(Length::Fill, PLOT_HEIGHT).into();
            }
            let chart = ChartWidget::new(LogChart::new(
                points.cloned().unwrap_or_default(),
                index.unwrap_or_default(),
                app.cursor_time,
                query.range,
                size.width,
            ))
            .height(Length::Fixed(PLOT_HEIGHT));
            if dragging {
                return chart.into();
            }
            tooltip(
                mouse_area(chart)
                    .on_press(Message::ChartPanStart(field.to_owned()))
                    .on_release(Message::ChartPanEnd)
                    .on_move(move |position| {
                        chart_pointer_moved(app, field, query, size.width, position.x)
                    })
                    .on_scroll(move |delta| Message::ChartZoom(field.to_owned(), delta)),
                cursor_tooltip_content(cursor, &values),
                tooltip::Position::FollowCursor,
            )
            .gap(8)
            .padding(6)
            .snap_within_viewport(true)
            .into()
        });
        content = content.push(Container::new(plot).height(PLOT_HEIGHT));
    }

    let card = Container::new(content.padding(CHART_CARD_PADDING))
        .clip(true)
        .width(Length::Fill)
        .style(move |theme| {
            let mut style = chart_card_container(theme);
            if is_target || is_source {
                let accent = theme.extended_palette().primary.strong.color;
                style.border.color = accent.scale_alpha(if is_target { 1.0 } else { 0.5 });
            }
            style
        });
    if dragging {
        mouse_area(card)
            .interaction(mouse::Interaction::Grabbing)
            .on_enter(Message::ChartDragEntered(field.to_owned()))
            .on_exit(Message::ChartDragLeft(field.to_owned()))
            .on_release(Message::ChartDroppedOn(field.to_owned()))
            .into()
    } else {
        card.into()
    }
}

fn chart_pointer_moved(app: &App, field: &str, query: ChartQuery, width: f32, x: f32) -> Message {
    let (start, end) = query.range;
    let (left, right) = plot_insets(width);
    let plot_width = f64::from((width - (left + right) as f32).max(1.0));
    let duration = end - start;
    if let Some((pan_field, last_x)) = &app.chart_pan_state {
        if pan_field == field {
            let delta = last_x.map_or(0.0, |last_x| f64::from(x - last_x) / plot_width * duration);
            return Message::ChartPanMove(field.to_owned(), delta, x);
        }
    }
    let fraction = (f64::from(x - left as f32) / plot_width).clamp(0.0, 1.0);
    Message::SetCursorTime(start + fraction * duration)
}

fn cursor_tooltip_content<'a>(
    cursor: f64,
    values: &[(&'a str, Option<f64>)],
) -> Element<'a, Message> {
    let mut rows = Column::new().spacing(3);
    for &(param, value) in values {
        let val_str = value
            .map(|v| format!("{:.4}", v))
            .unwrap_or_else(|| "—".to_string());
        rows = rows.push(
            row![
                text(param)
                    .size(11)
                    .style(|theme| themed_text(theme, TEXT_PRIMARY)),
                Space::with_width(12),
                text(val_str)
                    .size(11)
                    .style(|theme| themed_text(theme, TEXT_INFO)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }

    Container::new(
        column![
            text(format!("{:.2}s", cursor / 1000.0))
                .size(11)
                .style(|theme| themed_text(theme, ACCENT_COLOR)),
            Space::with_height(4),
            rows,
        ]
        .spacing(2)
        .padding(10),
    )
    .style(themed_container)
    .into()
}
