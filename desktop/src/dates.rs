use super::*;
use crate::rich_doc::{DateEditTarget, DateTag, Run, parse_inline_runs};
use chrono::{Days, Months, Weekday};

pub struct Picker {
    pub target: DateEditTarget,
    pub day: NaiveDate,
    pub month: NaiveDate,
    count: u32,
    unit: char,
    repeat: bool,
    existing: bool,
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
        }
    }
}

impl Picker {
    pub fn for_target(target: DateEditTarget, existing_tag: Option<&DateTag>) -> Self {
        let mut p = Self {
            target,
            ..Default::default()
        };
        if let Some(tag) = existing_tag
            && let Ok(date) = tag.date.parse::<NaiveDate>()
        {
            p.existing = true;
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
        let mut grid = col().gap_1().child(top);
        let mut labels = row().justify_between().text_size(px(11.)).text_color(c.dim);
        for day in self
            .t("Pn Wt Śr Cz Pt So Nd", "Mo Tu We Th Fr Sa Su")
            .split(' ')
        {
            labels = labels.child(div().w(px(side)).text_center().child(day));
        }
        grid = grid.child(labels);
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
        grid
    }

    pub fn date_panel(&self, cx: &Cx) -> Div {
        let c = self.colors();
        let p = &self.picker;
        let mut presets = row().flex_wrap().gap_1();
        for (label, count, unit) in [
            (self.t("Raz", "Once"), 0, 'd'),
            (self.t("Codziennie", "Daily"), 1, 'd'),
            (self.t("Co 3 dni", "Every 3 days"), 3, 'd'),
            (self.t("Co tydzień", "Weekly"), 1, 'w'),
            (self.t("Co 2 tygodnie", "Every 2 weeks"), 2, 'w'),
            (self.t("Co miesiąc", "Monthly"), 1, 'm'),
        ] {
            let active = if !p.repeat {
                count == 0
            } else {
                count == p.count && unit == p.unit
            };
            presets = presets.child(self.chip(cx, label, active, move |s, _, _| {
                s.picker.repeat = count != 0;
                s.picker.unit = unit;
                s.picker.count = count.max(1);
            }));
        }
        let mut controls = row()
            .gap_1()
            .child(
                btn(cx, "less", "−", |s, _, _| {
                    s.picker.repeat = true;
                    s.picker.count = s.picker.count.saturating_sub(1).max(1);
                })
                .bg(c.wash),
            )
            .child(div().w(px(34.)).text_center().child(p.count.to_string()))
            .child(
                btn(cx, "more", "+", |s, _, _| {
                    s.picker.repeat = true;
                    s.picker.count = (s.picker.count + 1).min(365);
                })
                .bg(c.wash),
            );
        for (label, unit) in [
            (self.t("dni", "days"), 'd'),
            (self.t("tygodnie", "weeks"), 'w'),
            (self.t("miesiące", "months"), 'm'),
        ] {
            controls =
                controls.child(
                    self.chip(cx, label, p.repeat && p.unit == unit, move |s, _, _| {
                        s.picker.repeat = true;
                        s.picker.unit = unit;
                    }),
                );
        }
        let mut preview = row().gap_2().flex_wrap();
        for day in (0..=if p.repeat { 3 } else { 0 }).filter_map(|n| p.next(n)) {
            preview = preview.child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if day == p.day { c.red } else { c.ink })
                    .child(day.format("%d.%m.%Y").to_string()),
            );
        }
        row()
            .items_start()
            .gap_6()
            .child(
                col()
                    .flex_none()
                    .w(px(274.))
                    .gap_2()
                    .child(self.month_grid(true, cx))
                    .child(
                        btn(cx, "today", self.t("Dzisiaj", "Today"), |s, _, _| {
                            s.picker.day = Local::now().date_naive();
                            s.picker.month = s.picker.day;
                        })
                        .text_color(c.red),
                    ),
            )
            .child(
                col()
                    .flex_1()
                    .gap_3()
                    .child(self.caption(self.t("Powtarzaj", "Repeat")))
                    .child(presets)
                    .child(self.caption(self.t("Własny rytm · co 1–365", "Custom · every 1–365")))
                    .child(controls)
                    .child(self.caption(self.t(
                        "Wybrana data i kolejne terminy",
                        "Selected and upcoming dates",
                    )))
                    .child(preview)
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .mt_3()
                            .when(p.existing, |r| {
                                r.child(
                                    btn(
                                        cx,
                                        "remove-date",
                                        self.t("Usuń datę", "Remove date"),
                                        |s, w, cx| s.apply_date(true, w, cx),
                                    )
                                    .text_color(c.red),
                                )
                            })
                            .child(self.done(cx)),
                    ),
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
            let months_gen = [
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
            format!(
                "{weekday}, {} {}",
                date.day(),
                months_gen[date.month0() as usize]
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
        let mut highlights = Vec::new();
        for run in runs {
            let start = plain.len();
            match run {
                Run::Text { text, .. } => plain.push_str(&text),
                Run::Date(tag) => {
                    plain.push_str(&tag.short_text(lang));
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
        StyledText::new(plain.trim().to_owned()).with_highlights(highlights)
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

        let mut grid = col().w_full().gap(px(6.)).child(header).child(weekdays);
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
        grid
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
