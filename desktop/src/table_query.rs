use crate::{
    note_form::Source,
    rich_doc::{Block, Run},
    *,
};
use gpui_component::{
    button::{Button as MenuButton, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use notatnik_core::{
    note_table::{Column, Kind, Summary, Table},
    note_widgets::match_rank,
    table_query::{Filter, Op, Query, Size as BadgeSize},
};

struct Choice {
    source: Source,
    columns: String,
}

struct Rule {
    filter: Filter,
    fields: [Field; 2],
}

pub struct Setup {
    target: Option<(usize, usize, Query)>,
    choices: Vec<Choice>,
    search: Field,
    cursor: usize,
    searching: bool,
    selection: Option<(usize, Table)>,
    summary: Summary,
    column: String,
    rules: Vec<Rule>,
    prefix: Field,
    suffix: Field,
    size: BadgeSize,
    highlight: bool,
}

fn watched(value: &str, hint: &'static str, w: &mut Window, cx: &mut Cx) -> Field {
    let field = input(value, hint, false, w, cx);
    cx.subscribe(&field, |s, field, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            if let Some(setup) = &mut s.table_query
                && setup.search == field
            {
                setup.cursor = 0;
            }
            cx.notify();
        }
    })
    .detach();
    field
}

impl Rule {
    fn new(filter: Filter, w: &mut Window, cx: &mut Cx) -> Self {
        let fields = [&filter.value, &filter.end].map(|v| watched(v, "", w, cx));
        Self { filter, fields }
    }

    fn value(&self, cx: &Cx) -> Filter {
        let mut f = self.filter.clone();
        if f.kind.is_text_or_number() || f.kind == Kind::Rating {
            [f.value, f.end] = self.fields.each_ref().map(|field| {
                let v = field.read(cx).value();
                if f.kind.supports_summary() {
                    v.trim().replace(',', ".")
                } else {
                    v.to_string()
                }
            });
        }
        if !f.op.needs_value() {
            f.value.clear();
        }
        if f.op != Op::Between {
            f.end.clear();
        }
        f
    }
}

impl Setup {
    fn results(&self, cx: &Cx) -> Vec<usize> {
        let query = self.search.read(cx).value();
        let mut results: Vec<_> = self
            .choices
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let text = format!(
                    "{} {} {}",
                    c.source.table_title, c.source.note_title, c.columns
                );
                Some((match_rank(&text, &query)?, i))
            })
            .collect();
        results.sort_unstable();
        results.into_iter().map(|(_, i)| i).collect()
    }

    fn query(&self, cx: &Cx) -> Option<Query> {
        let (index, _) = self.selection.as_ref()?;
        Some(Query {
            table: self.choices[*index].source.table_id.clone(),
            summary: self.summary,
            column: self.column.clone(),
            filters: self.rules.iter().map(|r| r.value(cx)).collect(),
            prefix: self.prefix.read(cx).value().trim().into(),
            suffix: self.suffix.read(cx).value().trim().into(),
            size: self.size,
            highlight: self.highlight,
        })
    }

    fn choose(&mut self, i: usize) {
        let Some(table) = self.choices[i].source.table() else {
            return;
        };
        if self.selection.as_ref().is_none_or(|(old, _)| *old != i) {
            self.column = table
                .columns
                .iter()
                .find(|c| c.kind.supports_summary())
                .map(|c| c.id.clone())
                .unwrap_or_default();
            self.summary = if self.column.is_empty() {
                Summary::Count
            } else {
                Summary::Sum
            };
            self.rules.clear();
        }
        self.selection = Some((i, table));
        self.searching = false;
    }
}

impl Notebook {
    pub fn saved_query_label(&self, note: &Note, query: &Query) -> String {
        let mut sources = self
            .db
            .notes
            .iter()
            .filter(|n| {
                n.book_id == note.book_id && n.hidden == note.hidden && n.conflict_of.is_none()
            })
            .flat_map(|n| {
                n.media.iter().filter(|m| {
                    m.kind == "table"
                        && m.id == query.table
                        && n.body
                            .lines()
                            .any(|l| rich_doc::media_id_from_line(l) == Some(&m.id))
                })
            });
        let result = sources
            .next()
            .filter(|_| sources.next().is_none())
            .and_then(note_table::read)
            .and_then(|t| query.evaluate(&t));
        self.result_label(query, result)
    }

