use plotters::coord::types::RangedCoordf64;
use plotters::element::DashedPathElement;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};
use plotters::style::Color;
use plotters_backend::DrawingBackend;
use plotters_iced::Chart;
use rokku::data::{filter_series_to_range, FlightModeChange};

use crate::app::{ChartPoints, Message};

const CHART_MARGIN: u32 = 15;
const CHART_Y_LABEL_WIDTH: u32 = 50;

pub fn plot_insets(width: f32) -> (u32, u32) {
    let margin = if width >= 100.0 { CHART_MARGIN } else { 0 };
    let y_labels = if width >= 140.0 {
        CHART_Y_LABEL_WIDTH
    } else {
        0
    };
    (margin + y_labels, margin)
}

// Gruvbox dark2
const CHART_GRID: RGBColor = RGBColor(0x50, 0x49, 0x45);
// Gruvbox gray_245
const CHART_LABEL: RGBColor = RGBColor(0x92, 0x83, 0x74);
const CHART_COLORS: [RGBColor; 5] = [
    RGBColor(0x83, 0xa5, 0x98), // bright_blue
    RGBColor(0xd3, 0x86, 0x9b), // bright_purple
    RGBColor(0xb8, 0xbb, 0x26), // bright_green
    RGBColor(0xfe, 0x80, 0x19), // bright_orange
    RGBColor(0x8e, 0xc0, 0x7c), // bright_aqua
];

