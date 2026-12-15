//! Receive native Wayland tablet input on the GPUI window's Wayland connection.

use super::TabletSample;
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Window, point, px,
};
use raw_window_handle::{
    HasDisplayHandle as _, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2 as manager, zwp_tablet_pad_group_v2 as pad_group,
    zwp_tablet_pad_ring_v2 as pad_ring, zwp_tablet_pad_strip_v2 as pad_strip,
    zwp_tablet_pad_v2 as pad, zwp_tablet_seat_v2 as tablet_seat, zwp_tablet_tool_v2 as tool,
    zwp_tablet_v2 as tablet,
};

thread_local! {
    static TABLET_SAMPLE: Cell<Option<TabletSample>> = const { Cell::new(None) };
}

pub(super) fn dispatch_sample() -> Option<TabletSample> {
    TABLET_SAMPLE.get()
}

pub fn install<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    let Some(tablet) = WaylandTablet::new(window) else {
        return;
    };
    let tablet = Rc::new(RefCell::new(Some(tablet)));
    gpui::App::on_app_quit(cx, {
        let tablet = Rc::downgrade(&tablet);
        move |_| {
            if let Some(tablet) = tablet.upgrade() {
                tablet.borrow_mut().take();
            }
            async {}
        }
    })
    .detach();

    cx.spawn_in(window, async move |_, cx| {
        let mut inputs = Vec::new();
        loop {
            let Ok(Some(interval)) = cx.update(|window, cx| {
                let interval = {
                    let mut tablet = tablet.borrow_mut();
                    let tablet = tablet.as_mut()?;
                    tablet.read_pending().ok()?;
                    std::mem::swap(&mut tablet.state.inputs, &mut inputs);
                    tablet.poll_interval()
                };
                for input in inputs.drain(..) {
                    input.dispatch(window, cx);
                }
                Some(interval)
            }) else {
                tablet.borrow_mut().take();
                break;
            };
            cx.background_executor().timer(interval).await;
        }
    })
    .detach();
}

struct WaylandTablet {
    connection: Connection,
    queue: EventQueue<TabletState>,
    state: TabletState,
}

impl WaylandTablet {
    fn new(window: &Window) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(surface) =
            HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // GPUI's Wayland platform owns this display through app shutdown. The window
        // task and on_app_quit callback drop the guest queue before the platform exits.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        connection.flush().ok()?;
        Some(Self {
            connection,
            queue,
            state: TabletState {
                surface: surface.surface.as_ptr() as usize,
                manager: None,
                seats: HashMap::new(),
                tablets: HashMap::new(),
                tools: HashMap::new(),
                inputs: Vec::new(),
            },
        })
    }

    fn read_pending(&mut self) -> anyhow::Result<()> {
        // GPUI already reads the shared socket. Dispatch only this guest queue.
        if self.queue.dispatch_pending(&mut self.state)? > 0 {
            let _ = self.connection.flush();
        }
        Ok(())
    }

    fn poll_interval(&self) -> Duration {
        if self.state.tools.values().any(|(_, tool)| tool.in_proximity) {
            Duration::from_millis(8)
        } else if self.state.tablets.is_empty() {
            Duration::from_millis(80)
        } else {
            Duration::from_millis(16)
        }
    }
}

impl Drop for WaylandTablet {
    fn drop(&mut self) {
        for (_, (tool, _)) in self.state.tools.drain() {
            tool.destroy();
        }
        for (_, tablet) in self.state.tablets.drain() {
            tablet.destroy();
        }
        for (_, seat) in self.state.seats.drain() {
            seat.release();
        }
        if let Some((_, manager)) = self.state.manager.take() {
            manager.destroy();
        }
        let _ = self.connection.flush();
    }
}

struct Seat {
    seat: wl_seat::WlSeat,
    tablet: Option<tablet_seat::ZwpTabletSeatV2>,
}

impl Seat {
    fn release(self) {
        if let Some(tablet) = self.tablet {
            tablet.destroy();
        }
        self.seat.release();
    }

    fn attach(&mut self, manager: &manager::ZwpTabletManagerV2, queue: &QueueHandle<TabletState>) {
        self.tablet = Some(manager.get_tablet_seat(&self.seat, queue, ()));
    }
}