    fn result_label(&self, q: &Query, result: Option<(String, usize)>) -> String {
        result.map_or_else(
            || self.t("Brak danych", "Unavailable").to_owned(),
            |(v, _)| q.label(&v, &self.db.settings.language),
        )
    }

    pub fn refresh_query_results(&self, cx: &mut Cx) {
        let Some(d) = &self.draft else { return };
        let ed = d.body.read(cx);
        let mut next = HashMap::new();
        if ed.value_ref().contains("@?{") {
            let sources = self.table_sources(cx);
            let mut tables = HashMap::new();
            for (block, item) in ed.doc.blocks.iter().enumerate() {
                let Block::Text { runs, .. } = item else {
                    continue;
                };
                for (run, item) in runs.iter().enumerate() {
                    let Run::Query(q) = item else { continue };
                    let table = tables.entry(&q.table).or_insert_with(|| {
                        sources
                            .iter()
                            .find(|s| s.table_id == q.table)
                            .and_then(Source::table)
                    });
                    next.insert(
                        (block, run),
                        self.result_label(q, table.as_ref().and_then(|t| q.evaluate(t))),
                    );
                }
            }
        }
        d.body.update(cx, |ed, cx| ed.set_query_results(next, cx));
    }

    pub fn open_query(
        &mut self,
        target: Option<(usize, usize, Query)>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.draft.as_ref().is_none_or(|d| d.read_only) || !self.commit_active_table_cell(w, cx)
        {
            return;
        }
        let local_title = self.draft.as_ref().unwrap().title.read(cx).value();
        let choices = self
            .table_sources(cx)
            .into_iter()
            .filter_map(|mut source| {
                let table = source.table()?;
                if source.local {
                    source.note_title = if local_title.trim().is_empty() {
                        self.t("Ta notatka", "This note").into()
                    } else {
                        format!(
                            "{} · {}",
                            self.t("Ta notatka", "This note"),
                            local_title.trim()
                        )
                    };
                } else if source.note_title.trim().is_empty() {
                    source.note_title = self.t("Bez tytułu", "Untitled").into();
                }
                let columns = table
                    .columns
                    .iter()
                    .map(|c| c.title.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ");
                Some(Choice { source, columns })
            })
            .collect();
        let q = target.as_ref().map(|(_, _, q)| q);
        let mut setup = Setup {
            choices,
            cursor: 0,
            searching: false,
            selection: None,
            target: target.clone(),
            search: watched(
                "",
                self.t(
                    "Szukaj tabel, notatek lub kolumn…",
                    "Search tables, notes or columns…",
                ),
                w,
                cx,
            ),
            summary: Summary::Count,
            column: String::new(),
            rules: vec![],
            prefix: watched(
                q.map_or("", |q| &q.prefix),
                self.t("Opis (opcjonalnie)", "Label (optional)"),
                w,
                cx,
            ),
            suffix: watched(
                q.map_or("", |q| &q.suffix),
                self.t("np. zł", "e.g. USD"),
                w,
                cx,
            ),
            size: q.map_or(BadgeSize::Normal, |q| q.size),
            highlight: q.is_none_or(|q| q.highlight),
        };
        if let Some(q) = q
            && let Some(i) = setup
                .choices
                .iter()
                .position(|c| c.source.table_id == q.table)
        {
            setup.choose(i);
            setup.column = q.column.clone();
            setup.summary = q.summary;
            setup.rules = q
                .filters
                .iter()
                .cloned()
                .map(|f| Rule::new(f, w, cx))
                .collect();
        }
        self.show(Panel::TableQuery, w, cx);
        self.table_query = Some(setup);
        cx.notify();
    }

    fn search_tables(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(setup) = &mut self.table_query {
            setup.searching = true;
            setup.cursor = 0;
            setup.search.update(cx, |field, cx| {
                field.set_value("", w, cx);
                field.focus(w, cx);
            });
        }
    }

    fn confirm_query(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(setup) = &self.table_query else {
            return;
        };
        let Some(q) = setup.query(cx) else { return };
        let current = self
            .table_sources(cx)
            .into_iter()
            .find(|s| s.table_id == q.table);
        let Some(table) = current.as_ref().and_then(Source::table) else {
            // The source may have been deleted remotely while the dialog was open.
            self.open_query(setup.target.clone(), w, cx);
            return;
        };
        if setup
            .selection
            .as_ref()
            .is_none_or(|(_, previous)| previous != &table)
        {
            if let Some((_, previous)) =
                self.table_query.as_mut().and_then(|p| p.selection.as_mut())
            {
                *previous = table;
            }
            cx.notify();
            return;
        }
        if q.evaluate(&table).is_none() {
            return;
        }
        let target = setup.target.clone();
        self.dismiss(w, cx);
        if let Some(d) = &self.draft {
            d.body.update(cx, |ed, cx| ed.apply_query(target, q, w, cx));
        }
    }

    pub fn query_key(&mut self, key: &str, ctrl: bool, w: &mut Window, cx: &mut Cx) -> bool {
        let Some(setup) = &mut self.table_query else {
            return false;
        };
        if ctrl && key == "k" {
            self.search_tables(w, cx);
        } else if setup.searching {
            let results = setup.results(cx);
            let count = results.len().max(1);
            match key {
                "escape" => {
                    setup.searching = false;
                    self.focus.focus(w, cx);
                }
                "up" => setup.cursor = (setup.cursor + count - 1) % count,
                "down" => setup.cursor = (setup.cursor + 1) % count,
                "enter" => {
                    if let Some(i) = results.get(setup.cursor) {
                        setup.choose(*i);
                        self.focus.focus(w, cx);
                    }
                }
                _ => return false,
            }
        } else if key == "enter" && setup.selection.is_some() && ctrl {
            self.confirm_query(w, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub fn query_badge(&self, q: &Query, label: String) -> Div {
        let c = self.colors();
        div()
            .min_w_0()
            .truncate()
            .font_family(NOTE_FONT)
            .font_weight(FontWeight::BOLD)
            .text_size(px(q.size.pixels()))
            .line_height(px(q.size.pixels() + 7.))
            .when(q.highlight, |b| {
                b.px_2().rounded(px(7.)).bg(c.peach).text_color(c.red)
            })
            .child(label)
    }

    pub fn query_dialog(&self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let Some(setup) = &self.table_query else {
            return div().into_any_element();
        };
        let c = self.colors();
        let title = if setup.searching {
            self.t("Wszystkie tabele", "All tables")
        } else {
            self.t("Dane z tabeli", "Table data")
        };
        let header = row()
            .gap_3()
            .child(
                row()
                    .size(px(38.))
                    .justify_center()
                    .rounded(px(12.))
                    .bg(c.peach)
                    .text_color(c.red)
                    .child(icon(I::Table)),
            )
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(21.))
                    .child(title),
            )
            .child(
                btn(cx, "query-close", icon(I::X), |s, w, cx| s.dismiss(w, cx)).text_color(c.dim),
            );
        let content = if !setup.searching
            && let Some((i, table)) = &setup.selection
        {
            self.query_controls(setup, &setup.choices[*i].source, table, w, cx)
        } else {
            self.query_sources(setup, cx)
        };
        col()
            .id("table-query")
            .w(px(578.))
            .max_w(w.viewport_size().width - px(32.))
            .my_auto()
            .max_h(w.viewport_size().height - px(32.))
            .overflow_y_scroll()
            .p_5()
            .gap_4()
            .bg(c.paper)
            .rounded(px(22.))
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(content)
            .into_any_element()
    }

    fn query_sources(&self, setup: &Setup, cx: &Cx) -> Div {
        let c = self.colors();
        let mut list = col().gap_1();
        if setup.choices.is_empty() {
            return list.child(self.caption(self.t(
                "W tym notatniku nie ma jeszcze tabel.",
                "There are no tables in this notebook yet.",
            )));
        }
        let results = if setup.searching {
            list = list.child(Input::new(&setup.search).w_full());
            setup.results(cx)
        } else {
            if setup.target.is_some() {
                list = list.child(self.caption(self.t(
                    "Tabela jest niedostępna. Wybierz inną.",
                    "The source is unavailable. Choose another table.",
                )));
            }
            list = list.child(self.caption(self.t("Z której tabeli?", "Which table?")));
            (0..setup.choices.len().min(4)).collect()
        };
        if results.is_empty() {
            list = list.child(self.caption(self.t("Brak pasujących tabel", "No matching tables")));
        }
        let start = setup.cursor / 6 * 6;
        for (n, &i) in results
            .iter()
            .enumerate()
            .skip(if setup.searching { start } else { 0 })
            .take(6)
        {
            let item = &setup.choices[i];
            let src = &item.source;
            let info = col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    row()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(src.table_title.clone()),
                        )
                        .child(self.caption(div().truncate().child(src.note_title.clone()))),
                )
                .child(self.caption(div().truncate().child(item.columns.clone())));
            list = list.child(
                btn_plain(cx, ("query-source", i), info, move |s, w, cx| {
                    if let Some(setup) = &mut s.table_query {
                        setup.choose(i);
                        s.focus.focus(w, cx);
                    }
                })
                .h(px(58.))
                .justify_start()
                .gap_2()
                .child(icon(I::ChevronRight).size(px(15.)).text_color(c.dim))
                .when(setup.searching && setup.cursor == n, |b| b.bg(c.peach))
                .hover(|b| b.bg(c.wash)),
            );
        }
        if !setup.searching {
            list = list.child(
                btn(
                    cx,
                    "find-tables",
                    ui::label(
                        I::Search,
                        self.t("Szukaj w całym notatniku", "Search entire notebook"),
                    ),
                    Self::search_tables,
                )
                .justify_between()
                .h(px(40.))
                .bg(c.wash)
                .child(self.caption("Ctrl K")),
            );
        } else if results.len() > 6 {
            let count = results.len();
            list = list.child(
                row()
                    .justify_between()
                    .child(btn(
                        cx,
                        "prev-tables",
                        icon(I::ChevronLeft),
                        move |s, _, _| {
                            if let Some(p) = &mut s.table_query {
                                p.cursor = if start == 0 {
                                    (count - 1) / 6 * 6
                                } else {
                                    start - 6
                                };
                            }
                        },
                    ))
                    .child(self.caption(format!(
                        "{}–{} / {}",
                        start + 1,
                        (start + 6).min(count),
                        count
                    )))
                    .child(btn(
                        cx,
                        "next-tables",
                        icon(I::ChevronRight),
                        move |s, _, _| {
                            if let Some(p) = &mut s.table_query {
                                p.cursor = if start + 6 >= count { 0 } else { start + 6 };
                            }
                        },
                    )),
            );
        }
        list
    }
    fn query_controls(
        &self,
        setup: &Setup,
        source: &Source,
        table: &Table,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let c = self.colors();
        let query = setup.query(cx).unwrap();
        let result = query.evaluate(table);
        let mut content = col().gap_3().child(
            btn_plain(
                cx,
                "query-change-source",
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(source.table_title.clone()),
                Self::search_tables,
            )
            .h(px(38.))
            .bg(c.wash)
            .justify_start()
            .gap_2()
            .child(self.caption(div().truncate().child(source.note_title.clone())))
            .child(div().flex_1())
            .child(icon(I::ChevronDown).size(px(15.))),
        );
        let columns: Vec<_> = table
            .columns
            .iter()
            .filter(|c| c.kind.supports_summary())
            .collect();
        let summaries = Summary::ALL
            .into_iter()
            .filter(|s| *s == Summary::Count || !columns.is_empty())
            .map(|s| {
                (
                    s,
                    if s == Summary::Count {
                        self.t("Liczba wierszy", "Row count")
                    } else {
                        self.summary_label(s, false)
                    }
                    .to_owned(),
                )
            })
            .collect();
        let mut calculation = row().gap_2().child(menu(
            "query-summary",
            Some(setup.summary),
            summaries,
            "",
            |p, s, _, _| p.summary = s,
            cx,
        ));
        if setup.summary != Summary::Count {
            calculation = calculation.child(menu(
                "query-column",
                Some(setup.column.clone()),
                columns
                    .into_iter()
                    .map(|c| (c.id.clone(), c.title.clone()))
                    .collect(),
                self.t("Wybierz kolumnę", "Choose column"),
                |p, id, _, _| p.column = id,
                cx,
            ));
        }
        content = content.child(calculation);
        for (i, rule) in setup.rules.iter().enumerate() {
            let f = &rule.filter;
            let col = table
                .columns
                .iter()
                .find(|c| c.id == f.column && c.kind == f.kind);
            let mut line = row().gap_2().child(
                div().flex_1().min_w_0().child(
                    row()
                        .gap_2()
                        .child(
                            icon(note_table::kind_icon(f.kind))
                                .size(px(15.))
                                .text_color(c.dim),
                        )
                        .child(div().truncate().child(col.map_or_else(
                            || self.t("Brak kolumny", "Missing column").to_owned(),
                            |c| c.title.clone(),
                        ))),
                ),
            );
            let operators = Op::choices(f.kind)
                .iter()
                .map(|&op| {
                    let name = match op {
                        Op::Is => self.t("to", "is"),
                        Op::IsNot => self.t("to nie", "is not"),
                        Op::Contains => self.t("zawiera", "contains"),
                        Op::From => self.t("od", "from"),
                        Op::Until => self.t("do", "through"),
                        Op::Between => self.t("od … do …", "between"),
                        Op::Empty if f.kind == Kind::Checkbox => {
                            self.t("niezaznaczone", "unchecked")
                        }
                        Op::Filled if f.kind == Kind::Checkbox => self.t("zaznaczone", "checked"),
                        Op::Empty => self.t("puste", "empty"),
                        Op::Filled => self.t("niepuste", "not empty"),
                    };
                    (op, name.to_owned())
                })
                .collect();
            line = line.child(menu(
                ("query-op", i),
                Some(f.op),
                operators,
                "",
                move |p, op, _, _| p.rules[i].filter.op = op,
                cx,
            ));
            let mut values = row().gap_2();
            let between = f.op == Op::Between;
            if let Some(column) = col
                && f.op.needs_value()
            {
                for j in 0..=usize::from(between) {
                    let control = self.query_input(i, j, column, rule, w, cx);
                    if between {
                        if j == 1 {
                            values = values.child(self.caption(self.t("do", "to")));
                        }
                        values = values.child(control);
                    } else {
                        line = line.child(control);
                    }
                }
            }
            line = line.child(
                tip_btn(
                    cx,
                    ("remove-query-filter", i),
                    icon(I::X).size(px(15.)),
                    self.t("Usuń warunek", "Remove filter"),
                    move |s, _, _| {
                        if let Some(p) = &mut s.table_query {
                            p.rules.remove(i);
                        }
                    },
                )
                .text_color(c.dim)
                .px_1(),
            );
            content = content.child(col_rule(line, values, between, c));
        }
        if setup.rules.len() < 8 {
            let options = table
                .columns
                .iter()
                .map(|col| ((col.id.clone(), col.kind), col.title.clone()))
                .collect();
            content = content.child(
                row()
                    .child(menu(
                        "query-add",
                        None,
                        options,
                        self.t("+  Dodaj warunek", "+  Add filter"),
                        |p, (column, kind), w, cx| {
                            p.rules.push(Rule::new(
                                Filter {
                                    column,
                                    kind,
                                    op: Op::choices(kind)[0],
                                    value: String::new(),
                                    end: String::new(),
                                },
                                w,
                                cx,
                            ));
                        },
                        cx,
                    ))
                    .max_w(px(182.)),
            );
        }
        let mut appearance = row()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&setup.prefix).w_full()),
            )
            .child(div().w(px(90.)).child(Input::new(&setup.suffix).w_full()));
        let mut sizes = row().rounded(px(9.)).p_1().bg(c.wash);
        for (i, size) in [BadgeSize::Small, BadgeSize::Normal, BadgeSize::Large]
            .into_iter()
            .enumerate()
        {
            sizes = sizes.child(
                btn_plain(
                    cx,
                    ("query-size", i),
                    div().text_size(px(size.pixels())).child("A"),
                    move |s, _, _| {
                        if let Some(p) = &mut s.table_query {
                            p.size = size;
                        }
                    },
                )
                .size(px(31.))
                .px_0()
                .when(size == setup.size, |b| {
                    b.bg(c.paper).shadow_sm().text_color(c.red)
                }),
            );
        }
        appearance = appearance.child(sizes).child(
            tip_btn(
                cx,
                "query-accent",
                icon(I::Highlighter),
                self.t("Wyróżnienie", "Highlight"),
                |s, _, _| {
                    if let Some(p) = &mut s.table_query {
                        p.highlight = !p.highlight;
                    }
                },
            )
            .when(query.highlight, |b| b.bg(c.peach).text_color(c.red)),
        );
        let mut footer = row().gap_3().justify_between();
        if let Some((value, count)) = result {
            let action = if setup.target.is_some() {
                self.t("Zapisz", "Save")
            } else {
                self.t("Wstaw", "Insert")
            };
            footer =
                footer
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap_1()
                            .items_start()
                            .child(self.query_badge(
                                &query,
                                query.label(&value, &self.db.settings.language),
                            ))
                            .child(self.caption(format!(
                                "{} · {} / {}",
                                self.t("Wiersze", "Rows"),
                                count,
                                table.rows.len()
                            ))),
                    )
                    .child(
                        btn(cx, "query-confirm", action, Self::confirm_query)
                            .bg(c.red)
                            .text_color(c.paper)
                            .h(px(40.))
                            .px_5(),
                    );
        } else {
            let hint = if !query.valid_shape() {
                self.t(
                    "Skróć opis lub jednostkę do 96 znaków.",
                    "Shorten the label or unit to 96 characters.",
                )
            } else if query.filters.iter().any(|f| {
                f.op.needs_value()
                    && (f.value.is_empty() || (f.op == Op::Between && f.end.is_empty()))
            }) {
                self.t(
                    "Uzupełnij warunek, by zobaczyć wynik.",
                    "Complete the filter to preview the result.",
                )
            } else if query
                .filters
                .iter()
                .any(|f| f.kind == Kind::Date && f.op == Op::Between && f.value > f.end)
            {
                self.t(
                    "Data końcowa nie może być wcześniejsza niż początkowa.",
                    "The end date must be on or after the start date.",
                )
            } else {
                self.t(
                    "Sprawdź kolumnę i wartości warunków.",
                    "Check the column and filter values.",
                )
            };
            footer = footer.child(self.caption(hint));
        }
        content
            .child(
                div()
                    .border_t_1()
                    .border_color(c.line)
                    .pt_3()
                    .child(appearance),
            )
            .child(footer.min_h(px(55.)))
    }

    fn query_input(
        &self,
        i: usize,
        j: usize,
        column: &Column,
        rule: &Rule,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let id = format!("query-{}-{j}", rule.fields[0].entity_id());
        let value = if j == 0 {
            &rule.filter.value
        } else {
            &rule.filter.end
        };
        let change = move |s: &mut Self, value: String, cx: &mut Cx| {
            if let Some(r) = s.table_query.as_mut().and_then(|p| p.rules.get_mut(i)) {
                if j == 0 {
                    r.filter.value = value;
                } else {
                    r.filter.end = value;
                }
                cx.notify();
            }
        };
        let control = match column.kind {
            Kind::Date => self.table_date(
                id,
                value,
                if j == 0 && rule.filter.op == Op::Between {
                    self.t("Od", "From")
                } else {
                    self.t("Data", "Date")
                },
                change,
                w,
                cx,
            ),
            Kind::Select | Kind::Status => {
                self.table_choices(id, column, value, self.t("Wybierz", "Choose"), change, cx)
            }
            _ => Input::new(&rule.fields[j]).w_full().into_any_element(),
        };
        div().flex_1().min_w_0().child(control)
    }
}

