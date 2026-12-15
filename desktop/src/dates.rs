use super::*;
use crate::rich_doc::{DateEditTarget, DateTag, Run, parse_inline_runs};
use chrono::{Days, Months, Weekday};

const MONTHS_PL_GENITIVE: [&str; 12] = [
    "stycznia",
    "lutego",
    "marca",
    "kwietnia",
    "maja",
    "czerwca",
    "lipca",
    "sierpnia",
    "września",
    "października",
    "listopada",
    "grudnia",
];

const REPEAT_PRESETS: [Option<(u32, char)>; 6] = [
    None,
    Some((1, 'd')),
    Some((3, 'd')),
    Some((1, 'w')),
    Some((2, 'w')),
    Some((1, 'm')),
];

pub struct Picker {
    pub target: DateEditTarget,
    pub day: NaiveDate,
    pub month: NaiveDate,
    count: u32,
    unit: char,
    repeat: bool,
    existing: bool,
    pub show_repeat: bool,
}

impl Default for Picker {
    fn default() -> Self {
        let day = Local::now().date_naive();
        Self {
            target: DateEditTarget::InsertAtCursor,
            day,
            month: day,
            count: 1,
            unit: 'd',
            repeat: false,
            existing: false,
            show_repeat: false,
        }
    }
}

impl Picker {
    pub fn for_target(target: DateEditTarget, tag: Option<&DateTag>) -> Self {
        let mut p = Self {
            existing: matches!(target, DateEditTarget::Existing { .. }),
            target,
            ..Default::default()
        };
        if let Some(tag) = tag
            && let Ok(date) = tag.date.parse::<NaiveDate>()
        {
            p.day = date;
            p.month = date;
            if let Some((every, unit)) = tag.repeat {
                p.repeat = true;
                p.count = every.clamp(1, 365);
                p.unit = unit;
            }
        }
        p
    }

    pub fn for_card(tag: Option<&DateTag>) -> Self {
        let mut picker = Self::for_target(DateEditTarget::InsertAtCursor, tag);
        picker.existing = tag.is_some();
        picker
    }

    pub fn date_tag(&self) -> DateTag {
        DateTag {
            date: self.day.to_string(),
            repeat: self.repeat.then_some((self.count, self.unit)),
        }
    }

    #[cfg(test)]
    pub fn tag(&self) -> String {
        self.date_tag().to_markdown()
    }

    fn next(&self, index: u32) -> Option<NaiveDate> {
        // Calculate from the original day, not the previous (possibly clipped) occurrence.
        let step = self.count * index;
        match self.unit {
            'm' => self.day.checked_add_months(Months::new(step)),
            'w' => self.day.checked_add_days(Days::new(7 * step as u64)),
            _ => self.day.checked_add_days(Days::new(step as u64)),
        }
        .filter(|d| d.year() <= 9999)
    }
}

fn adjacent(date: NaiveDate, forward: bool) -> NaiveDate {
    let first = date.with_day(1).unwrap();
    if forward {
        first.checked_add_months(Months::new(1))
    } else {
        first.checked_sub_months(Months::new(1))
    }
    .filter(|d| (1..=9999).contains(&d.year()))
    .unwrap_or(date)
}

impl Notebook {
    pub fn calendar(&mut self, cx: &mut Cx) {
        self.calendar_id += 1;
        self.events.clear();
        self.command(
            Effect::Calendar(self.calendar_id),
            json!({"op":"calendar","month":self.date.format("%Y-%m").to_string()}),
            cx,
        );
    }

    pub fn open_date(
        &mut self,
        target: Option<(DateEditTarget, Option<DateTag>)>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if let Some(d) = &self.draft {
            if d.read_only {
                return;
            }
            let (target, existing) = match target {
                Some((t, tag)) => (t, tag),
                None => match d.body.read(cx).date_at_cursor() {
                    Some((t, tag)) => (t, Some(tag)),
                    None => (DateEditTarget::InsertAtCursor, None),
                },
            };
            self.picker = Picker::for_target(target, existing.as_ref());
            self.panel = Panel::Date;
            self.focus.focus(w, cx);
        }
    }

