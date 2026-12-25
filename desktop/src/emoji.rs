use super::*;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::OnceLock};

pub const NUM_GROUPS: usize = 9;
pub const GRID_COLS: usize = 8;
pub const ROW_HEIGHT: f32 = 38.;
pub const GRID_HEIGHT: f32 = ROW_HEIGHT * 7.;
pub const POPOVER_WIDTH: f32 = 342.;
const MAX_RECENTS: usize = 16;

const TONE_COLORS: [u32; 6] = [0xffcc4d, 0xf7d7c4, 0xd8b094, 0xbb9167, 0x8e562e, 0x614335];
const TONE_HANDS: [&str; 6] = ["🖐", "🖐🏻", "🖐🏼", "🖐🏽", "🖐🏾", "🖐🏿"];

const GROUP_ICONS: [I; NUM_GROUPS] = [
    I::FaceSlightlySmiling,
    I::User,
    I::Leaf,
    I::Coffee,
    I::Plane,
    I::Trophy,
    I::Lightbulb,
    I::Heart,
    I::Flag,
];

const GROUP_NAMES: [(&str, &str); NUM_GROUPS] = [
    ("Emotikony i emocje", "Smileys & Emotion"),
    ("Ludzie i ciało", "People & Body"),
    ("Zwierzęta i natura", "Animals & Nature"),
    ("Jedzenie i napoje", "Food & Drink"),
    ("Podróże i miejsca", "Travel & Places"),
    ("Aktywności", "Activities"),
    ("Przedmioty", "Objects"),
    ("Symbole", "Symbols"),
    ("Flagi", "Flags"),
];

pub struct EmojiEntry {
    pub emoji: &'static str,
    pub en_name: &'static str,
    pub pl_name: &'static str,
    search_en: String,
    search_pl: String,
    pub skin_tones: Option<[&'static str; 5]>,
}

impl EmojiEntry {
    pub fn name(&self, lang: &str) -> &'static str {
        if lang == "en" || self.pl_name.is_empty() {
            self.en_name
        } else {
            self.pl_name
        }
    }

    pub fn display(&self, skin_tone: u8) -> &'static str {
        match (skin_tone, self.skin_tones) {
            (1..=5, Some(tones)) => tones[(skin_tone - 1) as usize],
            _ => self.emoji,
        }
    }

    pub fn variant(&self, tone: u8) -> &'static str {
        self.display(tone)
    }
}

fn fold_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(char::to_lowercase) {
        let mapped = match ch {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            '|' | ',' | ':' => ' ',
            _ => ch,
        };
        out.push(mapped);
    }
    out
}

fn strip_fe0f(s: &str) -> String {
    s.chars().filter(|&c| c != '\u{FE0F}').collect()
}

struct Catalog {
    entries: Vec<EmojiEntry>,
    groups: [Vec<usize>; NUM_GROUPS],
    by_emoji: HashMap<String, usize>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(parse_catalog)
}

fn parse_catalog() -> Catalog {
    let raw = include_str!("emoji_data.tsv");
    let mut entries = Vec::with_capacity(1920);
    let mut groups: [Vec<usize>; NUM_GROUPS] = std::array::from_fn(|_| Vec::new());
    let mut by_emoji = HashMap::with_capacity(3800);

    for line in raw.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut cols = line.split('\t');
        let (
            Some(group_s),
            Some(emoji),
            Some(en_name),
            Some(en_kw),
            Some(pl_name),
            Some(pl_kw),
            Some(tones_s),
        ) = (
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
        )
        else {
            continue;
        };
        let Ok(group) = group_s.parse::<u8>() else {
            continue;
        };
        if usize::from(group) >= NUM_GROUPS {
            continue;
        }
        let skin_tones = if tones_s.is_empty() {
            None
        } else {
            let mut parts = tones_s.split(' ');
            match (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) {
                (Some(a), Some(b), Some(c), Some(d), Some(e), None) => Some([a, b, c, d, e]),
                _ => None,
            }
        };

        let idx = entries.len();
        by_emoji.insert(strip_fe0f(emoji), idx);
        if let Some(tones) = skin_tones {
            for variant in tones {
                by_emoji.insert(strip_fe0f(variant), idx);
            }
        }
        groups[usize::from(group)].push(idx);
        entries.push(EmojiEntry {
            emoji,
            en_name,
            pl_name,
            search_en: fold_search(&format!("{en_name} {en_kw}")),
            search_pl: fold_search(&format!("{pl_name} {pl_kw}")),
            skin_tones,
        });
    }

    Catalog {
        entries,
        groups,
        by_emoji,
    }
}

