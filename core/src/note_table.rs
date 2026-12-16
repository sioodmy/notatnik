use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
};

use anyhow::{Result, ensure};
use chrono::NaiveDate;
use num_bigint::{BigInt, Sign};
use serde::{Deserialize, Serialize};

pub const MAX_COLUMNS: usize = 32;
pub const MAX_ROWS: usize = 500;
pub const MAX_LABEL: usize = 96;
pub const MAX_CELL: usize = 500;
pub const MAX_OPTIONS: usize = 16;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Text,
    Select,
    Status,
    Date,
    Checkbox,
    Rating,
    Number,
}

impl Kind {
    pub fn has_options(self) -> bool {
        matches!(self, Self::Select | Self::Status)
    }

    pub fn is_text_or_number(self) -> bool {
        matches!(self, Self::Text | Self::Number)
    }

    pub fn supports_summary(self) -> bool {
        matches!(self, Self::Number | Self::Rating)
    }

    pub fn normalize_input(self, value: &str) -> Cow<'_, str> {
        if self != Self::Number {
            return Cow::Borrowed(value);
        }
        let value = value.trim();
        if value.contains(',') {
            Cow::Owned(value.replace(',', "."))
        } else {
            Cow::Borrowed(value)
        }
    }

    pub fn accepts(self, value: &str) -> bool {
        match self {
            Self::Checkbox => value == "true",
            Self::Number => {
                let digits =
                    |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
                let unsigned = value.strip_prefix('-').unwrap_or(value);
                value.len() <= MAX_CELL
                    && unsigned.split_once('.').map_or_else(
                        || digits(unsigned),
                        |(integer, fraction)| digits(integer) && digits(fraction),
                    )
            }
            Self::Rating => matches!(
                value,
                "0.5" | "1" | "1.5" | "2" | "2.5" | "3" | "3.5" | "4" | "4.5" | "5"
            ),
            Self::Date => {
                let bytes = value.as_bytes();
                bytes.len() == 10
                    && bytes[4] == b'-'
                    && bytes[7] == b'-'
                    && !value.starts_with("0000")
                    && bytes
                        .iter()
                        .enumerate()
                        .all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit())
                    && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
            }
            Self::Select | Self::Status => valid_label(value),
            Self::Text => value.chars().count() <= MAX_CELL && !value.contains(['\n', '\r']),
        }
    }
}

pub fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= MAX_LABEL && !value.contains(['\n', '\r'])
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Summary {
    Sum,
    Average,
    Min,
    Max,
    Count,
}

impl Summary {
    pub const ALL: [Self; 5] = [Self::Sum, Self::Average, Self::Min, Self::Max, Self::Count];