pub fn format_axis_value(v: f64) -> String {
    let s = format!("{:.4}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

// Gruvbox bright_yellow
const CURSOR_LINE_COLOR: RGBColor = RGBColor(0xfa, 0xbd, 0x2f);
const FLIGHT_MODE_COLOR: RGBColor = RGBColor(0x81, 0xd0, 0xd6);
const FLIGHT_MODE_LABEL_ROWS: usize = 5;

pub struct LogChart<'a> {
    data: ChartPoints,
    flight_modes: &'a [FlightModeChange],
    color_idx: usize,
    cursor_time: Option<f64>,
    x_range: (f64, f64),
    width: f32,
}

impl<'a> LogChart<'a> {
    pub fn new(
        data: ChartPoints,
        flight_modes: &'a [FlightModeChange],
        color_idx: usize,
        cursor_time: Option<f64>,
        x_range: (f64, f64),
        width: f32,
    ) -> Self {
        Self {
            data,
            flight_modes,
            color_idx: color_idx % CHART_COLORS.len(),
            cursor_time,
            x_range,
            width,
        }
    }

    fn draw_flight_mode_markers<DB: DrawingBackend>(
        &self,
        area: &DrawingArea<DB, Cartesian2d<RangedCoordf64, RangedCoordf64>>,
        y: f64,
    ) {
        let (min_ts, max_ts) = self.x_range;
        let time_ms = |change: &FlightModeChange| change.time_ns as f64 / 1_000_000.0;
        let first = self
            .flight_modes
            .partition_point(|change| time_ms(change) < min_ts);
        let end = self
            .flight_modes
            .partition_point(|change| time_ms(change) <= max_ts);
        let flight_modes = &self.flight_modes[first..end];
        if flight_modes.is_empty() {
            return;
        }

        let plot = area.strip_coord_spec();
        let (width, height) = plot.dim_in_pixel();
        let (width, height) = (width as i32, height as i32);
        if width <= 0 || height <= 0 {
            return;
        }

        let left = area.get_base_pixel().0;
        let mode_positions: Vec<_> = flight_modes
            .iter()
            .map(|change| {
                let (x, _) = area.map_coordinate(&(time_ms(change), y));
                ((x - left).clamp(0, width - 1), change.label.as_str())
            })
            .collect();

        for &(x, _) in &mode_positions {
            plot.draw(&DashedPathElement::new(
                [(x, 0), (x, height - 1)],
                5,
                3,
                FLIGHT_MODE_COLOR.mix(0.65).stroke_width(1),
            ))
            .expect("draw flight mode marker");
        }

        let label_style = ("sans-serif", 12)
            .into_font()
            .color(&FLIGHT_MODE_COLOR)
            .pos(Pos::new(HPos::Left, VPos::Top));
        let mut row_ends = [0; FLIGHT_MODE_LABEL_ROWS];
        for &(x, label) in &mode_positions {
            let (label_width, _) = plot
                .estimate_text_size(label, &label_style)
                .expect("measure flight mode label");
            let label_width = label_width as i32;
            if label_width + 6 > width {
                continue;
            }
            let label_x = (x + 4).clamp(3, width - label_width - 3);
            if let Some((row, end)) = row_ends
                .iter_mut()
                .enumerate()
                .find(|(_, end)| **end <= label_x)
            {
                *end = label_x + label_width + 6;
                plot.draw(&Text::new(
                    label,
                    (label_x, 3 + 15 * row as i32),
                    &label_style,
                ))
                .expect("draw flight mode label");
            }
        }
    }
}

impl Chart<Message> for LogChart<'_> {
    type State = ();

    fn build_chart<DB: DrawingBackend>(
        &self,
        _state: &Self::State,
        mut chart: plotters_iced::ChartBuilder<DB>,
    ) {
        let (min_ts, max_ts) = self.x_range;
        let data = filter_series_to_range(&self.data, min_ts, max_ts);
        let (min_val, max_val) = match data.split_first() {
            Some((&(_, first), rest)) => rest.iter().fold((first, first), |(min, max), &(_, v)| {
                (min.min(v), max.max(v))
            }),
            None => (0.0, 1.0),
        };

        let val_margin = (max_val - min_val).abs().max(1.0) * 0.08;
        let val_range = (min_val - val_margin)..(max_val + val_margin);

        let (left, right) = plot_insets(self.width);
        let mut chart = chart
            .x_label_area_size(35)
            .y_label_area_size(left - right)
            .margin_left(right)
            .margin_right(right)
            .margin_top(CHART_MARGIN)
            .margin_bottom(CHART_MARGIN)
            .build_cartesian_2d(min_ts..max_ts, val_range)
            .expect("build chart");

        let label_style = ("sans-serif", 11).into_font().color(&CHART_LABEL);
        let seconds_per_tick = (max_ts - min_ts) / 8_000.0;
        let decimals = (-seconds_per_tick.log10().floor()).clamp(1.0, 9.0) as usize;
        chart
            .configure_mesh()
            .light_line_style(CHART_GRID.mix(0.15))
            .bold_line_style(CHART_GRID.mix(0.35))
            .axis_style(ShapeStyle::from(&CHART_LABEL.mix(0.8)).stroke_width(1))
            .label_style(label_style)
            .x_label_formatter(&|v| format!("{:.decimals$}s", v / 1000.0))
            .y_label_formatter(&|v| format_axis_value(*v))
            .x_labels(((self.width as usize) / 75).clamp(1, 8))
            .y_labels(6)
            .draw()
            .expect("draw mesh");

        let line_color = CHART_COLORS[self.color_idx];
        let fill_color = line_color.mix(0.12);

        match data {
            [] => {}
            [point] => {
                chart
                    .draw_series(std::iter::once(Circle::new(*point, 2, line_color.filled())))
                    .expect("draw point");
            }
            data => {
                chart
                    .draw_series(
                        AreaSeries::new(data.iter().copied(), min_val - val_margin, fill_color)
                            .border_style(ShapeStyle::from(&line_color).stroke_width(2)),
                    )
                    .expect("draw area");
            }
        }

        self.draw_flight_mode_markers(chart.plotting_area(), max_val);

        if let Some(ct) = self.cursor_time {
            if ct >= min_ts && ct <= max_ts {
                let y_min = min_val - val_margin;
                let y_max = max_val + val_margin;
                chart
                    .draw_series(std::iter::once(DashedPathElement::new(
                        vec![(ct, y_min), (ct, y_max)],
                        4,
                        4,
                        ShapeStyle::from(&CURSOR_LINE_COLOR).stroke_width(1),
                    )))
                    .expect("draw cursor line");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_axis_value() {
        assert_eq!(format_axis_value(1.5), "1.5");
        assert_eq!(format_axis_value(1.0), "1");
        assert_eq!(format_axis_value(0.1234), "0.1234");
        assert_eq!(format_axis_value(100.0), "100");
    }
}