pub fn resolve_entry(emoji: &str) -> Option<&'static EmojiEntry> {
    if emoji.is_empty() {
        return None;
    }
    let cat = catalog();
    cat.by_emoji
        .get(&strip_fe0f(emoji))
        .map(|&idx| &cat.entries[idx])
}

fn token_score(haystack: &str, token: &str) -> Option<u8> {
    if haystack == token {
        return Some(0);
    }
    let mut best = None;
    for (word_ix, word) in haystack.split_whitespace().enumerate() {
        let score = if word == token {
            if word_ix == 0 { 1 } else { 2 }
        } else if word.starts_with(token) {
            if word_ix == 0 { 3 } else { 4 }
        } else if word.contains(token) {
            6
        } else {
            continue;
        };
        best = Some(best.map_or(score, |b: u8| b.min(score)));
    }
    best
}

pub fn search_entries(query: &str, lang: &str) -> Vec<usize> {
    let cat = catalog();
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    if let Some(&exact_idx) = cat.by_emoji.get(&strip_fe0f(trimmed)) {
        return vec![exact_idx];
    }

    let folded = fold_search(trimmed);
    let tokens: Vec<&str> = folded.split_whitespace().collect();
    if tokens.is_empty() {
        return Vec::new();
    }

    let prefer_en = lang == "en";
    let mut scored: Vec<(u16, usize)> = Vec::new();

    for (idx, entry) in cat.entries.iter().enumerate() {
        let (primary, secondary) = if prefer_en {
            (&entry.search_en, &entry.search_pl)
        } else {
            (&entry.search_pl, &entry.search_en)
        };
        let mut total_score = 0u16;
        let mut matched_all = true;
        for token in &tokens {
            let p = token_score(primary, token);
            let s = token_score(secondary, token).map(|v| v + 2);
            match (p, s) {
                (Some(a), Some(b)) => total_score += u16::from(a.min(b)),
                (Some(a), None) => total_score += u16::from(a),
                (None, Some(b)) => total_score += u16::from(b),
                (None, None) => {
                    matched_all = false;
                    break;
                }
            }
        }
        if matched_all {
            scored.push((total_score, idx));
        }
    }

    scored.sort_by_key(|&(score, idx)| (score, idx));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct EmojiPrefs {
    #[serde(default)]
    recent: Vec<String>,
    #[serde(default)]
    skin_tone: u8,
}

fn prefs_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "Notatnik").map(|d| d.config_local_dir().join("emoji_prefs.json"))
}

fn load_prefs() -> EmojiPrefs {
    let Some(path) = prefs_path() else {
        return EmojiPrefs::default();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return EmojiPrefs::default();
    };
    let mut prefs: EmojiPrefs = serde_json::from_slice(&bytes).unwrap_or_default();
    prefs.skin_tone = prefs.skin_tone.min(5);
    prefs.recent.truncate(MAX_RECENTS);
    prefs
}

