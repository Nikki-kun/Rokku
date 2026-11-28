pub const CHART_SPACING: f32 = 16.0;
pub const CHART_CARD_PADDING: f32 = 16.0;

#[derive(Debug, PartialEq, Eq)]
pub enum ChartLayout {
    Chart(String),
    Split(Box<Self>, Box<Self>),
}

impl ChartLayout {
    pub fn move_next_to(rows: &mut Vec<Self>, source: &str, target: &str) -> bool {
        if source == target
            || Self::depth_in(rows, source).is_none()
            || Self::depth_in(rows, target).is_none()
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

    pub fn depth_in(rows: &[Self], field: &str) -> Option<usize> {
        rows.iter().find_map(|row| row.depth(field))
    }

    fn depth(&self, field: &str) -> Option<usize> {
        match self {
            Self::Chart(param) => (param == field).then_some(0),
            Self::Split(left, right) => left
                .depth(field)
                .or_else(|| right.depth(field))
                .map(|d| d + 1),
        }
    }

    fn without(self, field: &str) -> Option<Self> {
        match self {
            Self::Chart(ref param) if param == field => None,
            Self::Chart(_) => Some(self),
            Self::Split(left, right) => match (left.without(field), right.without(field)) {
                (Some(left), Some(right)) => Some(Self::Split(Box::new(left), Box::new(right))),
                (remaining, None) | (None, remaining) => remaining,
            },
        }
    }

    fn split_at(&mut self, target: &str, source: &str) -> bool {
        match self {
            Self::Chart(param) if param == target => {
                let target = std::mem::take(param);
                *self = Self::Split(
                    Box::new(Self::Chart(target)),
                    Box::new(Self::Chart(source.to_owned())),
                );
                true
            }
            Self::Chart(_) => false,
            Self::Split(left, right) => {
                left.split_at(target, source) || right.split_at(target, source)
            }
        }
    }
}
