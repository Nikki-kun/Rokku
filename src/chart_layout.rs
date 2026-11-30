pub const CHART_SPACING: f32 = 16.0;
pub const CHART_CARD_PADDING: f32 = 16.0;

pub const MIN_CARD_WIDTH: f32 = 200.0;

#[derive(Debug, Clone, Copy)]
pub struct SplitBounds {
    available: f32,
    left_minimum: f32,
    right_minimum: f32,
}

impl SplitBounds {
    pub fn new(width: f32, left: &ChartLayout, right: &ChartLayout) -> Self {
        let left_minimum = left.minimum_width();
        let right_minimum = right.minimum_width();
        Self {
            available: (width - CHART_SPACING).max(left_minimum + right_minimum),
            left_minimum,
            right_minimum,
        }
    }

    pub fn widths(self, ratio: f32) -> (f32, f32) {
        let left = self.clamp_left(self.available * ratio);
        (left, self.available - left)
    }

    pub fn can_resize(self) -> bool {
        self.available > self.left_minimum + self.right_minimum
    }

    fn clamp_left(self, left: f32) -> f32 {
        left.clamp(self.left_minimum, self.available - self.right_minimum)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitPath {
    pub row: usize,
    pub sides: Vec<SplitSide>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitSide {
    Left,
    Right,
}

#[derive(Debug)]
pub struct ChartResize {
    pub path: SplitPath,
    pub ratio: f32,
    bounds: SplitBounds,
    start_x: f32,
    start_left: f32,
    original_ratio: f32,
}

impl ChartResize {
    pub fn new(path: SplitPath, bounds: SplitBounds, pointer_x: f32, ratio: f32) -> Self {
        let (start_left, _) = bounds.widths(ratio);
        Self {
            path,
            ratio,
            bounds,
            start_x: pointer_x,
            start_left,
            original_ratio: ratio,
        }
    }

    pub fn move_to(&mut self, x: f32) {
        let delta = x - self.start_x;
        self.ratio = if delta == 0.0 {
            self.original_ratio
        } else {
            self.bounds.clamp_left(self.start_left + delta) / self.bounds.available
        };
    }
}

impl SplitPath {
    pub fn child(&self, side: SplitSide) -> Self {
        let mut child = self.clone();
        child.sides.push(side);
        child
    }
}

#[derive(Debug, PartialEq)]
pub enum ChartLayout {
    Chart(String),
    Split {
        left: Box<Self>,
        right: Box<Self>,
        ratio: f32,
    },
}

impl ChartLayout {
    pub fn group_row(rows: &[Self], field: &str) -> Option<usize> {
        rows.iter()
            .position(|row| matches!(row, Self::Split { .. }) && row.contains(field))
    }

    pub fn detach(rows: &mut Vec<Self>, field: &str) -> bool {
        let Some(index) = Self::group_row(rows, field) else {
            return false;
        };

        Self::remove(rows, field);
        rows.insert(index + 1, Self::Chart(field.to_owned()));
        true
    }

    pub fn move_next_to(rows: &mut Vec<Self>, source: &str, target: &str) -> bool {
        if source == target
            || !rows.iter().any(|row| row.contains(source))
            || !rows.iter().any(|row| row.contains(target))
        {
            return false;
        }

        Self::remove(rows, source);
        rows.iter_mut().any(|row| row.split_at(target, source))
    }

    pub fn remove(rows: &mut Vec<Self>, field: &str) {
        *rows = std::mem::take(rows)
            .into_iter()
            .filter_map(|row| row.without(field))
            .collect();
    }

    pub fn card_width_in(rows: &[Self], field: &str, width: f32) -> Option<f32> {
        rows.iter().find_map(|row| row.card_width(field, width))
    }

    pub fn dashboard_width(rows: &[Self], viewport_width: f32) -> f32 {
        rows.iter()
            .map(Self::minimum_width)
            .fold(viewport_width, f32::max)
    }

    fn minimum_width(&self) -> f32 {
        match self {
            Self::Chart(_) => MIN_CARD_WIDTH,
            Self::Split { left, right, .. } => {
                left.minimum_width() + CHART_SPACING + right.minimum_width()
            }
        }
    }

    fn contains(&self, field: &str) -> bool {
        match self {
            Self::Chart(param) => param == field,
            Self::Split { left, right, .. } => left.contains(field) || right.contains(field),
        }
    }

    pub fn set_split_ratio(rows: &mut [Self], path: &SplitPath, new_ratio: f32) -> bool {
        let Some(mut node) = rows.get_mut(path.row) else {
            return false;
        };
        for side in &path.sides {
            let Self::Split { left, right, .. } = node else {
                return false;
            };
            node = match side {
                SplitSide::Left => left,
                SplitSide::Right => right,
            };
        }
        if let Self::Split { ratio, .. } = node {
            if *ratio != new_ratio {
                *ratio = new_ratio;
                return true;
            }
        }
        false
    }

    fn card_width(&self, field: &str, width: f32) -> Option<f32> {
        match self {
            Self::Chart(param) => (param == field).then_some(width),
            Self::Split { left, right, ratio } => {
                let (left_width, right_width) = SplitBounds::new(width, left, right).widths(*ratio);
                left.card_width(field, left_width)
                    .or_else(|| right.card_width(field, right_width))
            }
        }
    }

    fn without(self, field: &str) -> Option<Self> {
        match self {
            Self::Chart(ref param) if param == field => None,
            Self::Chart(_) => Some(self),
            Self::Split { left, right, ratio } => match (left.without(field), right.without(field))
            {
                (Some(left), Some(right)) => Some(Self::Split {
                    left: Box::new(left),
                    right: Box::new(right),
                    ratio,
                }),
                (remaining, None) | (None, remaining) => remaining,
            },
        }
    }

    fn split_at(&mut self, target: &str, source: &str) -> bool {
        match self {
            Self::Chart(param) if param == target => {
                let target = std::mem::take(param);
                *self = Self::Split {
                    left: Box::new(Self::Chart(target)),
                    right: Box::new(Self::Chart(source.to_owned())),
                    ratio: 0.5,
                };
                true
            }
            Self::Chart(_) => false,
            Self::Split { left, right, .. } => {
                left.split_at(target, source) || right.split_at(target, source)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_dashboard_keeps_every_nested_chart_at_its_minimum_width() {
        let chart = |field: &str| ChartLayout::Chart(field.to_owned());
        let split = |left, right, ratio| ChartLayout::Split {
            left: Box::new(left),
            right: Box::new(right),
            ratio,
        };
        let rows = [split(chart("A"), split(chart("B"), chart("C"), 0.99), 0.99)];
        let width = ChartLayout::dashboard_width(&rows, 250.0);
        assert_eq!(width, 3.0 * MIN_CARD_WIDTH + 2.0 * CHART_SPACING);
        for field in ["A", "B", "C"] {
            assert_eq!(
                ChartLayout::card_width_in(&rows, field, width),
                Some(MIN_CARD_WIDTH)
            );
        }
        let ChartLayout::Split { left, right, .. } = &rows[0] else {
            panic!("Expected a split");
        };
        assert!(!SplitBounds::new(width, left, right).can_resize());
        assert!(SplitBounds::new(width + 100.0, left, right).can_resize());
    }
}