fn save_prefs(recent: &[String], skin_tone: u8) {
    let Some(path) = prefs_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let prefs = EmojiPrefs {
        recent: recent.to_vec(),
        skin_tone,
    };
    if let Ok(json) = serde_json::to_vec(&prefs) {
        let _ = std::fs::write(path, json);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum ToneBar {
    Closed,
    Default,
    Entry(usize),
}

#[derive(Clone)]
pub struct GridCell {
    pub entry_idx: usize,
    pub display: &'static str,
    pub slot: usize,
}

#[derive(Clone)]
pub enum PickerRow {
    Header(&'static str),
    Emojis(Vec<GridCell>),
}

pub fn emoji_font_family(cx: &App) -> Option<SharedString> {
    let installed = cx.text_system().all_font_names();
    ["Noto Color Emoji", "Apple Color Emoji", "Segoe UI Emoji"]
        .into_iter()
        .find(|name| installed.iter().any(|f| f == *name))
        .map(SharedString::from)
}

pub struct EmojiPicker {
    pub open: bool,
    pub search: Field,
    pub scroll_handle: UniformListScrollHandle,
    pub trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub font_family: Option<SharedString>,
    pub recents: Vec<String>,
    pub skin_tone: u8,
    pub tone_bar: ToneBar,
    pub hovered: Option<(usize, &'static str)>,
    pub selected_slot: Option<usize>,
    pub pinned_section: Option<usize>,
    rows: Vec<PickerRow>,
    flat_slots: Vec<(usize, usize, usize)>, // (row_idx, entry_idx, col_idx) -> display via rows
    section_rows: Vec<(usize, usize)>,      // (section_id, header_row_idx)
}

impl EmojiPicker {
    pub fn new(w: &mut Window, cx: &mut App) -> Self {
        let prefs = load_prefs();
        Self {
            open: false,
            search: input("", "Szukaj emoji…", false, w, cx),
            scroll_handle: UniformListScrollHandle::new(),
            trigger_bounds: Rc::new(Cell::new(None)),
            font_family: emoji_font_family(cx),
            recents: prefs.recent,
            skin_tone: prefs.skin_tone,
            tone_bar: ToneBar::Closed,
            hovered: None,
            selected_slot: None,
            pinned_section: None,
            rows: Vec::new(),
            flat_slots: Vec::new(),
            section_rows: Vec::new(),
        }
    }

    pub fn open(&mut self, lang: &str, w: &mut Window, cx: &mut App) {
        self.open = true;
        self.tone_bar = ToneBar::Closed;
        self.hovered = None;
        self.selected_slot = None;
        self.pinned_section = None;
        let hint = if lang == "en" {
            "Search emoji…"
        } else {
            "Szukaj emoji…"
        };
        self.search.update(cx, |inp, cx| {
            inp.set_placeholder(hint, w, cx);
            inp.set_value("", w, cx);
            inp.focus(w, cx);
        });
        self.rebuild_rows("", lang);
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.tone_bar = ToneBar::Closed;
        self.hovered = None;
        self.selected_slot = None;
        self.pinned_section = None;
    }

    pub fn on_search_change(&mut self, lang: &str, cx: &App) {
        let query = self.search.read(cx).value().to_string();
        self.hovered = None;
        self.pinned_section = None;
        self.rebuild_rows(&query, lang);
        self.selected_slot = if query.trim().is_empty() || self.flat_slots.is_empty() {
            None
        } else {
            Some(0)
        };
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn set_skin_tone(&mut self, tone: u8, lang: &str, cx: &App) {
        self.skin_tone = tone.min(5);
        self.tone_bar = ToneBar::Closed;
        save_prefs(&self.recents, self.skin_tone);
        let query = self.search.read(cx).value().to_string();
        self.rebuild_rows(&query, lang);
    }

    pub fn record_recent(&mut self, emoji: &str, persist: bool) {
        if emoji.is_empty() {
            return;
        }
        self.recents.retain(|e| e != emoji);
        self.recents.insert(0, emoji.to_owned());
        self.recents.truncate(MAX_RECENTS);
        if persist {
            save_prefs(&self.recents, self.skin_tone);
        }
    }

    fn push_emoji_chunks(&mut self, items: impl Iterator<Item = (usize, &'static str)>) {
        let collected: Vec<(usize, &'static str)> = items.collect();
        for chunk in collected.chunks(GRID_COLS) {
            let row_idx = self.rows.len();
            let mut cells = Vec::with_capacity(chunk.len());
            for (col_idx, &(entry_idx, display)) in chunk.iter().enumerate() {
                let slot = self.flat_slots.len();
                self.flat_slots.push((row_idx, entry_idx, col_idx));
                cells.push(GridCell {
                    entry_idx,
                    display,
                    slot,
                });
            }
            self.rows.push(PickerRow::Emojis(cells));
        }
    }

    fn rebuild_rows(&mut self, query: &str, lang: &str) {
        let cat = catalog();
        let skin_tone = self.skin_tone;
        self.rows.clear();
        self.flat_slots.clear();
        self.section_rows.clear();

        if !query.trim().is_empty() {
            let matches = search_entries(query, lang);
            self.push_emoji_chunks(
                matches
                    .into_iter()
                    .map(|idx| (idx, cat.entries[idx].display(skin_tone))),
            );
            return;
        }

        if !self.recents.is_empty() {
            let recent_items: Vec<(usize, &'static str)> = self
                .recents
                .iter()
                .filter_map(|raw| {
                    let idx = *cat.by_emoji.get(&strip_fe0f(raw))?;
                    let entry = &cat.entries[idx];
                    let display = if entry.emoji == raw {
                        entry.emoji
                    } else if let Some(tones) = entry.skin_tones {
                        tones.into_iter().find(|&t| t == raw).unwrap_or(entry.emoji)
                    } else {
                        entry.emoji
                    };
                    Some((idx, display))
                })
                .collect();
            if !recent_items.is_empty() {
                let header_idx = self.rows.len();
                self.section_rows.push((0, header_idx));
                self.rows.push(PickerRow::Header(if lang == "en" {
                    "Recent"
                } else {
                    "Ostatnie"
                }));
                self.push_emoji_chunks(recent_items.into_iter());
            }
        }

        for (group_idx, group_entries) in cat.groups.iter().enumerate() {
            let section = group_idx + 1;
            let header_idx = self.rows.len();
            self.section_rows.push((section, header_idx));
            let (pl, en) = GROUP_NAMES[group_idx];
            self.rows
                .push(PickerRow::Header(if lang == "en" { en } else { pl }));
            self.push_emoji_chunks(
                group_entries
                    .iter()
                    .map(|&idx| (idx, cat.entries[idx].display(skin_tone))),
            );
        }
    }

    pub fn active_section(&self) -> usize {
        if let Some(pinned) = self.pinned_section {
            return pinned;
        }
        let top = self
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .logical_scroll_top()
            .0;
        if self.scroll_handle.is_scrolled_to_end() == Some(true)
            && let Some(&(last, _)) = self.section_rows.last()
        {
            return last;
        }
        self.section_rows
            .iter()
            .rfind(|&&(_, row)| row <= top + 1)
            .map_or(1, |&(sec, _)| sec)
    }

    pub fn jump_to_section(&mut self, section: usize) {
        if let Some(&(_, row)) = self.section_rows.iter().find(|&&(sec, _)| sec == section) {
            self.pinned_section = Some(section);
            self.scroll_handle.scroll_to_item(row, ScrollStrategy::Top);
        }
    }

    pub fn selected_emoji(&self) -> Option<&'static str> {
        self.selected_entry().map(|(_, display)| display)
    }

    pub fn selected_entry(&self) -> Option<(usize, &'static str)> {
        let slot = self.selected_slot?;
        let &(row_idx, entry_idx, col_idx) = self.flat_slots.get(slot)?;
        match self.rows.get(row_idx)? {
            PickerRow::Emojis(cells) => cells.get(col_idx).map(|c| (entry_idx, c.display)),
            PickerRow::Header(_) => None,
        }
    }

    pub fn move_selection(&mut self, key: &str, search_empty: bool) -> bool {
        if self.flat_slots.is_empty() {
            return false;
        }
        let next = match (key, self.selected_slot) {
            ("down", None) => Some(0),
            ("down", Some(slot)) => {
                let (row_idx, _, col_idx) = self.flat_slots[slot];
                self.rows
                    .iter()
                    .enumerate()
                    .skip(row_idx + 1)
                    .find_map(|(_, row)| match row {
                        PickerRow::Emojis(cells) if !cells.is_empty() => {
                            Some(cells[col_idx.min(cells.len() - 1)].slot)
                        }
                        _ => None,
                    })
                    .or(Some(slot))
            }
            ("up", None) => return false,
            ("up", Some(slot)) => {
                let (row_idx, _, col_idx) = self.flat_slots[slot];
                let prev = self.rows[..row_idx].iter().rev().find_map(|row| match row {
                    PickerRow::Emojis(cells) if !cells.is_empty() => {
                        Some(cells[col_idx.min(cells.len() - 1)].slot)
                    }
                    _ => None,
                });
                if prev.is_none() {
                    self.selected_slot = None;
                    self.hovered = None;
                    return true;
                }
                prev
            }
            ("right", Some(slot)) if search_empty => {
                Some((slot + 1).min(self.flat_slots.len() - 1))
            }
            ("left", Some(slot)) if search_empty => Some(slot.saturating_sub(1)),
            _ => return false,
        };

        if let Some(slot) = next {
            self.selected_slot = Some(slot);
            self.pinned_section = None;
            let (row_idx, entry_idx, col_idx) = self.flat_slots[slot];
            if let Some(PickerRow::Emojis(cells)) = self.rows.get(row_idx)
                && let Some(cell) = cells.get(col_idx)
            {
                self.hovered = Some((entry_idx, cell.display));
            }
            self.scroll_handle
                .scroll_to_item(row_idx, ScrollStrategy::Nearest);
            true
        } else {
            false
        }
    }
}

impl Notebook {
    pub fn toggle_emoji_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.draft.as_ref().is_none_or(|d| d.read_only) || self.busy == Some(Effect::Save) {
            return;
        }
        if self.emoji_picker.open {
            self.close_emoji_picker(w, cx);
        } else {
            self.emoji_picker.open(&self.db.settings.language, w, cx);
        }
    }

    pub fn close_emoji_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        if !self.emoji_picker.open {
            return;
        }
        self.emoji_picker.close();
        if let Some(d) = self.draft.as_ref().filter(|d| !d.read_only) {
            if d.title.read(cx).value().is_empty() {
                d.title.update(cx, |s, cx| s.focus(w, cx));
            } else {
                d.body.update(cx, |s, cx| s.focus(w, cx));
            }
        } else {
            self.focus.focus(w, cx);
        }
    }

    pub fn select_emoji(&mut self, emoji: &str, w: &mut Window, cx: &mut Cx) {
        let Some(d) = self.draft.as_mut().filter(|d| !d.read_only) else {
            return;
        };
        self.last_input = Instant::now();
        d.emoji = emoji.to_owned();
        let persist = !d.original.hidden;
        if !emoji.is_empty() {
            self.emoji_picker.record_recent(emoji, persist);
        }
        self.close_emoji_picker(w, cx);
        cx.notify();
    }

    fn emoji_grid_rows(&self, range: Range<usize>, cx: &Cx) -> Vec<Div> {
        let c = self.colors();
        let current = self.draft.as_ref().map_or("", |d| d.emoji.as_str());
        let selected_slot = self.emoji_picker.selected_slot;

        range
            .filter_map(|row_idx| match self.emoji_picker.rows.get(row_idx)? {
                PickerRow::Header(label) => Some(
                    div()
                        .h(px(ROW_HEIGHT))
                        .w_full()
                        .flex()
                        .items_end()
                        .pb(px(5.))
                        .px(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.dim)
                        .child(*label),
                ),
                PickerRow::Emojis(cells) => {
                    let mut r = row().h(px(ROW_HEIGHT)).w_full().gap(px(2.));
                    for cell in cells {
                        let entry_idx = cell.entry_idx;
                        let display = cell.display;
                        let is_current = !current.is_empty() && current == display;
                        let is_kbd = selected_slot == Some(cell.slot);
                        let has_tones = catalog().entries[entry_idx].skin_tones.is_some();

                        r = r.child(
                            div()
                                .id(("emo", cell.slot))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(38.))
                                .h(px(36.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .text_size(px(22.))
                                .line_height(px(26.))
                                .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                    d.font_family(f)
                                })
                                .when(is_current || is_kbd, |d| d.bg(c.peach))
                                .when(!is_current && !is_kbd, |d| d.hover(|s| s.bg(c.wash)))
                                .on_hover(cx.listener(move |s, hovered, _, cx| {
                                    if *hovered {
                                        s.emoji_picker.hovered = Some((entry_idx, display));
                                        cx.notify();
                                    } else if s.emoji_picker.hovered == Some((entry_idx, display)) {
                                        s.emoji_picker.hovered = None;
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    cx.stop_propagation();
                                    s.select_emoji(display, w, cx);
                                }))
                                .when(has_tones, |d| {
                                    d.on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |s, _, _, cx| {
                                            cx.stop_propagation();
                                            s.emoji_picker.tone_bar = ToneBar::Entry(entry_idx);
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(display),
                        );
                    }
                    Some(r)
                }
            })
            .collect()
    }

    pub fn emoji_popover(&self, cx: &Cx) -> impl IntoElement {
        let c = self.colors();
        let lang = self.db.settings.language.as_str();
        let cat = catalog();
        let searching = !self.emoji_picker.search.read(cx).value().trim().is_empty();
        let current = self.draft.as_ref().map_or("", |d| d.emoji.as_str());
        let active_sec = self.emoji_picker.active_section();

        let search_box = row()
            .h(px(34.))
            .w_full()
            .px_2p5()
            .gap_2()
            .rounded(px(9.))
            .bg(c.wash)
            .child(icon(I::Search).size(px(14.)).text_color(c.dim))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.emoji_picker.search)
                        .appearance(false)
                        .cleanable(true)
                        .h(px(32.))
                        .px_0()
                        .py_0()
                        .text_size(px(13.)),
                ),
            );

        let mut top = col().px_3().pt_3().gap_2().child(search_box);

        if !searching {
            let mut tabs = row()
                .w_full()
                .justify_between()
                .pb_1p5()
                .border_b_1()
                .border_color(c.line);

            let tab_btn = |sec: usize, ico: I| {
                let on = active_sec == sec;
                btn_plain(
                    cx,
                    ("emo-tab", sec),
                    icon(ico).size(px(15.)),
                    move |s, _, cx| {
                        s.emoji_picker.jump_to_section(sec);
                        cx.notify();
                    },
                )
                .size(px(28.))
                .px_0()
                .rounded(px(7.))
                .text_color(if on { c.red } else { c.dim })
                .when(on, |b| b.bg(c.peach).hover(|h| h.opacity(0.82)))
                .when(!on, |b| b.hover(|h| h.bg(c.wash).text_color(c.ink)))
            };

            let has_recents = self
                .emoji_picker
                .section_rows
                .first()
                .is_some_and(|&(sec, _)| sec == 0);
            if has_recents {
                tabs = tabs.child(tab_btn(0, I::Clock));
            }
            for (group_idx, &ico) in GROUP_ICONS.iter().enumerate() {
                tabs = tabs.child(tab_btn(group_idx + 1, ico));
            }
            top = top.child(tabs);
        } else {
            top = top.pb_1().border_b_1().border_color(c.line);
        }

        let row_count = self.emoji_picker.rows.len();
        let grid_area = if row_count == 0 {
            col()
                .h(px(GRID_HEIGHT))
                .w_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(icon(I::Search).size(px(22.)).text_color(c.dim))
                .child(self.caption(self.t("Brak pasujących emoji", "No matching emoji")))
                .into_any_element()
        } else {
            div()
                .id("emoji-grid-wrap")
                .px_3()
                .h(px(GRID_HEIGHT))
                .w_full()
                .on_scroll(cx.listener(|s, _, _, cx| {
                    s.emoji_picker.pinned_section = None;
                    cx.notify();
                }))
                .on_hover(cx.listener(|s, inside, _, cx| {
                    if !inside && s.emoji_picker.hovered.take().is_some() {
                        cx.notify();
                    }
                }))
                .child(
                    uniform_list(
                        "emoji-grid",
                        row_count,
                        cx.processor(|s, range, _w, cx| s.emoji_grid_rows(range, cx)),
                    )
                    .h(px(GRID_HEIGHT))
                    .w_full()
                    .track_scroll(&self.emoji_picker.scroll_handle),
                )
                .into_any_element()
        };

        let footer = match self.emoji_picker.tone_bar {
            ToneBar::Closed => {
                let preview = if let Some((entry_idx, display)) = self.emoji_picker.hovered {
                    Some((display, cat.entries[entry_idx].name(lang)))
                } else if let Some((entry_idx, display)) = self.emoji_picker.selected_entry() {
                    Some((display, cat.entries[entry_idx].name(lang)))
                } else if !current.is_empty() {
                    resolve_entry(current).map(|e| (current, e.name(lang)))
                } else {
                    None
                };

                let left = if let Some((emo, name)) = preview {
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(16.))
                                .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                    d.font_family(f)
                                })
                                .child(emo.to_owned()),
                        )
                        .child(self.caption(name).text_size(px(12.)).truncate())
                } else if !current.is_empty() {
                    row().flex_1().min_w_0().gap_2().child(
                        div()
                            .text_size(px(16.))
                            .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                d.font_family(f)
                            })
                            .child(current.to_owned()),
                    )
                } else {
                    row().flex_1().min_w_0().child(
                        self.caption(self.t("Wybierz ikonę", "Choose an icon"))
                            .text_size(px(12.)),
                    )
                };

                let tone_color = rgb(TONE_COLORS[self.emoji_picker.skin_tone as usize]);
                let mut right = row().gap_1().flex_none();
                right = right.child(
                    btn_plain(
                        cx,
                        "emo-tone-toggle",
                        div()
                            .size(px(14.))
                            .rounded_full()
                            .bg(tone_color)
                            .border_1()
                            .border_color(c.line),
                        |s, _, cx| {
                            s.emoji_picker.tone_bar = ToneBar::Default;
                            cx.notify();
                        },
                    )
                    .size(px(26.))
                    .px_0()
                    .rounded(px(7.))
                    .hover(|h| h.bg(c.wash)),
                );
                if !current.is_empty() {
                    right = right.child(
                        btn_plain(cx, "emo-clear", self.t("Usuń", "Remove"), |s, w, cx| {
                            s.select_emoji("", w, cx)
                        })
                        .h(px(26.))
                        .px_2()
                        .rounded(px(7.))
                        .text_size(px(12.))
                        .text_color(c.dim)
                        .hover(|h| h.bg(c.wash).text_color(c.red)),
                    );
                }

                row()
                    .h(px(38.))
                    .w_full()
                    .px_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(c.line)
                    .justify_between()
                    .child(left)
                    .child(right)
            }
            ToneBar::Default => {
                let mut swatches = row().gap_1();
                for (tone, hand) in TONE_HANDS.iter().enumerate() {
                    let tone = tone as u8;
                    let on = self.emoji_picker.skin_tone == tone;
                    swatches = swatches.child(
                        btn_plain(
                            cx,
                            ("emo-def-tone", usize::from(tone)),
                            div()
                                .text_size(px(16.))
                                .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                    d.font_family(f)
                                })
                                .child(*hand),
                            move |s, _, cx| {
                                let lang = s.db.settings.language.clone();
                                s.emoji_picker.set_skin_tone(tone, &lang, cx);
                                cx.notify();
                            },
                        )
                        .size(px(28.))
                        .px_0()
                        .rounded(px(7.))
                        .when(on, |b| b.bg(c.peach).hover(|h| h.opacity(0.82)))
                        .when(!on, |b| b.hover(|h| h.bg(c.wash))),
                    );
                }
                row()
                    .h(px(38.))
                    .w_full()
                    .px_3()
                    .border_t_1()
                    .border_color(c.line)
                    .justify_between()
                    .child(
                        self.caption(self.t("Odcień", "Skin tone"))
                            .text_size(px(12.)),
                    )
                    .child(swatches)
                    .child(
                        btn(
                            cx,
                            "emo-tone-close",
                            icon(I::X).size(px(14.)),
                            |s, _, cx| {
                                s.emoji_picker.tone_bar = ToneBar::Closed;
                                cx.notify();
                            },
                        )
                        .size(px(26.))
                        .px_0()
                        .text_color(c.dim),
                    )
            }
            ToneBar::Entry(entry_idx) => {
                let entry = &cat.entries[entry_idx];
                let mut swatches = row().gap_1();
                for tone in 0..=5u8 {
                    let glyph = entry.variant(tone);
                    swatches = swatches.child(
                        btn_plain(
                            cx,
                            ("emo-var-tone", usize::from(tone)),
                            div()
                                .text_size(px(18.))
                                .when_some(self.emoji_picker.font_family.clone(), |d, f| {
                                    d.font_family(f)
                                })
                                .child(glyph),
                            move |s, w, cx| {
                                s.select_emoji(glyph, w, cx);
                            },
                        )
                        .size(px(30.))
                        .px_0()
                        .rounded(px(7.))
                        .hover(|h| h.bg(c.wash)),
                    );
                }
                row()
                    .h(px(38.))
                    .w_full()
                    .px_3()
                    .border_t_1()
                    .border_color(c.line)
                    .justify_between()
                    .child(swatches)
                    .child(
                        btn(cx, "emo-var-close", icon(I::X).size(px(14.)), |s, _, cx| {
                            s.emoji_picker.tone_bar = ToneBar::Closed;
                            cx.notify();
                        })
                        .size(px(26.))
                        .px_0()
                        .text_color(c.dim),
                    )
            }
        };

        let card = col()
            .id("emoji-popover")
            .w(px(POPOVER_WIDTH))
            .bg(c.paper)
            .text_color(c.ink)
            .rounded(px(14.))
            .border_1()
            .border_color(c.line)
            .shadow_xl()
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(top)
            .child(grid_area)
            .child(footer);

        deferred(
            div()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| {
                        cx.stop_propagation();
                        s.close_emoji_picker(w, cx);
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|s, _, w, cx| {
                        cx.stop_propagation();
                        s.close_emoji_picker(w, cx);
                        cx.notify();
                    }),
                )
                .child(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .when_some(self.emoji_picker.trigger_bounds.get(), |a, bounds| {
                            a.attach(bounds, Anchor::BottomLeft)
                        })
                        .offset(point(px(0.), px(6.)))
                        .snap_to_window_with_margin(px(12.))
                        .child(motion::appear(card, "emoji-entrance", -5.)),
                ),
        )
        .with_priority(10)
    }
}

