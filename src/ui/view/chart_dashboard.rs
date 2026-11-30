use iced::{
    mouse, touch,
    widget::{
        button, canvas, column, mouse_area, responsive, row, scrollable, stack, text, tooltip,
        Column, Container, Scrollable, Space,
    },
    Alignment, Element, Length, Point, Rectangle, Renderer, Size, Theme,
};
use iced_fonts::{nerd::Nerd, NERD_FONT};

use super::image_panel;
use plotters_iced::ChartWidget;

use crate::app::{App, ChartQuery, Message, CHARTS_SCROLL_RIGHT_PADDING};
use crate::chart::{plot_insets, LogChart};
use crate::chart_layout::{
    ChartLayout, SplitBounds, SplitPath, SplitSide, CHART_CARD_PADDING, CHART_SPACING,
};
use crate::ui::{
    chart_card_container, chart_remove_button, themed_container, themed_text, ACCENT_COLOR,
    TEXT_ERROR, TEXT_INFO, TEXT_MUTED, TEXT_PRIMARY,
};

const PLOT_HEIGHT: f32 = 300.0;
const LABEL_HEIGHT: f32 = 18.0;

pub(super) fn dashboard(app: &App) -> Element<'_, Message> {
    let cursor = app.cursor_time.unwrap_or(0.0);
    let values: Vec<_> = app
        .active_charts
        .iter()
        .map(|field| (field.as_str(), app.chart_sample(field, cursor)))
        .collect();
    responsive(move |size| {
        let viewport_width = (size.width - CHARTS_SCROLL_RIGHT_PADDING).max(0.0);
        let width = ChartLayout::dashboard_width(&app.chart_layout, viewport_width);
        let detach_row = app
            .chart_drag
            .as_deref()
            .and_then(|field| ChartLayout::group_row(&app.chart_layout, field));
        let mut charts = Column::new().spacing(CHART_SPACING).width(width);
        for (row, node) in app.chart_layout.iter().enumerate() {
            let path = SplitPath {
                row,
                sides: Vec::new(),
            };
            charts = charts.push(layout_node(app, node, &values, width, &path));
            if detach_row == Some(row) {
                charts = charts.push(detach_drop_zone(app));
            }
        }
        Scrollable::new(Container::new(charts).padding(iced::Padding {
            right: CHARTS_SCROLL_RIGHT_PADDING,
            bottom: if width > viewport_width {
                CHARTS_SCROLL_RIGHT_PADDING
            } else {
                0.0
            },
            ..iced::Padding::ZERO
        }))
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    })
    .into()
}

fn detach_drop_zone(app: &App) -> Element<'_, Message> {
    let label = app.settings.language.text(
        "Drop here to move to a separate row",
        "Отпустите здесь, чтобы вынести в отдельную строку",
    );
    mouse_area(
        Container::new(text(label).size(13))
            .center_x(Length::Fill)
            .padding([12, 8])
            .style(|theme: &Theme| {
                let mut style = chart_card_container(theme);
                style.border.color = theme.extended_palette().primary.strong.color;
                style
            }),
    )
    .interaction(mouse::Interaction::Grabbing)
    .on_release(Message::ChartDroppedIntoOwnRow)
    .into()
}

fn layout_node<'a>(
    app: &'a App,
    node: &'a ChartLayout,
    values: &[(&'a str, Option<f64>)],
    width: f32,
    path: &SplitPath,
) -> Element<'a, Message> {
    match node {
        ChartLayout::Chart(field) => dashboard_card(app, field, values, !path.sides.is_empty()),
        ChartLayout::Split { left, right, ratio } => {
            let bounds = SplitBounds::new(width, left, right);
            let resize = app
                .chart_resize
                .as_ref()
                .filter(|resize| &resize.path == path);
            let (left_width, right_width) =
                bounds.widths(resize.map_or(*ratio, |resize| resize.ratio));
            let left = layout_node(app, left, values, left_width, &path.child(SplitSide::Left));
            let right = layout_node(
                app,
                right,
                values,
                right_width,
                &path.child(SplitSide::Right),
            );
            let divider = canvas(Divider {
                path: path.clone(),
                bounds,
                ratio: *ratio,
                active: resize.is_some(),
                enabled: bounds.can_resize()
                    && app.chart_resize.is_none()
                    && app.chart_drag.is_none(),
            })
            .width(CHART_SPACING)
            .height(PLOT_HEIGHT + CHART_CARD_PADDING * 2.0 + 32.0);
            row![
                Container::new(left).width(left_width),
                divider,
                Container::new(right).width(right_width),
            ]
            .width(Length::Fill)
            .into()
        }
    }
}

struct Divider {
    path: SplitPath,
    bounds: SplitBounds,
    ratio: f32,
    active: bool,
    enabled: bool,
}

impl canvas::Program<Message> for Divider {
    type State = ();

