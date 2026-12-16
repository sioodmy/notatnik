use crate::Panel;
use gpui::{Animation, AnimationExt, Div, ElementId, EntityId, IntoElement, Styled, px};
use std::time::{Duration, Instant};

const PAGE: Duration = Duration::from_millis(240);
const RAIL: Duration = Duration::from_millis(280);
const POPOVER: Duration = Duration::from_millis(150);
const DIALOG_IN: Duration = Duration::from_millis(205);
const DIALOG_OUT: Duration = Duration::from_millis(145);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Library(u64),
    Home,
    Inbox(u64),
    Calendar,
    Note(EntityId),
    Pdf(u64),
}

impl Page {
    fn offset(self) -> f32 {
        match self {
            Self::Note(_) | Self::Pdf(_) => 18.,
            Self::Library(_) | Self::Calendar | Self::Home | Self::Inbox(_) => -10.,
        }
    }

    pub fn is_library(self) -> bool {
        matches!(
            self,
            Self::Library(_) | Self::Calendar | Self::Home | Self::Inbox(_)
        )
    }
}

#[derive(Default)]
pub struct Navigation {
    page: Option<Page>,
    panel: Panel,
    page_enter: Option<Instant>,
    panel_enter: Option<Instant>,
    sidebar: Tween,
    scrim: Tween,
    page_vertical: bool,
}

pub struct Frame {
    pub sidebar: f32,
    pub scrim: f32,
    pub panel_enter: f32,
    pub animating: bool,
    page_enter: f32,
    page_offset: f32,
    page_vertical: bool,
}

impl Navigation {
    pub fn frame(
        &mut self,
        page: Page,
        panel: Panel,
        sidebar: bool,
        reduce_motion: bool,
        now: Instant,
    ) -> Frame {
        if self.page != Some(page) {
            self.page_enter = self.page.map(|_| now);
            // Sidebar screens share one vertical stack; notes and PDFs still slide in sideways.
            self.page_vertical = self
                .page
                .is_some_and(|previous| previous.is_library() && page.is_library());
            self.page = Some(page);
        }
        if self.panel != panel {
            self.panel_enter = (panel != Panel::None).then_some(now);
            self.panel = panel;
        }
        if reduce_motion {
            self.page_enter = None;
            self.panel_enter = None;
        }
        let sidebar = self.sidebar.update(sidebar, now, RAIL, reduce_motion);
        let has_dialog = panel != Panel::None;
        let scrim = self.scrim.update(
            has_dialog,
            now,
            if has_dialog { DIALOG_IN } else { DIALOG_OUT },
            reduce_motion,
        );
        let page_enter = enter_progress(&mut self.page_enter, now, PAGE);
        let panel_enter = enter_progress(&mut self.panel_enter, now, DIALOG_IN);
        Frame {
            sidebar,
            scrim,
            page_enter,
            panel_enter,
            page_offset: if self.page_vertical {
                12.
            } else {
                page.offset()
            },
            page_vertical: self.page_vertical,
            animating: self.sidebar.started.is_some()
                || self.scrim.started.is_some()
                || self.page_enter.is_some()
                || self.panel_enter.is_some(),
        }
    }
}

impl Frame {
    pub fn page(&self, view: Div, rail_offset: f32) -> Div {
        let remaining = 1. - self.page_enter;
        let view = if self.page_vertical {
            view.relative()
                .left(px(rail_offset))
                .top(px(self.page_offset * remaining))
        } else {
            view.relative()
                .left(px(rail_offset + self.page_offset * remaining))
        };
        view.opacity(1. - 0.26 * remaining)
    }
}

#[derive(Default)]
struct Tween {
    started: Option<Instant>,
    duration: Duration,
    from: f32,
    target: Option<f32>,
}

