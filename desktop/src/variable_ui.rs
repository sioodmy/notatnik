use super::*;
use crate::rich_doc::plain_snippet;
use notatnik_core::variables::{self, Change, Chip, NoteSource, Problem, Value as VariableValue};

pub struct History {
    book_id: String,
    names: Vec<String>,
    filter: Option<usize>,
    full: bool,
    months: u32,
    oldest_first: bool,
    page: usize,
    search: Field,
    scroll: ScrollHandle,
}

impl Notebook {
    pub fn refresh_variables(&mut self, cx: &mut Cx) {
        self.refresh_query_results(cx);
        let Some(draft) = &self.draft else { return };
        let original = &draft.original;
        let saved = self.note(&original.id).unwrap_or(original);
        let body = draft.body.read(cx).value_ref();
        let view = if body == saved.body.as_ref()
            || (!variables::may_contain_syntax(body) && !variables::may_contain_syntax(&saved.body))
        {
            self.db
                .variables
                .get(&original.book_id)
                .cloned()
                .unwrap_or_default()
        } else {
            let notes = self
                .db
                .notes
                .iter()
                .filter(|note| note.book_id == original.book_id);
            let latest = notes
                .clone()
                .map(|note| note.modified.max(0) as u64)
                .max()
                .unwrap_or(0);
            let now = variables::next_change_time(
                chrono::Utc::now().timestamp_millis().max(0) as u64,
                latest,
            );
            let times = variables::retime(
                body,
                &[(
                    &saved.body,
                    &saved.variable_times,
                    saved.modified.max(0) as u64,
                )],
                now,
            );
            let mut sources: Vec<_> = notes
                .filter(|note| note.id != original.id)
                .map(|note| NoteSource {
                    id: &note.id,
                    title: &note.title,
                    body: &note.body,
                    modified: note.modified.max(0) as u64,
                    times: &note.variable_times,
                    conflict: note.conflict_of.is_some(),
                })
                .collect();
            let title = draft.title.read(cx).value();
            sources.push(NoteSource {
                id: &original.id,
                title: title.as_ref(),
                body,
                modified: now,
                times: &times,
                conflict: saved.conflict_of.is_some(),
            });
            variables::evaluate(&sources)
        };
        let id = original.id.clone();
        draft
            .body
            .update(cx, |ed, cx| ed.set_variables(id, view, cx));
    }

