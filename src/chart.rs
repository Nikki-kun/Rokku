use plotters::element::DashedPathElement;
use plotters::prelude::*;
use plotters::style::Color;
use plotters_backend::DrawingBackend;
use plotters_iced::Chart;
use rokku::data::filter_series_to_range;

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

pub struct LogChart {
    data: ChartPoints,
    color_idx: usize,
    cursor_time: Option<f64>,
    x_range: (f64, f64),
    width: f32,
}

impl LogChart {
    pub fn new(
        data: ChartPoints,
        color_idx: usize,
        cursor_time: Option<f64>,
        x_range: (f64, f64),
        width: f32,
    ) -> Self {
        Self {
            data,
            color_idx: color_idx % CHART_COLORS.len(),
            cursor_time,
            x_range,
            width,
        }
    }
}

impl Chart<Message> for LogChart {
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