fn col_rule(line: Div, values: Div, between: bool, c: Colors) -> Div {
    col()
        .gap_1()
        .p_2()
        .rounded(px(12.))
        .border_1()
        .border_color(c.line)
        .child(line)
        .when(between, |b| b.child(values))
}

fn menu<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    current: Option<T>,
    options: Vec<(T, String)>,
    placeholder: &'static str,
    change: impl Fn(&mut Setup, T, &mut Window, &mut Cx) + 'static,
    cx: &Cx,
) -> Div {
    let label = options
        .iter()
        .find(|(value, _)| Some(value) == current.as_ref())
        .map_or_else(|| placeholder.to_owned(), |(_, s)| s.clone());
    let view = cx.weak_entity();
    let change = std::rc::Rc::new(change);
    div().flex_1().min_w_0().child(
        MenuButton::new(id)
            .ghost()
            .w_full()
            .h(px(35.))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .gap_1()
                    .child(div().truncate().child(label))
                    .child(icon(I::ChevronDown).size(px(14.))),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in &options {
                    let (view, change) = (view.clone(), change.clone());
                    let checked = current.as_ref() == Some(value);
                    let value = value.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                        move |_, w, cx| {
                            let _ = view.update(cx, |s, cx| {
                                if let Some(p) = &mut s.table_query {
                                    change(p, value.clone(), w, cx);
                                    cx.notify();
                                }
                            });
                        },
                    ));
                }
                menu.scrollable(true).max_h(px(320.))
            }),
    )
}