    pub fn open_variable_history(
        &mut self,
        book_id: String,
        names: Vec<String>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if names.is_empty() {
            return;
        }
        let search = input(
            "",
            self.t("Szukaj w historii…", "Search history…"),
            false,
            w,
            cx,
        );
        cx.subscribe_in(&search, w, |s, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change)
                && let Some(history) = &mut s.variable_history
            {
                history.reset_page();
                cx.notify();
            }
        })
        .detach();
        self.show(Panel::Variables, w, cx);
        self.variable_history = Some(History {
            book_id,
            names,
            filter: None,
            full: false,
            months: 0,
            oldest_first: false,
            page: 0,
            search,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub fn variable_chip(&self, note: &Note, line: usize, chip: &Chip, cx: &Cx) -> Stateful<Div> {
        let c = self.colors();
        let names = chip.history_names().to_vec();
        let book_id = note.book_id.clone();
        let id = (line as u64) << 32 | chip.start as u64;
        if !chip.occurrences.is_empty() {
            let mut expression = row()
                .flex_wrap()
                .gap_x(px(4.))
                .child(icon(I::Brain).size(px(15.)));
            let mut cursor = 0;
            for (range, name) in chip.occurrence_ranges() {
                if cursor < range.start {
                    expression = expression.child(chip.source[cursor..range.start].to_owned());
                }
                let book_id = book_id.clone();
                let name = name.to_owned();
                expression = expression.child(
                    btn_plain(
                        cx,
                        ("variable-occurrence", range.start),
                        chip.source[range.clone()].to_owned(),
                        move |s, w, cx| {
                            cx.stop_propagation();
                            s.open_variable_history(book_id.clone(), vec![name.clone()], w, cx);
                        },
                    )
                    .h(px(26.))
                    .px(px(4.))
                    .hover(|button| button.bg(c.red.opacity(0.19))),
                );
                cursor = range.end;
            }
            if cursor < chip.source.len() {
                expression = expression.child(chip.source[cursor..].to_owned());
            }
            return expression
                .id(("variable-expression", id))
                .bg(c.peach)
                .text_color(c.red)
                .text_size(px(13.))
                .rounded(px(7.))
                .px(px(5.))
                .child(
                    btn_plain(
                        cx,
                        "variable-result",
                        div().font_weight(FontWeight::BOLD).child(chip.label()),
                        move |s, w, cx| {
                            cx.stop_propagation();
                            s.open_variable_history(book_id.clone(), names.clone(), w, cx);
                        },
                    )
                    .h(px(26.))
                    .px(px(4.))
                    .hover(|button| button.bg(c.red.opacity(0.19))),
                );
        }
        let source: String = chip.display_name().chars().take(64).collect();
        let operation = chip.operation_label();
        btn_plain(
            cx,
            ("variable-chip", id),
            row()
                .gap(px(8.))
                .child(icon(I::Brain).size(px(15.)))
                .child(div().max_w(px(225.)).truncate().child(source))
                .when_some(operation, |row, operation| {
                    row.child(
                        div()
                            .rounded(px(5.))
                            .px(px(5.))
                            .py(px(1.))
                            .bg(c.red.opacity(0.14))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(operation),
                    )
                    .child(div().opacity(0.65).child("→"))
                })
                .child(
                    div()
                        .max_w(px(140.))
                        .truncate()
                        .font_weight(FontWeight::BOLD)
                        .child(chip.label()),
                ),
            move |s, w, cx| {
                cx.stop_propagation();
                s.open_variable_history(book_id.clone(), names.clone(), w, cx);
            },
        )
        .bg(c.peach)
        .hover(|b| b.bg(c.red.opacity(0.19)))
        .text_color(c.red)
        .rounded(px(7.))
        .h(px(26.))
        .mx(px(1.))
        .px(px(11.))
        .text_size(px(13.))
    }

    pub fn reveal_variable_note(
        &mut self,
        id: &str,
        line: usize,
        column: usize,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if !self.draft.as_ref().is_some_and(|d| d.original.id == id) {
            let Some(note) = self.note(id).cloned() else {
                return;
            };
            self.edit(note, Some(line + 1), w, cx);
        }
        if let Some(draft) = &self.draft {
            draft
                .body
                .update(cx, |ed, cx| ed.reveal_variable(line, column, cx));
        }
    }

    fn jump_to_variable(
        &mut self,
        id: &str,
        line: usize,
        column: usize,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.dismiss(w, cx);
        if self.draft.as_ref().is_some_and(|d| d.original.id != id) {
            self.variable_jump = Some((id.into(), line, column));
            self.finish(w, cx);
        } else {
            self.reveal_variable_note(id, line, column, w, cx);
        }
    }

    pub fn variable_history_dialog(&self, cx: &Cx) -> Div {
        let Some(history) = &self.variable_history else {
            return col();
        };
        let c = self.colors();
        let view = self
            .draft
            .as_ref()
            .filter(|d| d.original.book_id == history.book_id)
            .map(|d| d.body.read(cx).variables())
            .or_else(|| self.db.variables.get(&history.book_id));
        let color_for = |index| series_color(c, index);
        let all: Vec<_> = history
            .names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let changes = view
                    .and_then(|v| v.history.get(name))
                    .map_or(&[][..], Vec::as_slice);
                (index, name, changes)
            })
            .collect();

        let now = Local::now();
        let cutoff = if history.full && history.months != 0 {
            now.date_naive()
                .checked_sub_months(chrono::Months::new(history.months))
                .and_then(|day| day.and_hms_opt(0, 0, 0))
                .and_then(|day| day.and_local_timezone(Local).earliest())
                .map_or(0, |time| time.timestamp_millis().max(0) as u64)
        } else {
            0
        };
        let now = now.timestamp_millis().max(0) as u64;
        let shown = all
            .iter()
            .filter(|(index, _, _)| history.filter.is_none_or(|filter| filter == *index));
        let query = if history.full {
            history.search.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let mut changes: Vec<_> = shown
            .clone()
            .flat_map(|(index, name, entries)| {
                entries
                    .iter()
                    .filter(move |entry| entry.modified >= cutoff)
                    .map(move |entry| (*index, *name, entry))
            })
            .collect();
        if !query.is_empty() {
            changes.retain(|(_, name, entry)| {
                let date = history_date(entry.modified);
                let iso = chrono::DateTime::from_timestamp_millis(entry.modified as i64)
                    .map(|date| date.with_timezone(&Local).date_naive().to_string())
                    .unwrap_or_default();
                let value = entry.chip.label();
                let previous = entry
                    .previous
                    .as_ref()
                    .map(VariableValue::label)
                    .unwrap_or_default();
                let searchable = format!(
                    "{name} {} {} {} {} {date} {iso} {value} {previous}",
                    entry.title, entry.before, entry.context, entry.after
                )
                .to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| searchable.contains(word))
            });
        }
        changes.sort_by_key(|(_, _, entry)| {
            (entry.modified, &entry.note_id, entry.line, entry.chip.start)
        });
        if !history.full || !history.oldest_first {
            changes.reverse();
        }

        let header = row()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(22.))
                    .child(if history.names.len() == 1 {
                        self.t("Historia zmiennej", "Variable history")
                    } else {
                        self.t("Historia zmiennych", "Variable history")
                    }),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        tip_btn_plain(
                            cx,
                            "history-expand",
                            icon(if history.full {
                                I::Minimize
                            } else {
                                I::Maximize
                            }),
                            if history.full {
                                self.t("Podgląd", "Compact view")
                            } else {
                                self.t("Pełne okno", "Full window")
                            },
                            |s, _, cx| {
                                if let Some(history) = &mut s.variable_history {
                                    history.full = !history.full;
                                    history.reset_page();
                                }
                                cx.notify();
                            },
                        )
                        .size(px(34.))
                        .px_0()
                        .hover(|b| b.bg(c.wash)),
                    )
                    .child(
                        tip_btn_plain(
                            cx,
                            "history-close",
                            icon(I::X),
                            self.t("Zamknij", "Close"),
                            |s, w, cx| s.dismiss(w, cx),
                        )
                        .size(px(34.))
                        .px_0()
                        .hover(|b| b.bg(c.wash)),
                    ),
            );

        let mut legend = row().gap_2().flex_wrap();
        if history.names.len() > 1 {
            legend = legend.child(history_filter(
                cx,
                "history-all",
                self.t("Wszystkie", "All"),
                history.filter.is_none(),
                None,
                c,
            ));
        }
        for (index, name, _) in &all {
            let value = view
                .and_then(|v| v.values.get(*name))
                .map(VariableValue::label);
            let label = row()
                .gap_2()
                .child(
                    div()
                        .size(px(7.))
                        .flex_none()
                        .rounded_full()
                        .bg(color_for(*index)),
                )
                .child(div().max_w(px(175.)).truncate().child((*name).clone()))
                .when_some(value, |r, value| {
                    r.child(
                        div()
                            .max_w(px(110.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                });
            if history.names.len() > 1 {
                legend = legend.child(history_filter(
                    cx,
                    ("history-variable", *index),
                    label,
                    history.filter == Some(*index),
                    Some(*index),
                    c,
                ));
            } else {
                legend = legend.child(label.px(px(9.)).py(px(6.)).bg(c.wash).rounded_full());
            }
        }

        let mut content = col()
            .gap_4()
            .w_full()
            .max_w(px(1040.))
            .mx_auto()
            .child(legend);
        if history.full {
            let periods = [
                (1, self.t("1 mies.", "1M")),
                (3, self.t("3 mies.", "3M")),
                (12, self.t("1 rok", "1Y")),
                (0, self.t("Całość", "All time")),
            ];
            content = content.child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(170.))
                            .gap_2()
                            .child(icon(I::Search).size(px(16.)).text_color(c.dim))
                            .child(Input::new(&history.search).w_full()),
                    )
                    .child(
                        btn_plain(
                            cx,
                            "history-sort",
                            row()
                                .gap_2()
                                .child(
                                    icon(if history.oldest_first {
                                        I::ArrowUp
                                    } else {
                                        I::ArrowDown
                                    })
                                    .size(px(15.)),
                                )
                                .child(if history.oldest_first {
                                    self.t("Najstarsze", "Oldest")
                                } else {
                                    self.t("Najnowsze", "Newest")
                                }),
                            |s, _, cx| {
                                if let Some(history) = &mut s.variable_history {
                                    history.oldest_first = !history.oldest_first;
                                    history.reset_page();
                                }
                                cx.notify();
                            },
                        )
                        .bg(c.wash)
                        .hover(|b| b.bg(c.peach)),
                    )
                    .child(row().gap_1().p_1().rounded_lg().bg(c.wash).children(
                        periods.into_iter().map(|(months, label)| {
                            btn_plain(
                                cx,
                                ("history-period", months as usize),
                                label,
                                move |s, _, cx| {
                                    if let Some(history) = &mut s.variable_history {
                                        history.months = months;
                                        history.reset_page();
                                    }
                                    cx.notify();
                                },
                            )
                            .when(months == history.months, |b| {
                                b.bg(c.paper).text_color(c.red)
                            })
                            .hover(|b| b.text_color(c.red))
                        }),
                    )),
            );
            let series: Vec<_> = shown
                .map(|(index, name, entries)| (*index, (*name).clone(), *entries))
                .collect();
            if let Some(chart) = history_chart(&series, cutoff, now, c, cx) {
                content = content.child(chart);
            }
        }

        const PAGE_SIZE: usize = 40;
        let total = changes.len();
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        let page = history.page.min(pages - 1);
        let limit = if history.full { PAGE_SIZE } else { 6 };
        let rows = changes.iter().skip(page * PAGE_SIZE).take(limit);
        let mut table = col()
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .overflow_hidden();
        for (index, (series, name, change)) in rows.enumerate() {
            table = table.child(self.variable_history_row(
                index,
                name,
                change,
                color_for(*series),
                history.names.len() > 1,
                cx,
            ));
        }
        if total == 0 {
            content = content.child(div().py_4().text_color(c.dim).child(
                if query.is_empty() && cutoff == 0 {
                    self.t("Nie ma jeszcze zmian", "No changes yet")
                } else {
                    self.t("Brak wyników", "No results")
                },
            ));
        } else {
            content = content.child(table);
        }
        if history.full && pages > 1 {
            content = content.child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(
                        tip_btn_plain(
                            cx,
                            "history-prev",
                            icon(I::ChevronLeft),
                            self.t("Poprzednia strona", "Previous page"),
                            move |s, _, cx| {
                                if let Some(history) = &mut s.variable_history {
                                    history.page = page.saturating_sub(1);
                                    history.scroll.set_offset(point(px(0.), px(0.)));
                                }
                                cx.notify();
                            },
                        )
                        .when(page == 0, |b| b.opacity(0.35)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.dim)
                            .child(format!("{} / {pages}", page + 1)),
                    )
                    .child(
                        tip_btn_plain(
                            cx,
                            "history-next",
                            icon(I::ChevronRight),
                            self.t("Następna strona", "Next page"),
                            move |s, _, cx| {
                                if let Some(history) = &mut s.variable_history {
                                    history.page = (page + 1).min(pages - 1);
                                    history.scroll.set_offset(point(px(0.), px(0.)));
                                }
                                cx.notify();
                            },
                        )
                        .when(page + 1 == pages, |b| b.opacity(0.35)),
                    ),
            );
        }
        let has_numbers = all.iter().any(|(_, _, entries)| {
            entries
                .iter()
                .any(|entry| matches!(entry.chip.value, Some(VariableValue::Number(_))))
        });
        if !history.full && (total > limit || has_numbers) {
            content = content.child(
                btn_plain(
                    cx,
                    "history-show-all",
                    if has_numbers {
                        self.t("Wykres i cała historia", "Chart and full history")
                    } else {
                        self.t("Pokaż całą historię", "View full history")
                    },
                    |s, _, cx| {
                        if let Some(history) = &mut s.variable_history {
                            history.full = true;
                            history.reset_page();
                        }
                        cx.notify();
                    },
                )
                .bg(c.wash)
                .text_color(c.red)
                .hover(|b| b.bg(c.peach)),
            );
        }

        col()
            .bg(c.paper)
            .text_color(c.ink)
            .occlude()
            .when(history.full, |d| d.size_full())
            .when(!history.full, |d| {
                d.rounded(px(18.))
                    .border_1()
                    .border_color(c.line)
                    .shadow_xl()
                    .w(px(560.))
                    .max_w(relative(0.95))
                    .max_h(relative(0.90))
            })
            .child(
                header
                    .flex_none()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(c.line),
            )
            .child(
                div()
                    .id("variable-history-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&history.scroll)
                    .px_5()
                    .py_4()
                    .child(content),
            )
    }

    fn variable_history_row(
        &self,
        index: usize,
        name: &str,
        change: &Change,
        color: Rgba,
        grouped: bool,
        cx: &Cx,
    ) -> Stateful<Div> {
        let c = self.colors();
        let result = match change.chip.problem {
            Some(Problem::Undefined) => self.t("Brak wartości", "No value yet").into(),
            Some(Problem::NumberRequired) => self
                .t("Ta operacja wymaga liczb", "This operation needs numbers")
                .into(),
            Some(Problem::DivisionByZero) => {
                self.t("Dzielenie przez zero", "Division by zero").into()
            }
            Some(Problem::Overflow) => self.t("Wynik poza zakresem", "Result out of range").into(),
            None => {
                let after = change.chip.label();
                match &change.previous {
                    Some(previous) => format!("{} → {after}", previous.label()),
                    None => after,
                }
            }
        };
        let title = if change.title.is_empty() {
            self.t("Bez tytułu", "Untitled")
        } else {
            &change.title
        };
        let note_line = format!("{title} · {}", change.line + 1);
        let before = plain_snippet(&change.before, &self.db.settings.language, false);
        let after = plain_snippet(&change.after, &self.db.settings.language, false);
        let context = format!("{before}{}{after}", change.context);
        let (id, line, column) = (change.note_id.clone(), change.line, change.chip.start);
        div()
            .id(("variable-history-entry", index))
            .px_3()
            .py_2()
            .when(index > 0, |d| d.border_t_1().border_color(c.line))
            .hover(|d| d.bg(c.wash))
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, w, cx| s.jump_to_variable(&id, line, column, w, cx)))
            .child(
                row()
                    .gap_3()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .when(grouped, |r| {
                                        r.child(
                                            div().size(px(6.)).flex_none().rounded_full().bg(color),
                                        )
                                        .child(
                                            div()
                                                .max_w(px(135.))
                                                .truncate()
                                                .text_sm()
                                                .text_color(color)
                                                .child(name.to_owned()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(result),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(c.dim)
                                    .child(note_line),
                            )
                            .child(div().truncate().text_xs().text_color(c.dim).child(context)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(c.dim)
                            .child(history_date(change.modified)),
                    )
                    .child(icon(I::ChevronRight).size(px(13.)).text_color(c.dim)),
            )
    }
}

impl History {
    fn reset_page(&mut self) {
        self.page = 0;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

fn history_filter(
    cx: &Cx,
    id: impl Into<ElementId>,
    label: impl IntoElement,
    active: bool,
    filter: Option<usize>,
    c: Colors,
) -> Stateful<Div> {
    btn_plain(cx, id, label, move |s, _, cx| {
        if let Some(history) = &mut s.variable_history {
            history.filter = if history.filter == filter {
                None
            } else {
                filter
            };
            history.reset_page();
        }
        cx.notify();
    })
    .rounded_full()
    .bg(if active { c.peach } else { c.wash })
    .hover(|b| b.bg(c.peach))
}

fn history_date(timestamp: u64) -> String {
    chrono::DateTime::from_timestamp_millis(timestamp as i64)
        .map(|date| {
            date.with_timezone(&Local)
                .format("%d.%m.%Y · %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn series_color(c: Colors, index: usize) -> Rgba {
    let light = [0x4470db, 0x008773, 0xb65c19, 0x9b54b8, 0xc54373, 0x486573];
    let dark = [0x91adff, 0x54d9ba, 0xffb471, 0xe9a5ff, 0xff87a8, 0xa2c8d8];
    if index == 0 {
        c.red
    } else {
        rgb(if c.paper.r < 0.2 {
            dark[index % dark.len()]
        } else {
            light[index % light.len()]
        })
    }
}

struct ChartSeries {
    name: String,
    color: Rgba,
    points: Vec<(u64, Option<f64>)>,
    segments: Vec<Vec<(u64, f64)>>,
}

fn history_chart(
    series: &[(usize, String, &[Change])],
    cutoff: u64,
    now: u64,
    c: Colors,
    cx: &Cx,
) -> Option<Div> {
    let first = series
        .iter()
        .flat_map(|(_, _, entries)| entries.iter())
        .filter(|entry| matches!(entry.chip.value, Some(VariableValue::Number(_))))
        .map(|entry| entry.modified)
        .min()?;
    let last = series
        .iter()
        .filter_map(|(_, _, entries)| entries.last())
        .map(|entry| entry.modified)
        .max()?;
    let end = if cutoff == 0 { last } else { now.max(last) };
    let start = if cutoff == 0 {
        first.min(end.saturating_sub(60_000))
    } else {
        cutoff
    };
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let lines: Vec<_> = series
        .iter()
        .filter_map(|(index, name, entries)| {
            let mut points = Vec::new();
            let boundary = entries.partition_point(|entry| entry.modified < start);
            let sample = |entry: &Change| match &entry.chip.value {
                Some(VariableValue::Number(n)) => Some(*n),
                _ => None,
            };
            let prior = entries[..boundary]
                .iter()
                .rev()
                .find(|entry| entry.chip.problem.is_none());
            if let Some(value) = prior.and_then(sample) {
                points.push((start, Some(value)));
            }
            points.extend(
                entries[boundary..]
                    .iter()
                    .filter(|entry| entry.chip.problem.is_none())
                    .map(|entry| (entry.modified, sample(entry))),
            );
            if let Some(&(time, Some(value))) = points.last()
                && time < end
            {
                points.push((end, Some(value)));
            }
            for (_, value) in &points {
                if let Some(value) = value {
                    low = low.min(*value);
                    high = high.max(*value);
                }
            }
            points
                .iter()
                .any(|(_, value)| value.is_some())
                .then(|| ChartSeries {
                    name: name.clone(),
                    color: series_color(c, *index),
                    segments: chart_segments(&points),
                    points,
                })
        })
        .collect();
    if lines.is_empty() {
        return None;
    }

    let axis_format = if end.saturating_sub(start) < 86_400_000 {
        "%d.%m. · %H:%M"
    } else {
        "%d.%m.%Y"
    };
    let date = |time| {
        chrono::DateTime::from_timestamp_millis(time as i64)
            .map(|time| time.with_timezone(&Local).format(axis_format).to_string())
            .unwrap_or_default()
    };
    let font = Font {
        family: "Inter Display".into(),
        ..Default::default()
    };
    let chart = canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            let left = bounds.left() + px(12.);
            let width = (bounds.size.width - px(84.)).max(px(1.));
            let top = bounds.top() + px(28.);
            let height = bounds.size.height - px(42.);
            let bottom = top + height;
            let duration = end.saturating_sub(start).max(1);
            // Normalize first so subtracting large positive and negative values stays finite.
            let scale = high.abs().max(low.abs()).max(f64::MIN_POSITIVE);
            let min = low / scale;
            let span = high / scale - min;
            let x = |time: u64| {
                left + width * (time.saturating_sub(start) as f64 / duration as f64) as f32
            };
            let y = |value: f64| {
                top + height
                    * if span == 0. {
                        0.5
                    } else {
                        (1. - (value / scale - min) / span) as f32
                    }
            };
            let draw_label = |text: String, origin, color: Rgba, w: &mut Window, cx: &mut App| {
                let text: SharedString = text.into();
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: color.into(),
                    ..Default::default()
                };
                let label = w.text_system().shape_line(text, px(11.), &[run], None);
                let _ = label.paint(origin, px(14.), TextAlign::Left, None, w, cx);
            };
            for i in 0..=3 {
                let fraction = i as f32 / 3.;
                let level = top + height * fraction;
                w.paint_quad(fill(
                    Bounds::new(point(left, level), size(width, px(1.))),
                    c.line,
                ));
                if span != 0. || i == 0 {
                    let value = if span == 0. {
                        high
                    } else {
                        (high / scale - span * fraction as f64).clamp(min, high / scale) * scale
                    };
                    draw_label(
                        VariableValue::Number(value).label(),
                        point(
                            left + width + px(6.),
                            (if span == 0. { y(value) } else { level }) - px(7.),
                        ),
                        c.dim,
                        w,
                        cx,
                    );
                }
            }

            for line in &lines {
                for segment in &line.segments {
                    let points: Vec<_> = segment
                        .iter()
                        .map(|&(time, value)| point(x(time), y(value)))
                        .collect();
                    let first = points[0];
                    let last = points[points.len() - 1];
                    if points.len() == 1 {
                        w.paint_quad(PaintQuad {
                            corner_radii: Corners::all(px(3.)),
                            ..fill(
                                Bounds::new(first - point(px(3.), px(3.)), size(px(6.), px(6.))),
                                line.color,
                            )
                        });
                        continue;
                    }
                    let mut area = PathBuilder::fill();
                    let mut stroke = PathBuilder::stroke(px(2.));
                    area.move_to(point(first.x, bottom));
                    area.line_to(first);
                    stroke.move_to(first);
                    for &p in &points[1..] {
                        area.line_to(p);
                        stroke.line_to(p);
                    }
                    area.line_to(point(last.x, bottom));
                    area.close();
                    if let Ok(path) = area.build() {
                        w.paint_path(
                            path,
                            linear_gradient(
                                180.,
                                linear_color_stop(line.color.opacity(0.19), 0.),
                                linear_color_stop(line.color.opacity(0.02), 1.),
                            ),
                        );
                    }
                    if let Ok(path) = stroke.build() {
                        w.paint_path(path, line.color);
                    }
                }
            }

            let mouse = w.mouse_position();
            if mouse.x >= left && mouse.x <= left + width && mouse.y >= top && mouse.y <= bottom {
                let fraction = f32::from((mouse.x - left) / width) as f64;
                let time = start.saturating_add((fraction * duration as f64) as u64);
                w.paint_quad(fill(
                    Bounds::new(point(mouse.x, top), size(px(1.), height)),
                    c.dim.opacity(0.60),
                ));
                let mut values = Vec::new();
                for line in &lines {
                    let i = line.points.partition_point(|(stamp, _)| *stamp <= time);
                    if let Some(value) = i.checked_sub(1).and_then(|i| line.points[i].1) {
                        let origin = point(mouse.x - px(3.), y(value) - px(3.));
                        w.paint_quad(PaintQuad {
                            corner_radii: Corners::all(px(3.)),
                            ..fill(Bounds::new(origin, size(px(6.), px(6.))), line.color)
                        });
                        values.push(format!(
                            "{}  {}",
                            line.name,
                            VariableValue::Number(value).label()
                        ));
                    }
                }
                let mut label = history_date(time);
                if !values.is_empty() {
                    label.push_str("    ·    ");
                    label.push_str(&values.join("    ·    "));
                }
                draw_label(label, point(left, bounds.top() + px(6.)), c.ink, w, cx);
            }
        },
    )
    .w_full()
    .h(px(230.));
    Some(
        col()
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .overflow_hidden()
            .child(
                div()
                    .id("variable-chart")
                    .w_full()
                    .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
                    .on_mouse_exit(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(chart),
            )
            .child(
                row()
                    .justify_between()
                    .px_3()
                    .pb_2()
                    .text_xs()
                    .text_color(c.dim)
                    .child(date(start))
                    .child(date(end)),
            ),
    )
}

fn chart_segments(points: &[(u64, Option<f64>)]) -> Vec<Vec<(u64, f64)>> {
    let mut segments = Vec::new();
    let mut segment = Vec::new();
    for &(time, value) in points {
        if let Some(&(previous_time, previous)) = segment.last()
            && previous_time != time
        {
            segment.push((time, previous));
        }
        if let Some(value) = value {
            if segment.last() != Some(&(time, value)) {
                segment.push((time, value));
            }
        } else if !segment.is_empty() {
            segments.push(std::mem::take(&mut segment));
        }
    }
    if !segment.is_empty() {
        segments.push(segment);
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::chart_segments;

    #[test]
    fn chart_holds_values_until_the_next_change_and_leaves_text_as_a_gap() {
        assert_eq!(
            chart_segments(&[
                (1, Some(4.)),
                (2, Some(8.)),
                (4, None),
                (6, Some(3.)),
                (7, Some(3.))
            ]),
            [
                vec![(1, 4.), (2, 4.), (2, 8.), (4, 8.)],
                vec![(6, 3.), (7, 3.)]
            ],
        );
    }
}