    fn update(
        &self,
        _state: &mut (),
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        use canvas::{event::Status, Event};
        let message = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if self.enabled =>
            {
                cursor
                    .position_over(bounds)
                    .map(|point| Message::ChartResizeStarted {
                        path: self.path.clone(),
                        bounds: self.bounds,
                        pointer_x: point.x,
                        ratio: self.ratio,
                    })
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. })
                if self.active =>
            {
                // The scrollable translates the cursor into content coordinates.
                cursor
                    .position()
                    .map(|point| Message::ChartResizeMoved(point.x))
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if self.active => {
                return (Status::Captured, None);
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if self.active =>
            {
                Some(Message::ChartPointerReleased)
            }
            _ => None,
        };
        let status = if message.is_some() {
            Status::Captured
        } else {
            Status::Ignored
        };
        (status, message)
    }

    fn mouse_interaction(
        &self,
        _state: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.active || (self.enabled && cursor.is_over(bounds)) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let palette = theme.extended_palette();
        let (width, color) = if self.active || (self.enabled && cursor.is_over(bounds)) {
            (2.0, palette.primary.strong.color)
        } else {
            (1.0, palette.background.strong.color)
        };
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(
            Point::new((bounds.width - width) * 0.5, 8.0),
            Size::new(width, bounds.height - 16.0),
            color,
        );
        vec![frame.into_geometry()]
    }
}

fn dashboard_card<'a>(
    app: &'a App,
    field: &'a str,
    values: &[(&'a str, Option<f64>)],
    grouped: bool,
) -> Element<'a, Message> {
    let dragging = app.chart_drag.is_some();
    let chart_interaction_locked = dragging || app.chart_resize.is_some();
    let is_source = app.chart_drag.as_deref() == Some(field);
    let is_target = app.chart_drop_target.as_deref() == Some(field);
    let index = app.active_charts.iter().position(|param| param == field);
    let track = app.image_player.track_index(field);
    let remove = track
        .map(Message::RemoveVideoCard)
        .or_else(|| index.map(Message::RemoveChart));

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
    let handle: Element<'_, Message> = if chart_interaction_locked {
        handle.into()
    } else {
        tooltip(
            handle
                .interaction(mouse::Interaction::Grab)
                .on_press(Message::ChartDragStart(field.to_owned())),
            Container::new(
                text(if grouped {
                    app.settings.language.text(
                        "Drag onto another card or to the area below the group",
                        "Перетащите на другую карточку или в область под группой",
                    )
                } else {
                    app.settings.language.text(
                        "Drag onto another card to place them side by side",
                        "Перетащите на другую карточку, чтобы поставить их рядом",
                    )
                })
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
        single_line_label(field, 14, TEXT_PRIMARY),
        button(
            text(iced_fonts::nerd::icon_to_string(Nerd::TrashCan))
                .font(NERD_FONT)
                .size(14)
        )
        .on_press_maybe(remove.filter(|_| !chart_interaction_locked))
        .style(chart_remove_button)
        .padding([6, 8]),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut content = column![title].spacing(12);
    if let Some(track) = track {
        content = content.push(image_panel::frame(app, track, PLOT_HEIGHT));
    } else if let Some(query) = app.chart_query(field) {
        let (points, error) = app.chart_display(field, query);
        let flight_modes = app
            .records
            .as_deref()
            .filter(|_| app.settings.show_flight_mode_markers)
            .map_or(&[][..], |source| source.flight_mode_changes());
        let cursor = app.cursor_time.unwrap_or(0.0);
        let values = values.to_vec();
        let plot = responsive(move |size| {
            let chart = ChartWidget::new(LogChart::new(
                points.cloned().unwrap_or_default(),
                flight_modes,
                index.unwrap_or_default(),
                app.cursor_time,
                query.range,
                size.width,
            ))
            .height(Length::Fixed(PLOT_HEIGHT));
            if chart_interaction_locked {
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
        let mut plot_with_status = stack![Container::new(plot).height(PLOT_HEIGHT)];
        if let Some(error) = error {
            plot_with_status = plot_with_status.push(single_line_label(error, 12, TEXT_ERROR));
        } else if points.is_none() {
            let loading = app
                .settings
                .language
                .text("Loading chart data…", "Загрузка данных графика…");
            plot_with_status = plot_with_status.push(single_line_label(loading, 12, TEXT_MUTED));
        }
        content = content.push(plot_with_status);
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

fn single_line_label<'a>(label: &'a str, size: u16, color: (u8, u8, u8)) -> Container<'a, Message> {
    Container::new(
        text(label)
            .width(Length::Fill)
            .height(LABEL_HEIGHT)
            .size(size)
            .style(move |theme| themed_text(theme, color)),
    )
    .width(Length::Fill)
    .height(LABEL_HEIGHT)
    .clip(true)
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
