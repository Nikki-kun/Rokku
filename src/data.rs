use std::{collections::HashMap, ops::RangeInclusive, sync::Arc};

pub(crate) mod images;
pub use images::{ImageFrame, ImageRecording, ImageTrack};

pub const MAX_CHART_POINTS: usize = 250;

const TIMESTAMP_FIELDS: &[&str] = &["TimeUS", "timestamp"];

#[derive(Clone, Debug, Default)]
pub struct ParsedLog {
    pub(crate) series: HashMap<String, Vec<(u64, f64)>>,
    pub(crate) source_time_range: Option<(u64, u64)>,
    pub(crate) parameters: Vec<String>,
    pub(crate) parameter_groups: Vec<ParamGroup>,
    pub(crate) info_entries: Vec<LogInfoEntry>,
    pub(crate) flight_mode_changes: Vec<FlightModeChange>,
    pub(crate) image_recording: Option<Arc<ImageRecording>>,
}

impl ParsedLog {
    pub fn images(&self) -> Option<&Arc<ImageRecording>> {
        self.image_recording.as_ref()
    }
}

pub type Sample = (u64, f64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlightModeChange {
    /// Nanoseconds relative to the same origin as the telemetry series.
    pub time_ns: u64,
    pub label: String,
}

/// A recording's series are addressed within that recording. Queries use nanoseconds
/// relative to its origin, and may include an adjacent sample on either side for plotting.
pub trait LogSource: Send + Sync {
    fn origin_ns(&self) -> Option<u64>;
    /// Recording duration on the same time axis used by series queries.
    fn duration_ns(&self) -> Option<u64> {
        None
    }
    fn parameters(&self) -> &[String];
    fn parameter_groups(&self) -> &[ParamGroup];
    fn info_entries(&self) -> &[LogInfoEntry];
    fn flight_mode_changes(&self) -> &[FlightModeChange] {
        &[]
    }
    fn series_end_ns(&self, field: &str) -> Option<u64>;
    fn query_series(
        &self,
        field: &str,
        window: RangeInclusive<u64>,
        limit: usize,
    ) -> anyhow::Result<Vec<Sample>>;
    /// Look up an original sample, or linearly interpolate between its neighbors.
    /// This runs on the UI thread, so implementations must use locally available data.
    fn sample_at(&self, field: &str, time_ns: u64) -> Option<f64>;
}

impl LogSource for ParsedLog {
    fn origin_ns(&self) -> Option<u64> {
        self.source_time_range.map(|(start, _)| start)
    }

    fn duration_ns(&self) -> Option<u64> {
        self.source_time_range.map(|(start, end)| end - start)
    }

    fn parameters(&self) -> &[String] {
        &self.parameters
    }

    fn parameter_groups(&self) -> &[ParamGroup] {
        &self.parameter_groups
    }

    fn info_entries(&self) -> &[LogInfoEntry] {
        &self.info_entries
    }

    fn flight_mode_changes(&self) -> &[FlightModeChange] {
        &self.flight_mode_changes
    }

    fn series_end_ns(&self, field: &str) -> Option<u64> {
        Some(self.series.get(field)?.last()?.0 - self.origin_ns()?)
    }

    fn query_series(
        &self,
        field: &str,
        window: RangeInclusive<u64>,
        limit: usize,
    ) -> anyhow::Result<Vec<Sample>> {
        let data = self
            .series
            .get(field)
            .ok_or_else(|| anyhow::anyhow!("Unknown field: {field}"))?;
        let origin = self.origin_ns().unwrap_or_default();
        let Some(start) = origin
            .checked_add(*window.start())
            .filter(|_| !window.is_empty())
        else {
            return Ok(Vec::new());
        };
        let slice = filter_series_to_range(data, start, origin.saturating_add(*window.end()));
        Ok(downsample_series(slice, limit)
            .into_iter()
            .map(|(time, value)| (time - origin, value))
            .collect())
    }

    fn sample_at(&self, field: &str, time_ns: u64) -> Option<f64> {
        let data = self.series.get(field)?;
        let time = self.origin_ns()?.checked_add(time_ns)?;
        let next = data.partition_point(|&(t, _)| t <= time);
        let &(left_time, left_value) = data.get(next.checked_sub(1)?)?;
        if left_time == time {
            return Some(left_value);
        }
        let &(right_time, right_value) = data.get(next)?;
        let fraction = (time - left_time) as f64 / (right_time - left_time) as f64;
        Some(left_value * (1.0 - fraction) + right_value * fraction)
    }
}

pub fn is_timestamp_field(field_name: &str) -> bool {
    TIMESTAMP_FIELDS.contains(&field_name)
}

pub fn filter_series_to_range<T: Copy + PartialOrd>(
    data: &[(T, f64)],
    range_start: T,
    range_end: T,
) -> &[(T, f64)] {
    if data.is_empty()
        || range_start > range_end
        || range_start > data[data.len() - 1].0
        || range_end < data[0].0
    {
        return &[];
    }
    let start_idx = data.partition_point(|(t, _)| *t < range_start);
    let end_idx = data.partition_point(|(t, _)| *t <= range_end);
    let start_idx = start_idx.saturating_sub(1);
    let end_idx = end_idx.min(data.len().saturating_sub(1));
    if start_idx > end_idx {
        return &[];
    }
    &data[start_idx..=end_idx]
}

fn downsample_series(data: &[Sample], max_points: usize) -> Vec<Sample> {
    if data.len() <= max_points {
        return data.to_vec();
    }
    match max_points {
        0 => return Vec::new(),
        1 => return vec![data[0]],
        2 => return vec![data[0], data[data.len() - 1]],
        _ => {}
    }

    let time_origin = data[0].0;
    let n_buckets = max_points - 2;
    let mut result = Vec::with_capacity(max_points);
    result.push(data[0]);

    let bucket_size = (data.len() - 2) as f64 / n_buckets as f64;

    for i in 0..n_buckets {
        let bucket_start = 1 + (i as f64 * bucket_size) as usize;
        let bucket_end = 1 + ((i + 1) as f64 * bucket_size) as usize;
        let bucket_end = bucket_end.min(data.len() - 1);

        if bucket_start >= bucket_end {
            continue;
        }

        let next_bucket_start = bucket_end;
        let next_bucket_end = 1 + ((i + 2) as f64 * bucket_size) as usize;
        let next_bucket_end = next_bucket_end.min(data.len());
        let next_count = (next_bucket_end - next_bucket_start).max(1);
        let (next_sum_x, next_sum_y) = data[next_bucket_start..next_bucket_end]
            .iter()
            .fold((0.0, 0.0), |(sx, sy), &(x, y)| {
                (sx + (x - time_origin) as f64, sy + y)
            });
        let next_avg = (
            next_sum_x / next_count as f64,
            next_sum_y / next_count as f64,
        );

        let (prev_t, prev_y) = *result.last().unwrap();
        let prev_x = (prev_t - time_origin) as f64;

        let mut max_area = 0.0f64;
        let mut best_point = data[bucket_start];

        for &point in &data[bucket_start..bucket_end] {
            let area = (((point.0 - prev_t) as f64) * (next_avg.1 - prev_y)
                - (next_avg.0 - prev_x) * (point.1 - prev_y))
                .abs();
            if area > max_area {
                max_area = area;
                best_point = point;
            }
        }

        result.push(best_point);
    }

    result.push(*data.last().unwrap());
    result
}

#[derive(Debug, Clone)]
pub struct ParamGroup {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogInfoKind {
    Parameter,
    Metadata,
}

#[derive(Debug, Clone)]
pub struct LogInfoEntry {
    pub kind: LogInfoKind,
    pub name: String,
    pub value: String,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use super::*;

    fn make_parsed_log(
        series: impl IntoIterator<Item = (&'static str, Vec<(u64, f64)>)>,
    ) -> ParsedLog {
        let series: HashMap<String, Vec<(u64, f64)>> = series
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let mut min_ns = u64::MAX;
        let mut max_ns = 0u64;
        for v in series.values() {
            for &(ns, _) in v {
                min_ns = min_ns.min(ns);
                max_ns = max_ns.max(ns);
            }
        }
        let source_time_range = (min_ns <= max_ns).then_some((min_ns, max_ns));
        let parameters: Vec<String> = series.keys().cloned().collect();
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in &parameters {
            if let Some((name, field)) = p.split_once('.') {
                groups
                    .entry(name.to_string())
                    .or_default()
                    .push(field.to_string());
            }
        }
        let parameter_groups: Vec<ParamGroup> = groups
            .into_iter()
            .map(|(name, mut fields)| {
                fields.sort();
                fields.dedup();
                ParamGroup { name, fields }
            })
            .collect();
        ParsedLog {
            series,
            source_time_range,
            parameters,
            parameter_groups,
            info_entries: Vec::new(),
            flight_mode_changes: Vec::new(),
            image_recording: None,
        }
    }

    #[test]
    fn test_downsample_series_returns_all_when_under_threshold() {
        let data: Vec<Sample> = (0..100).map(|i| (i, i as f64 * 2.0)).collect();
        let result = downsample_series(&data, 500);
        assert_eq!(result.len(), 100);
        assert_eq!(result, data);
    }

    #[test]
    fn test_downsample_series_reduces_points() {
        let data: Vec<Sample> = (0..5000).map(|i| (i, i as f64)).collect();
        let result = downsample_series(&data, 250);
        assert!(result.len() <= 250);
        assert_eq!(result[0], (0, 0.0));
        assert_eq!(result.last().copied(), Some((4999, 4999.0)));
    }

    #[test]
    fn test_downsample_series_preserves_first_and_last() {
        let data = vec![(1, 10.0), (2, 20.0), (3, 30.0), (4, 40.0), (5, 50.0)];
        let result = downsample_series(&data, 3);
        assert_eq!(result[0], (1, 10.0));
        assert_eq!(result.last().copied(), Some((5, 50.0)));
    }

    #[test]
    fn test_time_range() {
        let log = make_parsed_log([(
            "A.x",
            vec![(1_000_000, 1.0), (5_000_000, 2.0), (3_000_000, 1.5)],
        )]);
        assert_eq!(log.source_time_range, Some((1_000_000, 5_000_000)));
    }

    #[test]
    fn test_time_range_empty() {
        let log = ParsedLog::default();
        assert_eq!(log.origin_ns(), None);
    }

    #[test]
    fn test_parameters() {
        let log = make_parsed_log([
            ("GPS.Lat", vec![(0, 55.0)]),
            ("GPS.Lng", vec![(0, 37.0)]),
            ("ATT.Roll", vec![(0, 0.1)]),
        ]);
        let params = log.parameters();
        assert_eq!(params.len(), 3);
        assert!(params.contains(&"ATT.Roll".to_string()));
        assert!(params.contains(&"GPS.Lat".to_string()));
        assert!(params.contains(&"GPS.Lng".to_string()));
    }

    #[test]
    fn test_parameters_excludes_timestamp_fields() {
        let log = make_parsed_log([
            ("AETR.SS", vec![(1_000_000, 5.0)]),
            ("GPS.Lat", vec![(2_000_000, 55.0)]),
        ]);
        let params = log.parameters();
        assert!(!params.iter().any(|p| p.ends_with(".TimeUS")));
        assert!(!params.iter().any(|p| p.ends_with(".timestamp")));
        assert!(params.contains(&"AETR.SS".to_string()));
        assert!(params.contains(&"GPS.Lat".to_string()));
    }

    #[test]
    fn test_is_timestamp_field() {
        assert!(is_timestamp_field("TimeUS"));
        assert!(is_timestamp_field("timestamp"));
        assert!(!is_timestamp_field("SS"));
        assert!(!is_timestamp_field("Lat"));
    }

    #[test]
    fn test_parameter_groups() {
        let log = make_parsed_log([
            ("AETR.SS", vec![(1_000_000, 5.0)]),
            ("AETR.Rudd", vec![(1_000_000, 10.0)]),
            ("GPS.Lat", vec![(2_000_000, 55.0)]),
            ("GPS.Lng", vec![(2_000_000, 37.0)]),
        ]);
        let groups = log.parameter_groups();
        assert_eq!(groups.len(), 2);
        let aetr = groups.iter().find(|g| g.name == "AETR").unwrap();
        assert_eq!(aetr.fields.len(), 2);
        assert!(aetr.fields.contains(&"Rudd".to_string()));
        assert!(aetr.fields.contains(&"SS".to_string()));
    }

    #[test]
    fn test_query_series() {
        let log = make_parsed_log([
            ("A.v", vec![(1_000_000, 10.0), (2_000_000, 20.0)]),
            ("B.v", vec![(3_000_000, 99.0)]),
        ]);
        let series = log.query_series("A.v", 0..=u64::MAX, 10).unwrap();
        assert_eq!(series.len(), 2);
        assert_eq!(series[0], (0, 10.0));
        assert_eq!(series[1], (1_000_000, 20.0));
    }

    #[test]
    fn test_filter_leaves_empty_ranges_blank_and_keeps_segment_neighbors() {
        let series = vec![(12_000, 1.0), (13_000, 2.0)];
        assert!(filter_series_to_range(&series, 0, 11_000).is_empty());
        assert!(filter_series_to_range(&series, 14_000, 15_000).is_empty());
        assert_eq!(filter_series_to_range(&series, 12_200, 12_800), series);
    }

    #[test]
    fn test_query_series_normalizes_epoch_with_nanosecond_precision() {
        let log = make_parsed_log([(
            "A.v",
            vec![
                (1_700_000_000_000_000_000, 1.0),
                (1_700_000_000_000_000_001, 2.0),
                (1_700_000_000_000_000_002, 3.0),
            ],
        )]);
        let series = log.query_series("A.v", 0..=u64::MAX, 10).unwrap();
        assert_eq!(series.len(), 3);
        assert_eq!(series[0].0, 0);
        assert_eq!(series[1].0, 1);
        assert_eq!(series[2].0, 2);
    }

    #[test]
    fn queries_enforce_the_limit_without_affecting_the_original_samples() {
        let log = make_parsed_log([("A.v", vec![(0, 0.0), (1, 9.0), (2, 0.0)])]);
        assert_eq!(
            log.query_series("A.v", 0..=2, 2).unwrap(),
            [(0, 0.0), (2, 0.0)]
        );
        assert!(log.query_series("A.v", 0..=2, 0).unwrap().is_empty());
        assert_eq!(log.sample_at("A.v", 1), Some(9.0));
    }

    #[test]
    fn test_chart_time_range_starts_at_zero() {
        let log = make_parsed_log([("A.v", vec![(1_000_000, 10.0), (3_000_000, 30.0)])]);
        assert_eq!(log.series_end_ns("A.v"), Some(2_000_000));
    }

    #[test]
    fn test_sample_at_uses_original_points() {
        let log = make_parsed_log([("A.v", vec![(1_000_000, 10.0), (2_000_000, 20.0)])]);
        assert_eq!(log.sample_at("A.v", 0), Some(10.0));
        assert_eq!(log.sample_at("A.v", 500_000), Some(15.0));
    }

    #[test]
    fn test_sample_at_rejects_out_of_range_or_unknown_field() {
        let log = make_parsed_log([
            ("A.v", vec![(1_000_000, 10.0), (3_000_000, 30.0)]),
            ("A.x", vec![(2_000_000, 99.0)]),
        ]);
        assert_eq!(log.sample_at("A.v", 2_000_001), None);
        assert_eq!(log.sample_at("missing", 0), None);
    }
}
