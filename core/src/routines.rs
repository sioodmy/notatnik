use crate::model::Id;
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: Id,
    pub title: String,
    pub items: Vec<RoutineItem>,
    #[serde(default)]
    pub checks: BTreeMap<NaiveDate, BTreeSet<Id>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineItem {
    pub id: Id,
    pub label: String,
    pub since: NaiveDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_on: Option<NaiveDate>,
}

impl RoutineItem {
    pub fn applies_on(&self, day: NaiveDate) -> bool {
        self.since <= day && self.archived_on.is_none_or(|end| day < end)
    }
}

impl Routine {
    pub fn parse(text: &str) -> Option<Self> {
        let routine: Self = serde_json::from_str(text).ok()?;
        validate(std::slice::from_ref(&routine)).ok()?;
        Some(routine)
    }

    pub fn edited(
        previous: Option<Self>,
        title: String,
        items: Vec<ItemEdit>,
        day: NaiveDate,
    ) -> Result<Self> {
        let id = previous.as_ref().map(|routine| routine.id);
        let mut routines: Vec<_> = previous.into_iter().collect();
        edit(&mut routines, id, title, items, day)?;
        let routine = routines.pop().context("Routine was not created")?;
        validate(std::slice::from_ref(&routine))?;
        Ok(routine)
    }

    pub fn set_checked(&mut self, item_id: Id, day: NaiveDate, checked: bool) -> Result<()> {
        let id = self.id;
        set_check(std::slice::from_mut(self), id, item_id, day, checked)
    }
}

/// A widget belongs to the note as long as its media marker is present.
pub fn is_placed(body: &str, media_id: &str) -> bool {
    let marker = format!("!{{{media_id}}}");
    body.lines().any(|line| line.trim() == marker)
}

#[derive(Deserialize, Serialize)]
pub struct ItemEdit {
    pub id: Option<Id>,
    pub label: String,
}

pub(crate) fn edit(
    routines: &mut Vec<Routine>,
    id: Option<Id>,
    title: String,
    mut items: Vec<ItemEdit>,
    day: NaiveDate,
) -> Result<()> {
    let title = title.trim().to_owned();
    ensure!(
        !title.is_empty() && title.chars().count() <= 100,
        "Invalid routine title"
    );
    if items.is_empty() {
        items.push(ItemEdit {
            id: None,
            label: title.clone(),
        });
    }
    ensure!(items.len() <= 24, "Too many routine items");
    let routine = match id {
        Some(id) => routines
            .iter_mut()
            .find(|r| r.id == id)
            .context("Routine not found")?,
        None => {
            ensure!(routines.len() < 128, "Too many routines");
            routines.push(Routine {
                id: Id::new_v4(),
                title: title.clone(),
                items: Vec::new(),
                checks: BTreeMap::new(),
            });
            routines.last_mut().unwrap()
        }
    };
    let mut existing = std::mem::take(&mut routine.items);
    let mut updated = Vec::new();
    for edit in items {
        let label = edit.label.trim().to_owned();
        ensure!(
            !label.is_empty() && label.chars().count() <= 100,
            "Invalid item label"
        );
        let item = match edit.id {
            Some(id) => {
                let index = existing
                    .iter()
                    .position(|i| i.id == id && i.archived_on.is_none())
                    .context("Routine item not found")?;
                RoutineItem {
                    label,
                    ..existing.remove(index)
                }
            }
            None => RoutineItem {
                id: Id::new_v4(),
                label,
                since: day,
                archived_on: None,
            },
        };
        updated.push(item);
    }
    for mut item in existing {
        if item.archived_on.is_none() {
            item.archived_on = Some(day.max(item.since));
        }
        // Keep a checked item in the history of the day it was removed.
        if item.archived_on == Some(day)
            && routine
                .checks
                .get(&day)
                .is_some_and(|ids| ids.contains(&item.id))
        {
            item.archived_on = day.succ_opt();
        }
        if item.archived_on != Some(item.since) {
            updated.push(item);
        }
    }
    routine.title = title;
    routine.items = updated;
    Ok(())
}

pub(crate) fn validate(routines: &[Routine]) -> Result<()> {
    ensure!(routines.len() <= 128, "Too many routines");
    let mut ids = HashSet::new();
    for routine in routines {
        ensure!(
            ids.insert(routine.id)
                && !routine.title.trim().is_empty()
                && routine.title.chars().count() <= 100
                && routine.items.len() <= 2048,
            "Invalid routine"
        );
        let mut item_ids = HashSet::new();
        let mut active = 0;
        for item in &routine.items {
            active += usize::from(item.archived_on.is_none());
            ensure!(
                item_ids.insert(item.id)
                    && !item.label.trim().is_empty()
                    && item.label.chars().count() <= 100
                    && item.archived_on.is_none_or(|end| end >= item.since),
                "Invalid routine item"
            );
        }
        ensure!((1..=24).contains(&active), "Invalid active item count");
        ensure!(
            routine
                .checks
                .values()
                .all(|checks| !checks.is_empty() && checks.iter().all(|id| item_ids.contains(id))),
            "Invalid routine history"
        );
    }
    Ok(())
}

pub(crate) fn set_check(
    routines: &mut [Routine],
    id: Id,
    item_id: Id,
    day: NaiveDate,
    checked: bool,
) -> Result<()> {
    let routine = routines
        .iter_mut()
        .find(|r| r.id == id)
        .context("Routine not found")?;
    ensure!(
        routine
            .items
            .iter()
            .any(|i| i.id == item_id && i.archived_on.is_none() && i.applies_on(day)),
        "Routine item unavailable on this day"
    );
    if checked {
        routine.checks.entry(day).or_default().insert(item_id);
    } else if let Some(items) = routine.checks.get_mut(&day) {
        items.remove(&item_id);
        if items.is_empty() {
            routine.checks.remove(&day);
        }
    }
    Ok(())
}
