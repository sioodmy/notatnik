//! Inline table results store a recipe, never a snapshot of another note's data.
use crate::note_table::{Kind, MAX_CELL, MAX_LABEL, Row, Summary, Table};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use num_bigint::BigInt;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Query {
    pub table: String,
    pub summary: Summary,
    pub column: String,
    pub filters: Vec<Filter>,
    pub prefix: String,
    pub suffix: String,
    pub size: Size,
    pub highlight: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    Normal,
    Large,
}

impl Size {
    pub fn pixels(self) -> f32 {
        match self {
            Self::Small => 13.,
            Self::Normal => 16.,
            Self::Large => 23.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    pub column: String,
    pub kind: Kind,
    pub op: Op,
    pub value: String,
    pub end: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Is,
    IsNot,
    Contains,
    From,
    Until,
    Between,
    Empty,
    Filled,
}

impl Op {
    pub fn choices(kind: Kind) -> &'static [Self] {
        use Op::*;
        match kind {
            Kind::Date => &[Between, From, Until, Is, Empty, Filled],
            Kind::Number | Kind::Rating => &[Is, From, Until, Between, Empty, Filled],
            Kind::Text => &[Contains, Is, IsNot, Empty, Filled],
            Kind::Checkbox => &[Filled, Empty],
            _ => &[Is, IsNot, Empty, Filled],
        }
    }

    pub fn needs_value(self) -> bool {
        !matches!(self, Self::Empty | Self::Filled)
    }
}

// Compare scaled integers, including negative values and fractions beyond f64 precision.
fn compare(kind: Kind, a: &str, b: &str) -> Ordering {
    if !kind.supports_summary() {
        return a.cmp(b);
    }
    let places = |s: &str| s.split_once('.').map_or(0, |(_, f)| f.len());
    let scale = places(a).max(places(b));
    let scaled = |s: &str| {
        let digits = s.replace('.', "") + &"0".repeat(scale - places(s));
        BigInt::parse_bytes(digits.as_bytes(), 10)
    };
    scaled(a).cmp(&scaled(b))
}

impl Filter {
    fn valid(&self, table: &Table) -> bool {
        let Some(col) = table
            .columns
            .iter()
            .find(|c| c.id == self.column && c.kind == self.kind)
        else {
            return false;
        };
        let accepts = |v: &str| !v.is_empty() && col.accepts(v);
        Op::choices(self.kind).contains(&self.op)
            && (!self.op.needs_value() || accepts(&self.value))
            && (self.op != Op::Between
                || (accepts(&self.end) && compare(self.kind, &self.value, &self.end).is_le()))
    }

    fn matches(&self, row: &Row) -> bool {
        let cell = row.cells.get(&self.column).map_or("", String::as_str);
        match self.op {
            Op::Empty => cell.is_empty(),
            Op::Filled => !cell.is_empty(),
            _ if cell.is_empty() => false,
            Op::Contains => cell.to_lowercase().contains(&self.value.to_lowercase()),
            Op::Is => compare(self.kind, cell, &self.value).is_eq(),
            Op::IsNot => cell != self.value,
            Op::From => compare(self.kind, cell, &self.value).is_ge(),
            Op::Until => compare(self.kind, cell, &self.value).is_le(),
            Op::Between => {
                compare(self.kind, cell, &self.value).is_ge()
                    && compare(self.kind, cell, &self.end).is_le()
            }
        }
    }
}

impl Query {
    pub fn markup(&self) -> String {
        format!(
            "@?{{{}}}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap())
        )
    }

    pub fn from_prefix(text: &str) -> Option<(Self, usize)> {
        let encoded = text.strip_prefix("@?{")?;
        let len = encoded
            .as_bytes()
            .iter()
            .take(65536)
            .position(|b| *b == b'}')?;
        let query: Self =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(&encoded[..len]).ok()?).ok()?;
        query.valid_shape().then_some((query, len + 4))
    }

    pub fn valid_shape(&self) -> bool {
        let label = |s: &str| s.chars().count() <= MAX_LABEL && !s.chars().any(char::is_control);
        label(&self.prefix)
            && label(&self.suffix)
            && self.filters.len() <= 8
            && self
                .filters
                .iter()
                .all(|f| f.value.chars().count() <= MAX_CELL && f.end.chars().count() <= MAX_CELL)
    }