    pub fn calculate<'a>(
        self,
        column: &Column,
        rows: impl IntoIterator<Item = &'a Row>,
    ) -> Option<String> {
        if !column.kind.supports_summary() {
            return None;
        }
        let values: Vec<_> = rows
            .into_iter()
            .filter_map(|row| row.cells.get(&column.id))
            .filter(|value| column.kind.accepts(value))
            .collect();
        if self == Self::Count {
            return Some(values.len().to_string());
        }
        let decimal_places =
            |value: &str| value.split_once('.').map_or(0, |(_, digits)| digits.len());
        let scale = values
            .iter()
            .map(|value| decimal_places(value))
            .max()?
            .max(if self == Self::Average { 2 } else { 0 });
        // Scale the decimal strings before doing arithmetic to preserve their precision.
        let scaled = values.iter().map(|value| {
            let digits = value.replace('.', "") + &"0".repeat(scale - decimal_places(value));
            BigInt::parse_bytes(digits.as_bytes(), 10).expect("validated decimal digits")
        });
        let result = match self {
            Self::Sum => scaled.sum(),
            Self::Average => {
                let count = BigInt::from(values.len());
                let total: BigInt = scaled.sum();
                let half = &count / 2u8;
                (if total.sign() == Sign::Minus {
                    total - half
                } else {
                    total + half
                }) / count
            }
            Self::Min => scaled.min()?,
            Self::Max => scaled.max()?,
            Self::Count => unreachable!(),
        };
        if scale == 0 {
            return Some(result.to_string());
        }
        let sign = if result.sign() == Sign::Minus {
            "-"
        } else {
            ""
        };
        let digits = format!("{:0>width$}", result.magnitude(), width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        Some(format!("{sign}{whole}.{fraction}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<Summary>,
}

impl Column {
    pub fn accepts(&self, value: &str) -> bool {
        self.kind.accepts(value)
            && (!self.kind.has_options() || self.options.iter().any(|option| option == value))
    }

    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_label(&self.title)
            && (self.options.is_empty() || self.kind.has_options())
            && (self.summary.is_none() || self.kind.supports_summary())
            && self.options.len() <= MAX_OPTIONS
            && self.options.iter().all(|label| valid_label(label))
            && self.options.iter().collect::<HashSet<_>>().len() == self.options.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub cells: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
}

impl Table {
    pub fn parse(json: &str) -> Option<Self> {
        if json.len() > MAX_BYTES {
            return None;
        }
        let table: Self = serde_json::from_str(json).ok()?;
        table.valid().then_some(table)
    }

    pub fn valid(&self) -> bool {
        if !(1..=MAX_COLUMNS).contains(&self.columns.len()) || self.rows.len() > MAX_ROWS {
            return false;
        }
        let mut columns = HashMap::new();
        if self
            .columns
            .iter()
            .any(|col| !col.valid() || columns.insert(&col.id, col.kind).is_some())
        {
            return false;
        }
        let mut rows = HashSet::new();
        self.rows.iter().all(|row| {
            valid_id(&row.id)
                && rows.insert(&row.id)
                && row.cells.iter().all(|(id, value)| {
                    columns
                        .get(id)
                        .is_some_and(|kind| !value.is_empty() && kind.accepts(value))
                })
        })
    }

    pub fn replace_column(&mut self, mut next: Column) -> bool {
        let Some(column) = self.columns.iter_mut().find(|column| column.id == next.id) else {
            return false;
        };
        if column.kind != next.kind {
            let compatible = column.kind.is_text_or_number() && next.kind.is_text_or_number();
            if !self
                .rows
                .iter()
                .filter_map(|row| row.cells.get(&next.id))
                .all(|value| compatible && next.accepts(&next.kind.normalize_input(value)))
            {
                return false;
            }
            if next.kind == Kind::Number {
                for value in self
                    .rows
                    .iter_mut()
                    .filter_map(|row| row.cells.get_mut(&next.id))
                {
                    *value = next.kind.normalize_input(value).into_owned();
                }
            }
        }
        next.summary = column.summary.filter(|_| next.kind.supports_summary());
        *column = next;
        true
    }

    pub fn set_summary(&mut self, id: &str, summary: Option<Summary>) {
        if let Some(column) = self
            .columns
            .iter_mut()
            .find(|column| column.id == id && column.kind.supports_summary())
        {
            column.summary = summary;
        }
    }

    pub fn remove_column(&mut self, id: &str) {
        if self.columns.len() > 1 {
            self.columns.retain(|column| column.id != id);
            for row in &mut self.rows {
                row.cells.remove(id);
            }
        }
    }

    pub fn set_cell(&mut self, row: &str, column: &str, value: String) {
        let Some(col) = self.columns.iter().find(|col| col.id == column) else {
            return;
        };
        let Some(row) = self.rows.iter_mut().find(|item| item.id == row) else {
            return;
        };
        if value.is_empty() {
            row.cells.remove(column);
        } else if col.accepts(&value) {
            row.cells.insert(column.to_owned(), value);
        }
    }

    pub fn append_response(&mut self, form: &Form, row: Row) -> Result<()> {
        ensure!(
            form.valid() && form.table.is_some() && valid_id(&row.id),
            "Invalid response"
        );
        if let Some(existing) = self.rows.iter().find(|existing| existing.id == row.id) {
            ensure!(*existing == row, "Response already exists");
            return Ok(());
        }
        ensure!(self.rows.len() < MAX_ROWS, "Table is full");
        ensure!(!row.cells.is_empty(), "Enter at least one value");
        let fields: HashMap<_, _> = form
            .fields
            .iter()
            .map(|field| (&field.column, field))
            .collect();
        ensure!(
            fields.values().all(|field| !field.required
                || (self.columns.iter().any(|col| col.id == field.column)
                    && row.cells.contains_key(&field.column))),
            "A required field is missing"
        );
        ensure!(
            row.cells.iter().all(|(id, value)| fields.contains_key(id)
                && !value.trim().is_empty()
                && self
                    .columns
                    .iter()
                    .any(|column| column.id == *id && column.accepts(value))),
            "Table fields or options have changed"
        );
        self.rows.push(row);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormAccent {
    #[default]
    Theme,
    Blue,
    Green,
    Purple,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct FormField {
    pub column: String,
    pub label: String,
    pub hint: String,
    pub required: bool,
    pub today: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Form {
    pub table: Option<String>,
    pub description: String,
    pub button: String,
    pub accent: FormAccent,
    pub fields: Vec<FormField>,
}

impl Form {
    pub fn parse(json: &str) -> Option<Self> {
        let form: Self = serde_json::from_str(json).ok()?;
        form.valid().then_some(form)
    }

    pub fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        self.table
            .as_deref()
            .map_or(self.fields.is_empty(), valid_id)
            && (self.button.is_empty() || valid_label(&self.button))
            && self.description.chars().count() <= MAX_CELL
            && self.fields.len() <= MAX_COLUMNS
            && self.fields.iter().all(|field| {
                valid_id(&field.column)
                    && ids.insert(&field.column)
                    && (field.label.is_empty() || valid_label(&field.label))
                    && Kind::Text.accepts(&field.hint)
            })
    }
}