impl Tween {
    fn update(&mut self, visible: bool, now: Instant, duration: Duration, snap: bool) -> f32 {
        let target = if visible { 1. } else { 0. };
        if snap || self.target.is_none() {
            self.target = Some(target);
            self.started = None;
            return target;
        }
        if self.target != Some(target) {
            // Reverse from the position currently on screen, even during rapid toggles.
            self.from = self.value(now);
            self.target = Some(target);
            self.duration = duration.mul_f32((target - self.from).abs().sqrt());
            self.started = (self.duration > Duration::ZERO).then_some(now);
        }
        let value = self.value(now);
        if value == target {
            self.started = None;
        }
        value
    }

    fn value(&self, now: Instant) -> f32 {
        let target = self.target.unwrap_or_default();
        let Some(started) = self.started else {
            return target;
        };
        let t = progress(started, now, self.duration);
        if t >= 1. {
            target
        } else {
            self.from + (target - self.from) * t
        }
    }
}

fn enter_progress(started: &mut Option<Instant>, now: Instant, duration: Duration) -> f32 {
    let t = started.map_or(1., |start| progress(start, now, duration));
    if t >= 1. {
        *started = None;
    }
    t
}

fn ease(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn progress(started: Instant, now: Instant, duration: Duration) -> f32 {
    ease((now.duration_since(started).as_secs_f32() / duration.as_secs_f32()).min(1.))
}

/// A short entrance for content mounted in normal layout, such as a dock or drawer.
pub fn appear<E: IntoElement + Styled + 'static>(
    view: E,
    id: impl Into<ElementId>,
    distance: f32,
) -> impl IntoElement {
    view.with_animation(
        id,
        Animation::new(POPOVER).with_easing(ease),
        move |view, t| {
            view.relative()
                .top(px(distance * (1. - t)))
                .opacity(0.52 + 0.48 * t)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_reverses_without_resetting_its_position() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        let library = Page::Library(0);
        let pdf = Page::Pdf(1);
        assert_eq!(
            nav.frame(library, Panel::None, true, false, now).sidebar,
            1.
        );
        nav.frame(pdf, Panel::None, false, false, now);
        let halfway = now + RAIL / 2;
        let closing = nav.frame(pdf, Panel::None, false, false, halfway);
        let reopening = nav.frame(library, Panel::None, true, false, halfway);
        assert!(closing.sidebar > 0. && closing.sidebar < 1.);
        assert_eq!(reopening.sidebar, closing.sidebar);
        let settled = nav.frame(library, Panel::None, true, false, halfway + RAIL);
        assert_eq!(settled.sidebar, 1.);
        assert!(!settled.animating);
    }

    #[test]
    fn sidebar_page_transitions_move_vertically_and_notes_keep_sideways() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        let home = Page::Home;
        nav.frame(home, Panel::None, true, false, now);
        let library = nav.frame(Page::Library(1), Panel::None, true, false, now);
        assert!(library.page_vertical);
        assert_eq!(library.page_offset, 12.);
        let calendar = nav.frame(Page::Calendar, Panel::None, true, false, now);
        assert!(calendar.page_vertical);
        let pdf = nav.frame(Page::Pdf(1), Panel::None, true, false, now);
        assert!(!pdf.page_vertical);
        assert_eq!(pdf.page_offset, 18.);
        let back = nav.frame(Page::Library(1), Panel::None, true, false, now);
        assert!(!back.page_vertical);
        assert_eq!(back.page_offset, -10.);
    }

    #[test]
    fn dismissed_search_scrim_fades_and_reduce_motion_settles_immediately() {
        let now = Instant::now();
        let mut nav = Navigation::default();
        let page = Page::Library(0);
        nav.frame(page, Panel::None, true, false, now);
        nav.frame(page, Panel::Search, true, false, now);
        let opened_at = now + DIALOG_IN;
        let opened = nav.frame(page, Panel::Search, true, false, opened_at);
        assert_eq!(opened.scrim, 1.);
        assert!(!opened.animating);
        let dismissed = nav.frame(page, Panel::None, true, false, opened_at);
        assert_eq!(dismissed.scrim, 1.);
        assert!(dismissed.animating);
        let settled = nav.frame(page, Panel::None, false, true, opened_at);
        assert_eq!(settled.scrim, 0.);
        assert_eq!(settled.sidebar, 0.);
        assert!(!settled.animating);
    }
}