    pub fn evaluate(&self, table: &Table) -> Option<(String, usize)> {
        if !self.valid_shape() || !self.filters.iter().all(|f| f.valid(table)) {
            return None;
        }
        let rows: Vec<_> = table
            .rows
            .iter()
            .filter(|r| self.filters.iter().all(|f| f.matches(r)))
            .collect();
        let count = rows.len();
        let value = if self.summary == Summary::Count {
            count.to_string()
        } else {
            let column = table
                .columns
                .iter()
                .find(|c| c.id == self.column && c.kind.supports_summary())?;
            self.summary.calculate(column, rows).unwrap_or_else(|| {
                if self.summary == Summary::Sum {
                    "0"
                } else {
                    "—"
                }
                .into()
            })
        };
        Some((value, count))
    }

    pub fn label(&self, value: &str, lang: &str) -> String {
        let value = if lang == "pl" {
            value.replace('.', ",")
        } else {
            value.to_owned()
        };
        [self.prefix.trim(), &value, self.suffix.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn expenses() -> (Table, Query) {
        let table = Table::parse(
            &json!({
                "columns": [
                    {"id":"cost","title":"Kwota","kind":"number"},
                    {"id":"who","title":"Kto","kind":"select","options":["Cecylia","Antek"]},
                    {"id":"day","title":"Data","kind":"date"}
                ],
                "rows": [
                    {"id":"a","cells":{"cost":"111","who":"Cecylia","day":"2026-12-15"}},
                    {"id":"b","cells":{"cost":"20","who":"Antek","day":"2026-12-09"}},
                    {"id":"c","cells":{"cost":"0.05","who":"Cecylia","day":"2026-12-09"}},
                    {"id":"d","cells":{"cost":"3","who":"Cecylia","day":"2026-12-16"}},
                    {"id":"e","cells":{"cost":"4","who":"Cecylia"}}
                ]
            })
            .to_string(),
        )
        .unwrap();
        let q = Query {
            table: "table1".into(),
            column: "cost".into(),
            summary: Summary::Sum,
            filters: vec![
                Filter {
                    column: "who".into(),
                    kind: Kind::Select,
                    op: Op::Is,
                    value: "Cecylia".into(),
                    end: String::new(),
                },
                Filter {
                    column: "day".into(),
                    kind: Kind::Date,
                    op: Op::Between,
                    value: "2026-12-09".into(),
                    end: "2026-12-15".into(),
                },
            ],
            prefix: "Wydatki".into(),
            suffix: "zł".into(),
            size: Size::Large,
            highlight: true,
        };
        (table, q)
    }

    #[test]
    fn expense_range_includes_both_days_and_follows_changes() {
        let (mut t, q) = expenses();
        assert_eq!(q.evaluate(&t), Some(("111.05".into(), 2)));
        assert_eq!(q.label("111.05", "pl"), "Wydatki 111,05 zł");
        t.columns[0].title = "Wydano".into();
        t.set_cell("a", "cost", "100.95".into());
        assert_eq!(q.evaluate(&t), Some(("101.00".into(), 2)));
        t.columns.remove(0);
        assert!(q.evaluate(&t).is_none());
    }

    #[test]
    fn incomplete_ranges_are_not_confused_with_zero_matches() {
        let (t, mut q) = expenses();
        q.filters[1].value = "2026-12-20".into();
        assert!(q.evaluate(&t).is_none());
        q.filters[1].end = "2026-12-31".into();
        assert_eq!(q.evaluate(&t), Some(("0".into(), 0)));
        q.summary = Summary::Average;
        assert_eq!(q.evaluate(&t), Some(("—".into(), 0)));
        q.summary = Summary::Count;
        q.filters = vec![Filter {
            column: "day".into(),
            kind: Kind::Date,
            op: Op::Empty,
            value: String::new(),
            end: String::new(),
        }];
        assert_eq!(q.evaluate(&t), Some(("1".into(), 1)));
    }

    #[test]
    fn exact_comparison_and_safe_inline_encoding() {
        assert!(compare(Kind::Number, "-9007199254740993.1", "-9007199254740993.09").is_lt());
        let (_, mut q) = expenses();
        q.prefix = "**ą** } $x".into();
        let markup = q.markup();
        assert_eq!(
            Query::from_prefix(&format!("{markup}.")),
            Some((q, markup.len()))
        );
        assert!(Query::from_prefix("@?{broken}").is_none());
    }
}