#[cfg(test)]
mod tests {
    use super::{catalog, resolve_entry, search_entries};

    #[test]
    fn catalog_parses_all_groups_and_tones() {
        let cat = catalog();
        assert_eq!(cat.entries.len(), 1898);
        for g in &cat.groups {
            assert!(!g.is_empty());
        }
        for e in &cat.entries {
            assert!(!e.emoji.is_empty());
            assert!(!e.en_name.is_empty());
            assert!(!e.pl_name.is_empty());
        }
        let wave = resolve_entry("👋🏽").expect("toned waving hand resolves");
        assert_eq!(wave.emoji, "👋");
        assert_eq!(wave.display(0), "👋");
        assert_eq!(wave.display(3), "👋🏽");
        assert_eq!(resolve_entry("❤").map(|e| e.emoji), Some("❤️"));
    }

    #[test]
    fn search_supports_polish_diacritic_folding_and_english() {
        let cat = catalog();

        let turtle = search_entries("zolw", "pl");
        assert!(turtle.iter().any(|&i| cat.entries[i].emoji == "🐢"));

        let sun = search_entries("slonce", "pl");
        assert!(sun.iter().any(|&i| cat.entries[i].emoji == "☀️"));

        let cat_pl = search_entries("kot", "pl");
        assert!(!cat_pl.is_empty());
        assert!(cat.entries[cat_pl[0]].search_pl.contains("kot"));

        let rocket_en = search_entries("rocket", "pl");
        assert_eq!(cat.entries[rocket_en[0]].emoji, "🚀");

        let multi = search_entries("czerwone serce", "pl");
        assert_eq!(cat.entries[multi[0]].emoji, "❤️");
    }
}