struct TabletState {
    surface: usize,
    manager: Option<(u32, manager::ZwpTabletManagerV2)>,
    seats: HashMap<u32, Seat>,
    tablets: HashMap<ObjectId, tablet::ZwpTabletV2>,
    tools: HashMap<ObjectId, (tool::ZwpTabletToolV2, ToolState)>,
    inputs: Vec<TabletInput>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for TabletState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_seat" && version >= 5 => {
                let mut seat = Seat {
                    seat: registry.bind(name, 5, queue, ()),
                    tablet: None,
                };
                if let Some((_, manager)) = &state.manager {
                    seat.attach(manager, queue);
                }
                state.seats.insert(name, seat);
            }
            wl_registry::Event::Global {
                name, interface, ..
            } if interface == "zwp_tablet_manager_v2" && state.manager.is_none() => {
                let manager = registry.bind(name, 1, queue, ());
                for seat in state.seats.values_mut() {
                    seat.attach(&manager, queue);
                }
                state.manager = Some((name, manager));
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(seat) = state.seats.remove(&name) {
                    seat.release();
                }
                if state.manager.as_ref().is_some_and(|(id, _)| *id == name)
                    && let Some((_, manager)) = state.manager.take()
                {
                    for seat in state.seats.values_mut() {
                        if let Some(tablet) = seat.tablet.take() {
                            tablet.destroy();
                        }
                    }
                    manager.destroy();
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(TabletState: ignore wl_seat::WlSeat);
delegate_noop!(TabletState: ignore manager::ZwpTabletManagerV2);

impl Dispatch<tablet_seat::ZwpTabletSeatV2, ()> for TabletState {
    wayland_client::event_created_child!(TabletState, tablet_seat::ZwpTabletSeatV2, [
        tablet_seat::EVT_TABLET_ADDED_OPCODE => (tablet::ZwpTabletV2, ()),
        tablet_seat::EVT_TOOL_ADDED_OPCODE => (tool::ZwpTabletToolV2, ()),
        tablet_seat::EVT_PAD_ADDED_OPCODE => (pad::ZwpTabletPadV2, ())
    ]);

    fn event(
        state: &mut Self,
        _: &tablet_seat::ZwpTabletSeatV2,
        event: tablet_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            tablet_seat::Event::TabletAdded { id } => {
                state.tablets.insert(id.id(), id);
            }
            tablet_seat::Event::ToolAdded { id } => {
                state.tools.insert(id.id(), (id, ToolState::default()));
            }
            _ => {}
        }
    }
}

impl Dispatch<tablet::ZwpTabletV2, ()> for TabletState {
    fn event(
        state: &mut Self,
        tablet: &tablet::ZwpTabletV2,
        event: tablet::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let tablet::Event::Removed = event {
            state.tablets.remove(&tablet.id());
            tablet.destroy();
        }
    }
}

// Pad controls are separate from the pen. Release their objects after enumeration.
impl Dispatch<pad::ZwpTabletPadV2, ()> for TabletState {
    wayland_client::event_created_child!(TabletState, pad::ZwpTabletPadV2, [
        pad::EVT_GROUP_OPCODE => (pad_group::ZwpTabletPadGroupV2, ())
    ]);

    fn event(
        _: &mut Self,
        pad: &pad::ZwpTabletPadV2,
        event: pad::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, pad::Event::Done | pad::Event::Removed) {
            pad.destroy();
        }
    }
}

impl Dispatch<pad_group::ZwpTabletPadGroupV2, ()> for TabletState {
    wayland_client::event_created_child!(TabletState, pad_group::ZwpTabletPadGroupV2, [
        pad_group::EVT_RING_OPCODE => (pad_ring::ZwpTabletPadRingV2, ()),
        pad_group::EVT_STRIP_OPCODE => (pad_strip::ZwpTabletPadStripV2, ())
    ]);

    fn event(
        _: &mut Self,
        group: &pad_group::ZwpTabletPadGroupV2,
        event: pad_group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            pad_group::Event::Ring { ring } => ring.destroy(),
            pad_group::Event::Strip { strip } => strip.destroy(),
            pad_group::Event::Done => group.destroy(),
            _ => {}
        }
    }
}
delegate_noop!(TabletState: ignore pad_ring::ZwpTabletPadRingV2);
delegate_noop!(TabletState: ignore pad_strip::ZwpTabletPadStripV2);