    pub fn apply_date(&mut self, remove: bool, w: &mut Window, cx: &mut Cx) {
        let tag = (!remove).then(|| self.picker.date_tag());
        if let Some((board, card)) = self.card_date_target() {
            let (board, card) = (board.to_owned(), card.to_owned());
            self.set_card_date(&board, &card, tag, cx);
            self.dismiss(w, cx);
            return;
        }
        let target = self.picker.target.clone();
        self.dismiss(w, cx);
        if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
            d.body
                .update(cx, |ed, cx| ed.apply_date(target, tag, w, cx));
        }
    }

    pub fn month_grid(&self, picker: bool, cx: &Cx) -> Div {
        let c = self.colors();
        let (month, selected) = if picker {
            (self.picker.month, self.picker.day)
        } else {
            (self.date, self.date)
        };
        let names = if self.db.settings.language == "en" {
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ]
        } else {
            [
                "Styczeń",
                "Luty",
                "Marzec",
                "Kwiecień",
                "Maj",
                "Czerwiec",
                "Lipiec",
                "Sierpień",
                "Wrzesień",
                "Październik",
                "Listopad",
                "Grudzień",
            ]
        };
        let side = if picker { 36. } else { 26. };
        let mut top = row().child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!(
                    "{} {}",
                    names[month.month0() as usize],
                    month.year()
                )),
        );
        for forward in [false, true] {
            top = top.child(
                btn(
                    cx,
                    format!("month-{forward}"),
                    icon(if forward {
                        I::ChevronRight
                    } else {
                        I::ChevronLeft
                    }),
                    move |s, _, cx| {
                        if picker {
                            s.picker.month = adjacent(month, forward);
                        } else {
                            s.date = adjacent(month, forward);
                            s.calendar(cx);
                        }
                    },
                )
                .size(px(24.))
                .px_0(),
            );
        }
        let mut grid = col().gap_1();
        let mut labels = row().justify_between().text_size(px(11.)).text_color(c.dim);
        for day in self
            .t("Pn Wt Śr Cz Pt So Nd", "Mo Tu We Th Fr Sa Su")
            .split(' ')
        {
            labels = labels.child(div().w(px(side)).text_center().child(day));
        }
        let first = month.with_day(1).unwrap();
        let skip = first.weekday().num_days_from_monday() as i32;
        let today = Local::now().date_naive();
        for week in 0..6 {
            let mut days = row().justify_between();
            if week * 7 - skip >= 31 {
                break;
            }
            for index in 0..7 {
                let number = 1 + week * 7 + index - skip;
                let Some(day) = month.with_day(number as u32) else {
                    days = days.child(div().size(px(side)));
                    continue;
                };
                let stamp = day.to_string();
                let marked = !picker && self.events.iter().any(|e| e.date == stamp);
                let on = selected == day && (picker || self.agenda);
                days = days.child(
                    btn(
                        cx,
                        format!("day-{day}"),
                        number.to_string(),
                        move |s, _, _| {
                            if picker {
                                s.picker.day = day;
                            } else {
                                s.date = day;
                                s.agenda = true;
                            }
                        },
                    )
                    .size(px(side))
                    .px_0()
                    .rounded_full()
                    .relative()
                    .text_size(px(if picker { 14. } else { 12. }))
                    .when(day == today, |b| {
                        b.text_color(c.red).font_weight(FontWeight::BOLD)
                    })
                    .when(on, |b| b.bg(c.ink).text_color(c.paper))
                    .when(marked, |b| {
                        b.child(
                            div()
                                .absolute()
                                .bottom(px(1.))
                                .rounded_full()
                                .size(px(4.))
                                .bg(c.red),
                        )
                    }),
                );
            }
            grid = grid.child(days);
        }
        col().gap_1().child(top).child(labels).child(motion::appear(
            grid,
            ("date-month-entrance", first.num_days_from_ce() as usize),
            4.,
        ))
    }

    fn repeat_description(&self, repeat: Option<(u32, char)>) -> String {
        let Some((count, unit)) = repeat else {
            return self.t("Nie powtarzaj", "Does not repeat").into();
        };
        if count == 1 {
            return match unit {
                'w' => self.t("Co tydzień", "Weekly"),
                'm' => self.t("Co miesiąc", "Monthly"),
                _ => self.t("Codziennie", "Daily"),
            }
            .into();
        }
        let few = (2..=4).contains(&(count % 10)) && !(12..=14).contains(&(count % 100));
        let unit = match unit {
            'w' => self.t(if few { "tygodnie" } else { "tygodni" }, "weeks"),
            'm' => self.t(if few { "miesiące" } else { "miesięcy" }, "months"),
            _ => self.t("dni", "days"),
        };
        let every = self.t("Co", "Every");
        format!("{every} {count} {unit}")
    }

    pub fn date_panel(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let p = &self.picker;
        let repeat = p.repeat.then_some((p.count, p.unit));
        let description = self.repeat_description(repeat);
        let done = self.done(cx).bg(c.red).h(px(36.)).rounded(px(10.));
        if !p.show_repeat {
            let repeat_row = row()
                .w_full()
                .gap_2()
                .child(icon(I::RefreshCw).size(px(16.)).text_color(c.dim))
                .child(self.t("Powtarzaj", "Repeat"))
                .child(div().flex_1())
                .child(div().text_color(c.red).child(description))
                .child(icon(I::ChevronRight).size(px(14.)).text_color(c.dim));
            return col()
                .gap_3()
                .child(self.month_grid(true, cx))
                .child(
                    div().border_t_1().border_color(c.line).child(
                        btn(cx, "open-repeat", repeat_row, |s, _, _| {
                            s.picker.show_repeat = true
                        })
                        .w_full()
                        .px_0()
                        .h(px(42.)),
                    ),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            btn(cx, "today", self.t("Dzisiaj", "Today"), |s, _, _| {
                                s.picker.day = Local::now().date_naive();
                                s.picker.month = s.picker.day;
                            })
                            .px_0()
                            .text_color(c.red),
                        )
                        .child(div().flex_1())
                        .when(p.existing, |r| {
                            r.child(
                                tip_btn(
                                    cx,
                                    "remove-date",
                                    icon(I::Trash),
                                    self.t("Usuń datę", "Remove date"),
                                    |s, w, cx| s.apply_date(true, w, cx),
                                )
                                .text_color(c.dim),
                            )
                        })
                        .child(done),
                );
        }

        let day = p.day;
        let date = if self.db.settings.language == "en" {
            day.format("%-d %B %Y").to_string()
        } else {
            format!(
                "{} {} {}",
                day.day(),
                MONTHS_PL_GENITIVE[day.month0() as usize],
                day.year()
            )
        };
        let mut presets = col().gap(px(6.));
        for (index, pair) in REPEAT_PRESETS.chunks_exact(2).enumerate() {
            let mut options = row().gap(px(6.));
            for (column, &preset) in pair.iter().enumerate() {
                options = options.child(
                    btn(
                        cx,
                        format!("repeat-{index}-{column}"),
                        self.repeat_description(preset),
                        move |s, _, _| {
                            let (count, unit) = preset.unwrap_or((1, 'd'));
                            s.picker.repeat = preset.is_some();
                            s.picker.count = count;
                            s.picker.unit = unit;
                        },
                    )
                    .flex_1()
                    .h(px(36.))
                    .rounded(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .bg(c.wash)
                    .when(repeat == preset, |b| {
                        b.bg(c.peach)
                            .text_color(c.red)
                            .border_1()
                            .border_color(c.red.opacity(0.24))
                    }),
                );
            }
            presets = presets.child(options);
        }

        let step = |id, label, delta, disabled| {
            let control = row().size(px(30.)).justify_center().text_size(px(18.));
            if disabled {
                control.text_color(c.dim.opacity(0.55)).child(label)
            } else {
                control.child(
                    btn(cx, id, label, move |s, _, _| {
                        s.picker.repeat = true;
                        s.picker.count = s.picker.count.saturating_add_signed(delta).clamp(1, 365);
                    })
                    .size(px(30.))
                    .px_0(),
                )
            }
        };
        let stepper = row()
            .bg(c.wash)
            .rounded(px(12.))
            .p_1()
            .child(step("less", "−", -1, p.count == 1))
            .child(
                div()
                    .w(px(42.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(p.count.to_string()),
            )
            .child(step("more", "+", 1, p.count == 365));

        let mut units = row().gap(px(3.)).bg(c.wash).rounded(px(12.)).p_1();
        for (label, unit) in [
            (self.t("Dni", "Days"), 'd'),
            (self.t("Tygodnie", "Weeks"), 'w'),
            (self.t("Miesiące", "Months"), 'm'),
        ] {
            units = units.child(
                btn(cx, label, label, move |s, _, _| {
                    s.picker.repeat = true;
                    s.picker.unit = unit;
                })
                .flex_1()
                .h(px(30.))
                .when(p.repeat && p.unit == unit, |b| {
                    b.bg(c.paper).shadow_sm().font_weight(FontWeight::SEMIBOLD)
                }),
            );
        }

        let upcoming = if p.repeat {
            let mut dates = row().gap_2().justify_between().flex_wrap();
            for date in (1..=3).filter_map(|index| p.next(index)) {
                let text = DateTag {
                    date: date.to_string(),
                    repeat: None,
                }
                .short_text(&self.db.settings.language);
                dates = dates.child(div().font_weight(FontWeight::MEDIUM).child(text));
            }
            col()
                .gap_1()
                .child(self.caption(self.t("Kolejne terminy", "Next dates")))
                .child(dates)
        } else {
            self.caption(self.t("Tylko w wybranym dniu.", "Only on the selected day."))
        };

        col()
            .gap(px(10.))
            .child(
                row()
                    .justify_between()
                    .child(
                        btn(
                            cx,
                            "return-day",
                            row()
                                .gap_2()
                                .child(icon(I::ChevronLeft).size(px(14.)))
                                .child(date),
                            |s, _, _| s.picker.show_repeat = false,
                        )
                        .px_0()
                        .text_color(c.dim),
                    )
                    .child(
                        btn(cx, "close", icon(I::X), |s, w, cx| s.dismiss(w, cx)).text_color(c.dim),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .mb_1()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(I::RefreshCw).size(px(20.)).text_color(c.red))
                    .child(description),
            )
            .child(presets)
            .child(
                row()
                    .justify_between()
                    .mt_2()
                    .gap_2()
                    .child(self.t("Powtarzaj co:", "Repeat every:"))
                    .child(stepper),
            )
            .child(units)
            .child(div().min_h(px(48.)).pt_1().child(upcoming))
            .child(
                row()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.line)
                    .justify_between()
                    .child(
                        btn(
                            cx,
                            "change-date",
                            self.t("Zmień datę", "Change date"),
                            |s, _, _| s.picker.show_repeat = false,
                        )
                        .px_0(),
                    )
                    .child(done),
            )
    }

    fn format_agenda_heading(&self, date: NaiveDate) -> String {
        if self.db.settings.language == "en" {
            let weekday = match date.weekday() {
                Weekday::Mon => "Monday",
                Weekday::Tue => "Tuesday",
                Weekday::Wed => "Wednesday",
                Weekday::Thu => "Thursday",
                Weekday::Fri => "Friday",
                Weekday::Sat => "Saturday",
                Weekday::Sun => "Sunday",
            };
            let months = [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ];
            format!(
                "{weekday}, {} {}",
                months[date.month0() as usize],
                date.day()
            )
        } else {
            let weekday = match date.weekday() {
                Weekday::Mon => "poniedziałek",
                Weekday::Tue => "wtorek",
                Weekday::Wed => "środa",
                Weekday::Thu => "czwartek",
                Weekday::Fri => "piątek",
                Weekday::Sat => "sobota",
                Weekday::Sun => "niedziela",
            };
            format!(
                "{weekday}, {} {}",
                date.day(),
                MONTHS_PL_GENITIVE[date.month0() as usize]
            )
        }
    }

    fn agenda_snippet(&self, raw_line: &str, c: Colors) -> StyledText {
        let lang = &self.db.settings.language;
        let stripped = raw_line
            .strip_prefix("- [x] ")
            .or_else(|| raw_line.strip_prefix("- [X] "))
            .or_else(|| raw_line.strip_prefix("- [ ] "))
            .or_else(|| raw_line.strip_prefix("- "))
            .or_else(|| raw_line.strip_prefix("## "))
            .unwrap_or(raw_line);
        let runs = parse_inline_runs(stripped);
        let mut plain = String::new();
        let mut date_ranges: Vec<Range<usize>> = Vec::new();
        let mut highlights = Vec::new();
        for run in runs {
            let start = plain.len();
            match run {
                Run::Text { text, .. } => plain.push_str(&text),
                Run::Link(link) => plain.push_str(&link.pill()),
                Run::Date(tag) => {
                    plain.push_str(&tag.short_text(lang));
                    date_ranges.push(start..plain.len());
                    highlights.push((
                        start..plain.len(),
                        HighlightStyle {
                            color: Some(c.red.into()),
                            font_weight: Some(FontWeight::MEDIUM),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        if !date_ranges.is_empty() {
            let time_bg = c.time_highlight();
            for (matched, _) in
                notatnik_core::time_nlp::extract_times_for_date_tags(&plain, &date_ranges)
            {
                highlights.push((
                    matched.start_byte..matched.end_byte,
                    HighlightStyle {
                        background_color: Some(time_bg),
                        ..Default::default()
                    },
                ));
            }
            highlights.sort_by_key(|(r, _)| r.start);
        }
        let lead = plain.len() - plain.trim_start().len();
        let trimmed = plain.trim();
        let max_len = trimmed.len();
        let shifted = highlights
            .into_iter()
            .filter_map(|(r, style)| {
                let s = r.start.saturating_sub(lead).min(max_len);
                let e = r.end.saturating_sub(lead).min(max_len);
                (s < e).then_some((s..e, style))
            })
            .collect::<Vec<_>>();
        StyledText::new(trimmed.to_owned()).with_highlights(shifted)
    }

    fn agenda_calendar(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let month = self.date;
        let names = if self.db.settings.language == "en" {
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ]
        } else {
            [
                "Styczeń",
                "Luty",
                "Marzec",
                "Kwiecień",
                "Maj",
                "Czerwiec",
                "Lipiec",
                "Sierpień",
                "Wrzesień",
                "Październik",
                "Listopad",
                "Grudzień",
            ]
        };

        let mut header = row()
            .mb_4()
            .items_center()
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(26.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(c.ink)
                            .child(names[month.month0() as usize]),
                    )
                    .child(
                        div()
                            .text_size(px(26.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(c.dim)
                            .child(month.year().to_string()),
                    ),
            )
            .child(space());

        for forward in [false, true] {
            header = header.child(
                btn(
                    cx,
                    format!("cal-month-{forward}"),
                    icon(if forward {
                        I::ChevronRight
                    } else {
                        I::ChevronLeft
                    })
                    .size(px(18.)),
                    move |s, _, cx| {
                        s.date = adjacent(month, forward);
                        s.calendar(cx);
                    },
                )
                .size(px(32.))
                .px_0()
                .text_color(c.dim),
            );
        }

        let mut weekdays = row().w_full().pb_2();
        for day in self
            .t("Pn Wt Śr Cz Pt So Nd", "Mo Tu We Th Fr Sa Su")
            .split(' ')
        {
            weekdays = weekdays.child(
                div()
                    .flex_1()
                    .text_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.dim)
                    .child(day),
            );
        }

        let first = month.with_day(1).unwrap();
        let next_month = adjacent(month, true);
        let days_in_month = (next_month - first).num_days() as i32;
        let skip = first.weekday().num_days_from_monday() as i32;
        let weeks = ((skip + days_in_month + 6) / 7).max(5);
        let today = Local::now().date_naive();

        let mut grid = col().w_full().gap(px(6.));
        for week in 0..weeks {
            let mut row_el = row().w_full();
            for col_ix in 0..7 {
                let offset = week * 7 + col_ix - skip;
                let day = if offset >= 0 {
                    first
                        .checked_add_days(Days::new(offset as u64))
                        .unwrap_or(first)
                } else {
                    first
                        .checked_sub_days(Days::new((-offset) as u64))
                        .unwrap_or(first)
                };
                let in_month = day.month() == month.month() && day.year() == month.year();
                let selected = day == self.date;
                let stamp = day.to_string();

                let mut dot_colors: Vec<u32> = Vec::new();
                for ev in self.events.iter().filter(|e| e.date == stamp) {
                    if let Some(note) = self.note(&ev.id)
                        && let Some(book) = self.book(&note.book_id)
                    {
                        let tint = u32::from_str_radix(book.color.trim_start_matches('#'), 16)
                            .unwrap_or(0x5b83cd);
                        if !dot_colors.contains(&tint) {
                            dot_colors.push(tint);
                            if dot_colors.len() >= 3 {
                                break;
                            }
                        }
                    }
                }

                let mut dots = row().h(px(7.)).mt(px(2.)).gap(px(3.)).justify_center();
                for tint in dot_colors {
                    dots = dots.child(div().size(px(5.)).rounded_full().bg(rgb(tint)));
                }

                let cell_btn = btn_plain(
                    cx,
                    format!("cal-day-{day}"),
                    day.day().to_string(),
                    move |s, _, cx| {
                        let changed_month =
                            day.month() != s.date.month() || day.year() != s.date.year();
                        s.date = day;
                        if changed_month {
                            s.calendar(cx);
                        }
                    },
                )
                .size(px(36.))
                .px_0()
                .rounded_full()
                .text_size(px(15.))
                .when(!in_month && !selected, |b| {
                    b.text_color(c.dim).opacity(0.45)
                })
                .when(in_month && !selected && day == today, |b| {
                    b.text_color(c.red).font_weight(FontWeight::BOLD)
                })
                .when(!selected, |b| b.hover(|h| h.bg(c.wash)))
                .when(selected, |b| {
                    b.bg(c.red)
                        .text_color(rgb(0xffffff))
                        .font_weight(FontWeight::SEMIBOLD)
                });

                row_el = row_el.child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_start()
                        .child(cell_btn)
                        .child(dots),
                );
            }
            grid = grid.child(row_el);
        }
        col()
            .w_full()
            .gap(px(6.))
            .child(header)
            .child(weekdays)
            .child(motion::appear(
                grid,
                ("calendar-month-entrance", first.num_days_from_ce() as usize),
                4.,
            ))
    }

    pub fn agenda_view(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let target = self.date.to_string();
        let mut entries = col().w_full();
        let mut count = 0usize;
        for (i, hit) in self
            .events
            .iter()
            .enumerate()
            .filter(|(_, h)| h.date == target)
        {
            let Some(note) = self.note(&hit.id) else {
                continue;
            };
            count += 1;
            let hit = hit.clone();
            let book_name = self
                .book(&note.book_id)
                .map_or("", |b| b.name.as_str())
                .to_owned();
            let title_str = if note.title.is_empty() {
                self.t("Bez tytułu", "Untitled").to_owned()
            } else {
                note.title.clone()
            };
            let snippet = self.agenda_snippet(&hit.text, c);
            let head_line = row()
                .w_full()
                .gap(px(8.))
                .when(!note.emoji.is_empty(), |r| {
                    r.child(div().text_size(px(18.)).child(note.emoji.clone()))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.ink)
                        .child(title_str),
                )
                .when_some(hit.time_label.clone(), |r, time_label| {
                    r.child(
                        row()
                            .flex_none()
                            .h(px(22.))
                            .px(px(8.))
                            .gap(px(4.))
                            .rounded(px(7.))
                            .bg(c.peach)
                            .text_color(c.red)
                            .text_size(px(DATE_LABEL_SIZE))
                            .font_weight(FontWeight::BOLD)
                            .child(icon(I::Clock).size(px(12.)).text_color(c.red))
                            .child(time_label),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.))
                        .text_color(c.dim)
                        .child(book_name),
                )
                .child(icon(I::ChevronRight).size(px(14.)).text_color(c.dim));

            let content = col().w_full().gap(px(6.)).child(head_line).child(
                div()
                    .w_full()
                    .text_size(px(15.))
                    .line_height(px(23.))
                    .text_color(c.ink)
                    .opacity(0.85)
                    .child(snippet),
            );

            entries = entries.child(
                btn_plain(cx, ("event", i), content, move |s, w, cx| {
                    s.jump(&hit, w, cx)
                })
                .w_full()
                .h_auto()
                .px_0()
                .py(px(14.))
                .rounded(px(0.))
                .justify_start()
                .when(count > 1, |b| b.border_t_1().border_color(c.line))
                .hover(|h| h.opacity(0.78)),
            );
        }

        if count == 0 {
            entries = entries.child(
                div()
                    .w_full()
                    .py_10()
                    .text_center()
                    .text_size(px(14.))
                    .text_color(c.dim)
                    .child(self.t(
                        "Brak notatek z tą datą.",
                        "No notes scheduled for this day.",
                    )),
            );
        }

        let body = col()
            .w_full()
            .max_w(px(720.))
            .mx_auto()
            .px_8()
            .pt_4()
            .pb_16()
            .child(self.agenda_calendar(cx))
            .child(
                div()
                    .border_t_1()
                    .border_color(c.line)
                    .mt_5()
                    .pt_5()
                    .pb_2()
                    .text_size(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(self.format_agenda_heading(self.date)),
            )
            .child(entries);

        col().flex_1().min_h_0().size_full().child(
            div()
                .id("agenda")
                .overflow_y_scroll()
                .size_full()
                .child(body),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Picker;
    use crate::rich_doc::{DateEditTarget, DateTag};

    #[test]
    fn monthly_clips_without_drifting() {
        let tag = DateTag::parse("@{2028-01-31|1m}").unwrap();
        let p = Picker::for_target(DateEditTarget::InsertAtCursor, Some(&tag));
        assert_eq!(p.next(1).unwrap().to_string(), "2028-02-29");
        assert_eq!(p.next(2).unwrap().to_string(), "2028-03-31");
        assert_eq!(p.tag(), "@{2028-01-31|1m}");
    }

    #[test]
    fn dates_are_local_calendar_days() {
        let tag = DateTag::parse("@{2027-03-27|2w}").unwrap();
        let p = Picker::for_target(DateEditTarget::InsertAtCursor, Some(&tag));
        assert_eq!(p.next(1).unwrap().to_string(), "2027-04-10");
    }
}
