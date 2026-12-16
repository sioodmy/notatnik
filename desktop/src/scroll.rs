use anyhow::{Context as _, Result};
use gpui::{
    App, DispatchPhase, Global, IntoElement, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource,
    Styled, canvas, point,
};
use std::{cell::Cell, io::Write as _, path::PathBuf};

pub const SPEEDS: [(u16, &str); 6] = [
    (50, "0.5×"),
    (100, "1×"),
    (150, "1.5×"),
    (200, "2×"),
    (250, "2.5×"),
    (300, "3×"),
];
const DEFAULT_SPEED: u16 = 100;

pub struct Scrolling {
    speed: u16,
    redispatching: Cell<bool>,
}

impl Global for Scrolling {}

impl Scrolling {
    fn path() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("", "", "Notatnik")
            .context("Missing settings directory")?;
        Ok(dirs.config_local_dir().join("scroll-speed.json"))
    }

    pub fn load() -> Self {
        let speed = Self::path()
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|speed| SPEEDS.iter().any(|(value, _)| value == speed))
            .unwrap_or(DEFAULT_SPEED);
        Self {
            speed,
            redispatching: Cell::new(false),
        }
    }

    pub fn speed(cx: &App) -> u16 {
        cx.global::<Self>().speed
    }

    pub fn set_speed(speed: u16, cx: &mut App) -> Result<()> {
        let path = Self::path()?;
        let dir = path.parent().expect("settings path has a parent");
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec(&speed)?)?;
        file.persist(path)?;
        cx.global_mut::<Self>().speed = speed;
        Ok(())
    }

    fn adjusted_event(&self, event: &ScrollEvent) -> Option<ScrollEvent> {
        if self.speed == DEFAULT_SPEED
            || self.redispatching.get()
            || event.source != ScrollSource::Pointer
            || event.modifiers.control
            || event.modifiers.platform
        {
            return None;
        }
        let factor = f32::from(self.speed) / f32::from(DEFAULT_SPEED);
        let mut event = event.clone();
        event.delta = match event.delta {
            ScrollDelta::Pixels(delta) => {
                ScrollDelta::Pixels(point(delta.x * factor, delta.y * factor))
            }
            ScrollDelta::Lines(delta) => {
                ScrollDelta::Lines(point(delta.x * factor, delta.y * factor))
            }
        };
        Some(event)
    }
}

pub fn capture() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, (), window, _| {
            window.on_mouse_event(|event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let Some(event) = cx.global::<Scrolling>().adjusted_event(event) else {
                    return;
                };
                cx.stop_propagation();
                // GPUI takes the frame's listeners out during dispatch. Replay the
                // adjusted event after those listeners have been restored.
                window.defer(cx, move |window, cx| {
                    cx.global::<Scrolling>().redispatching.set(true);
                    window.dispatch_event(PlatformInput::Scroll(event), cx);
                    cx.global::<Scrolling>().redispatching.set(false);
                });
            });
        },
    )
    .absolute()
}
