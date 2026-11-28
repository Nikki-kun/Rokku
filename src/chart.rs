use plotters::element::DashedPathElement;
use plotters::prelude::*;
use plotters::style::Color;
use plotters_backend::DrawingBackend;
use plotters_iced::Chart;

use crate::app::Message;
use crate::data::{downsample_series, filter_series_to_range};

pub const CHART_PLOT_LEFT: f32 = 65.0;
pub const CHART_PLOT_RIGHT: f32 = 15.0;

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
    data: Vec<(f64, f64)>,
    color_idx: usize,
    cursor_time: Option<f64>,
    x_range: (f64, f64),
}

impl LogChart {
    pub fn with_cursor(
        data: &[(f64, f64)],
        color_idx: usize,
        cursor_time: Option<f64>,
        x_range: (f64, f64),
        max_chart_points: usize,
    ) -> Self {
        let max_chart_points = max_chart_points.clamp(10, 100_000);
        let data = downsample_series(
            filter_series_to_range(data, x_range.0, x_range.1),
            max_chart_points,
        );
        Self {
            data,
            color_idx: color_idx % CHART_COLORS.len(),
            cursor_time,
            x_range,
        }
    }

    pub fn value_at_time(&self, time: f64) -> Option<f64> {
        if !(self.x_range.0..=self.x_range.1).contains(&time) {
            return None;
        }
        let next = self.data.partition_point(|(t, _)| *t <= time);
        let &(left_time, left_value) = self.data.get(next.checked_sub(1)?)?;
        if left_time == time {
            return Some(left_value);
        }
        let &(right_time, right_value) = self.data.get(next)?;
        let fraction = (time - left_time) / (right_time - left_time);
        Some(left_value + (right_value - left_value) * fraction)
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
        let (min_val, max_val) = match self.data.split_first() {
            Some((&(_, first), rest)) => rest.iter().fold((first, first), |(min, max), &(_, v)| {
                (min.min(v), max.max(v))
            }),
            None => (0.0, 1.0),
        };

        let val_margin = (max_val - min_val).abs().max(1.0) * 0.08;
        let val_range = (min_val - val_margin)..(max_val + val_margin);

        let mut chart = chart
            .x_label_area_size(35)
            .y_label_area_size(50)
            .margin(15)
            .build_cartesian_2d(min_ts..max_ts, val_range)
            .expect("build chart");

        let label_style = ("sans-serif", 11).into_font().color(&CHART_LABEL);
        chart
            .configure_mesh()
            .light_line_style(CHART_GRID.mix(0.15))
            .bold_line_style(CHART_GRID.mix(0.35))
            .axis_style(ShapeStyle::from(&CHART_LABEL.mix(0.8)).stroke_width(1))
            .label_style(label_style)
            .x_label_formatter(&|v| format!("{:.1}s", v / 1000.0))
            .y_label_formatter(&|v| format_axis_value(*v))
            .x_labels(8)
            .y_labels(6)
            .draw()
            .expect("draw mesh");

        let line_color = CHART_COLORS[self.color_idx];
        let fill_color = line_color.mix(0.12);

        match self.data.as_slice() {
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
    fn cursor_matches_the_visible_segments_after_downsampling() {
        let data: Vec<_> = (1..=100)
            .map(|t| (f64::from(t), f64::from(t % 2)))
            .collect();
        let chart = LogChart::with_cursor(&data, 0, None, (0.0, 101.0), 10);
        assert_eq!(chart.data.len(), 10);
        for segment in chart.data.windows(2) {
            let [(t1, y1), (t2, y2)] = [segment[0], segment[1]];
            assert_eq!(chart.value_at_time(t1), Some(y1));
            assert_eq!(chart.value_at_time((t1 + t2) / 2.0), Some((y1 + y2) / 2.0));
        }
        assert_eq!(chart.value_at_time(0.5), None);
        assert_eq!(chart.value_at_time(100.0), Some(0.0));
        assert_eq!(chart.value_at_time(100.5), None);

        let before_data = LogChart::with_cursor(&data, 0, None, (0.0, 0.5), 10);
        assert!(before_data.data.is_empty());
        assert_eq!(before_data.value_at_time(0.25), None);
    }

    #[test]
    fn test_format_axis_value() {
        assert_eq!(format_axis_value(1.5), "1.5");
        assert_eq!(format_axis_value(1.0), "1");
        assert_eq!(format_axis_value(0.1234), "0.1234");
        assert_eq!(format_axis_value(100.0), "100");
    }
}