impl Dispatch<tool::ZwpTabletToolV2, ()> for TabletState {
    fn event(
        state: &mut Self,
        proxy: &tool::ZwpTabletToolV2,
        event: tool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, tool)) = state.tools.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            tool::Event::Type { tool_type } => {
                tool.sample.is_eraser = tool_type == WEnum::Value(tool::Type::Eraser);
            }
            tool::Event::ProximityIn { surface, .. } => {
                tool.in_proximity = surface.id().as_ptr() as usize == state.surface;
                tool.sample.stylus_active = tool.in_proximity;
            }
            tool::Event::ProximityOut => tool.leave(),
            tool::Event::Down { .. } => tool.sample.tip_down = true,
            tool::Event::Up => tool.sample.tip_down = false,
            tool::Event::Motion { x, y } if tool.in_proximity => {
                tool.position = Some(point(px(x as f32), px(y as f32)));
                tool.moved = true;
            }
            tool::Event::Pressure { pressure } => {
                tool.sample.pressure = Some((pressure as f32 / 65535.0).clamp(0.0, 1.0));
            }
            tool::Event::Tilt { tilt_x, tilt_y } => {
                tool.sample.tilt_x = (tilt_x as f32 / 90.0).clamp(-1.0, 1.0);
                tool.sample.tilt_y = (tilt_y as f32 / 90.0).clamp(-1.0, 1.0);
            }
            tool::Event::Button {
                button,
                state: WEnum::Value(button_state),
                ..
            } => {
                let pressed = button_state == tool::ButtonState::Pressed;
                match button {
                    0x14b => tool.sample.barrel_primary = pressed, // BTN_STYLUS
                    0x14c | 0x149 => tool.sample.barrel_secondary = pressed, // BTN_STYLUS2/3
                    _ => {}
                }
            }
            tool::Event::Frame { .. } => tool.frame(&mut state.inputs),
            tool::Event::Removed => {
                tool.leave();
                tool.frame(&mut state.inputs);
                state.tools.remove(&proxy.id());
                proxy.destroy();
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct ToolState {
    in_proximity: bool,
    position: Option<Point<Pixels>>,
    pressed: Option<MouseButton>,
    moved: bool,
    sample: TabletSample,
}

impl ToolState {
    fn leave(&mut self) {
        self.in_proximity = false;
        self.sample = TabletSample {
            is_eraser: self.sample.is_eraser,
            ..Default::default()
        };
    }

    fn frame(&mut self, inputs: &mut Vec<TabletInput>) {
        let Some(position) = self.position else {
            return;
        };
        let moved = std::mem::take(&mut self.moved);
        let pressed = if !self.in_proximity {
            None
        } else if self.sample.tip_down {
            Some(MouseButton::Left)
        } else if self.sample.barrel_secondary {
            Some(MouseButton::Middle)
        } else if self.sample.barrel_primary {
            Some(MouseButton::Right)
        } else {
            None
        };

        let mut push = |kind| {
            inputs.push(TabletInput {
                kind,
                position,
                sample: self.sample,
            })
        };
        if self.pressed == pressed {
            if self.in_proximity {
                push(InputKind::Move(pressed));
            }
        } else {
            if let Some(button) = self.pressed {
                if self.in_proximity && moved {
                    push(InputKind::Move(Some(button)));
                }
                push(InputKind::Up(button));
            }
            if let Some(button) = pressed {
                push(InputKind::Down(button));
            }
            self.pressed = pressed;
        }
        if !self.in_proximity {
            push(InputKind::Exit);
            self.position = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputKind {
    Down(MouseButton),
    Move(Option<MouseButton>),
    Up(MouseButton),
    Exit,
}

struct TabletInput {
    kind: InputKind,
    position: Point<Pixels>,
    sample: TabletSample,
}

impl TabletInput {
    fn dispatch(self, window: &mut Window, cx: &mut gpui::App) {
        let modifiers = window.modifiers();
        let position = self.position;
        let event = match self.kind {
            InputKind::Down(button) => PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            InputKind::Move(pressed_button) => PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button,
                modifiers,
            }),
            InputKind::Up(button) => PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count: 1,
            }),
            InputKind::Exit => PlatformInput::MouseExited(MouseExitEvent {
                position,
                pressed_button: None,
                modifiers,
            }),
        };
        let previous = TABLET_SAMPLE.replace(Some(self.sample));
        window.dispatch_event(event, cx);
        TABLET_SAMPLE.set(previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_contact_draws_with_pressure_without_a_mouse_button_event() {
        let start = point(px(120.0), px(90.0));
        let end = point(px(140.0), px(100.0));
        let mut tool = ToolState {
            in_proximity: true,
            position: Some(start),
            sample: TabletSample {
                stylus_active: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut inputs = Vec::new();

        tool.frame(&mut inputs);
        tool.sample.tip_down = true;
        tool.sample.pressure = Some(0.25);
        tool.frame(&mut inputs);
        tool.position = Some(end);
        tool.sample.pressure = Some(0.75);
        tool.frame(&mut inputs);
        tool.sample.tip_down = false;
        tool.frame(&mut inputs);

        assert_eq!(
            inputs.iter().map(|input| input.kind).collect::<Vec<_>>(),
            [
                InputKind::Move(None),
                InputKind::Down(MouseButton::Left),
                InputKind::Move(Some(MouseButton::Left)),
                InputKind::Up(MouseButton::Left),
            ]
        );
        assert_eq!(inputs[1].position, start);
        assert_eq!(inputs[1].sample.pressure, Some(0.25));
        assert_eq!(inputs[2].position, end);
        assert_eq!(inputs[2].sample.pressure, Some(0.75));
    }

    #[test]
    fn proximity_loss_releases_the_tip_once_and_clears_its_position() {
        let mut tool = ToolState {
            in_proximity: true,
            position: Some(point(px(120.0), px(90.0))),
            sample: TabletSample {
                tip_down: true,
                is_eraser: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut inputs = Vec::new();

        tool.frame(&mut inputs);
        assert!(inputs[0].sample.is_eraser);
        inputs.clear();

        tool.leave();
        tool.frame(&mut inputs);
        tool.frame(&mut inputs);

        assert_eq!(
            inputs.iter().map(|input| input.kind).collect::<Vec<_>>(),
            [InputKind::Up(MouseButton::Left), InputKind::Exit]
        );
        assert!(tool.position.is_none());
        assert!(!tool.sample.tip_down);
    }
}
