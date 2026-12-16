//! Cross-platform graphics tablet (Wacom, Huion, XP-Pen, etc.) stylus bridge.
//!
//! Native Wayland tablet events carry position, contact, pressure, and tilt.
//! For tablets presented as a pointer, Linux reads pressure and tilt from evdev
//! when accessible or from XInput2. The ink engine uses velocity when pressure
//! is unavailable.

#[cfg(target_os = "linux")]
pub mod wayland;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default)]
pub struct TabletSample {
    /// Normalized hardware stylus pressure in `0.0..=1.0`, if a stylus is active.
    pub pressure: Option<f32>,
    /// Normalized X tilt in `-1.0..=1.0`.
    pub tilt_x: f32,
    /// Normalized Y tilt in `-1.0..=1.0`.
    pub tilt_y: f32,
    /// True when the stylus is flipped to its eraser end (`BTN_TOOL_RUBBER` / X11 eraser device).
    pub is_eraser: bool,
    /// True when a hardware stylus is currently in proximity or sent a fresh event.
    pub stylus_active: bool,
    /// True when the stylus tip is physically touching the tablet surface.
    pub tip_down: bool,
    /// Primary stylus barrel button (`BTN_STYLUS`).
    pub barrel_primary: bool,
    /// Secondary stylus barrel button (`BTN_STYLUS2`).
    pub barrel_secondary: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StylusAction {
    None,
    Erase,
    Pan,
    Pen,
    Select,
    Lasso,
}

impl StylusAction {
    pub fn tool(self) -> Option<super::model::ToolKind> {
        use super::model::ToolKind;
        match self {
            Self::None => None,
            Self::Erase => Some(ToolKind::Eraser),
            Self::Pan => Some(ToolKind::Hand),
            Self::Pen => Some(ToolKind::Pen),
            Self::Select => Some(ToolKind::Select),
            Self::Lasso => Some(ToolKind::MagicLasso),
        }
    }
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StylusBindings {
    pub primary: StylusAction,
    pub secondary: StylusAction,
}

impl Default for StylusBindings {
    fn default() -> Self {
        Self {
            primary: StylusAction::Erase,
            secondary: StylusAction::Pan,
        }
    }
}

impl StylusBindings {
    pub fn action(self, sample: TabletSample) -> Option<StylusAction> {
        if sample.barrel_secondary {
            Some(self.secondary)
        } else if sample.barrel_primary {
            Some(self.primary)
        } else {
            None
        }
    }

    fn path() -> anyhow::Result<std::path::PathBuf> {
        let dirs = directories::ProjectDirs::from("", "", "Notatnik")
            .ok_or_else(|| anyhow::anyhow!("Brak katalogu ustawień"))?;
        Ok(dirs.config_local_dir().join("stylus.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(self) -> anyhow::Result<()> {
        use std::io::Write as _;
        let path = Self::path()?;
        let dir = path.parent().expect("settings path has a parent");
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec(&self)?)?;
        file.persist(path)?;
        Ok(())
    }
}

#[derive(Default)]
struct TabletShared {
    pressure_bits: AtomicU32,
    tilt_x_bits: AtomicU32,
    tilt_y_bits: AtomicU32,
    is_eraser: AtomicBool,
    in_proximity: AtomicBool,
    tip_down: AtomicBool,
    barrel_primary: AtomicBool,
    barrel_secondary: AtomicBool,
    last_event_ms: AtomicU64,
    connected_devices: AtomicU32,
}

impl TabletShared {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn store_f32(slot: &AtomicU32, val: f32) {
        slot.store(val.to_bits(), Ordering::Relaxed);
    }

    fn load_f32(slot: &AtomicU32) -> f32 {
        f32::from_bits(slot.load(Ordering::Relaxed))
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn touch_timestamp(&self) {
        self.last_event_ms.store(Self::now_ms(), Ordering::Release);
    }
}

pub struct TabletMonitor {
    shared: &'static TabletShared,
}

impl TabletMonitor {
    /// Start (once) and return the process-wide graphics tablet monitor.
    pub fn global() -> &'static Self {
        static MONITOR: OnceLock<TabletMonitor> = OnceLock::new();
        static SHARED: OnceLock<TabletShared> = OnceLock::new();
        MONITOR.get_or_init(|| {
            let shared = SHARED.get_or_init(TabletShared::default);
            #[cfg(target_os = "linux")]
            linux::spawn_tablet_listeners(shared);
            TabletMonitor { shared }
        })
    }

    /// Number of hardware graphics tablet devices currently detected by the OS backend.
    #[allow(dead_code)]
    pub fn detected_device_count(&self) -> u32 {
        self.shared.connected_devices.load(Ordering::Relaxed)
    }

    /// Lock-free snapshot of the current hardware stylus state.
    pub fn sample(&self) -> TabletSample {
        #[cfg(target_os = "linux")]
        if let Some(sample) = wayland::dispatch_sample() {
            return sample;
        }
        let last_ms = self.shared.last_event_ms.load(Ordering::Acquire);
        if last_ms == 0 {
            return TabletSample::default();
        }
        let now = TabletShared::now_ms();
        let age_ms = now.saturating_sub(last_ms);
        let in_prox = self.shared.in_proximity.load(Ordering::Relaxed);

        // If the pen left proximity or hasn't reported in >350ms, treat input as mouse.
        if !in_prox && age_ms > 180 {
            return TabletSample::default();
        }
        if age_ms > 1200 {
            return TabletSample::default();
        }

        let raw_p = TabletShared::load_f32(&self.shared.pressure_bits);
        let tip_down = self.shared.tip_down.load(Ordering::Relaxed) || raw_p > 0.002;
        let pressure = if raw_p.is_finite() && raw_p > 0.0005 {
            Some(raw_p.clamp(0.0, 1.0))
        } else if tip_down {
            Some(0.05)
        } else {
            None
        };
        let tilt_x = TabletShared::load_f32(&self.shared.tilt_x_bits).clamp(-1.0, 1.0);
        let tilt_y = TabletShared::load_f32(&self.shared.tilt_y_bits).clamp(-1.0, 1.0);

        TabletSample {
            pressure,
            tilt_x: if tilt_x.is_finite() { tilt_x } else { 0.0 },
            tilt_y: if tilt_y.is_finite() { tilt_y } else { 0.0 },
            is_eraser: self.shared.is_eraser.load(Ordering::Relaxed),
            stylus_active: true,
            tip_down,
            barrel_primary: self.shared.barrel_primary.load(Ordering::Relaxed),
            barrel_secondary: self.shared.barrel_secondary.load(Ordering::Relaxed),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::TabletShared;
    use std::collections::{HashMap, HashSet};
    use std::ffi::CString;
    use std::fs;
    use std::mem;
    use std::os::fd::RawFd;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    // Linux input event constants (<linux/input-event-codes.h>)
    const EV_SYN: u16 = 0x00;
    const EV_KEY: u16 = 0x01;
    const EV_ABS: u16 = 0x03;

    const ABS_PRESSURE: u16 = 0x18;
    const ABS_TILT_X: u16 = 0x1a;
    const ABS_TILT_Y: u16 = 0x1b;

    const BTN_TOOL_PEN: u16 = 0x140;
    const BTN_TOOL_RUBBER: u16 = 0x141;
    const BTN_TOOL_BRUSH: u16 = 0x142;
    const BTN_TOOL_PENCIL: u16 = 0x143;
    const BTN_TOOL_AIRBRUSH: u16 = 0x144;
    const BTN_TOUCH: u16 = 0x14a;
    const BTN_STYLUS: u16 = 0x14b;
    const BTN_STYLUS2: u16 = 0x14c;
    const BTN_STYLUS3: u16 = 0x149;

    const KEY_MAX: usize = 0x2ff;
    const ABS_MAX: usize = 0x3f;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct InputAbsInfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct InputEvent {
        tv_sec: libc::time_t,
        tv_usec: libc::suseconds_t,
        type_: u16,
        code: u16,
        value: i32,
    }

    const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> libc::c_ulong {
        ((dir as libc::c_ulong) << 30)
            | ((size as libc::c_ulong) << 16)
            | ((ty as libc::c_ulong) << 8)
            | (nr as libc::c_ulong)
    }

    const IOC_READ: u32 = 2;

    const fn eviocgbit(ev: u8, len: usize) -> libc::c_ulong {
        ioc(IOC_READ, b'E', 0x20 + ev, len)
    }

    const fn eviocgabs(abs: u8) -> libc::c_ulong {
        ioc(IOC_READ, b'E', 0x40 + abs, mem::size_of::<InputAbsInfo>())
    }

    fn test_bit(bits: &[u8], bit: usize) -> bool {
        let idx = bit / 8;
        idx < bits.len() && (bits[idx] & (1u8 << (bit % 8))) != 0
    }

    struct EvdevTablet {
        fd: RawFd,
        path: String,
        pressure_min: f32,
        pressure_max: f32,
        tilt_x_range: Option<(f32, f32)>,
        tilt_y_range: Option<(f32, f32)>,
        pending_pressure: Option<f32>,
        pending_tilt_x: Option<f32>,
        pending_tilt_y: Option<f32>,
        pending_eraser: Option<bool>,
        pending_prox: Option<bool>,
        pending_tip: Option<bool>,
        pending_b1: Option<bool>,
        pending_b2: Option<bool>,
    }

    impl Drop for EvdevTablet {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.fd);
            }
        }
    }

    fn try_open_evdev_tablet(path: &str) -> Option<EvdevTablet> {
        let cpath = CString::new(path).ok()?;
        let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            return None;
        }

        let mut ev_bits = [0u8; 4];
        let mut abs_bits = [0u8; (ABS_MAX / 8) + 1];
        let mut key_bits = [0u8; (KEY_MAX / 8) + 1];

        let ok_ev =
            unsafe { libc::ioctl(fd, eviocgbit(0, ev_bits.len()) as _, ev_bits.as_mut_ptr()) } >= 0;
        if !ok_ev || !test_bit(&ev_bits, EV_ABS as usize) || !test_bit(&ev_bits, EV_KEY as usize) {
            unsafe { libc::close(fd) };
            return None;
        }

        let ok_abs = unsafe {
            libc::ioctl(
                fd,
                eviocgbit(EV_ABS as u8, abs_bits.len()) as _,
                abs_bits.as_mut_ptr(),
            )
        } >= 0;
        let ok_key = unsafe {
            libc::ioctl(
                fd,
                eviocgbit(EV_KEY as u8, key_bits.len()) as _,
                key_bits.as_mut_ptr(),
            )
        } >= 0;

        let has_pressure = ok_abs && test_bit(&abs_bits, ABS_PRESSURE as usize);
        let has_stylus_btn = ok_key
            && (test_bit(&key_bits, BTN_TOOL_PEN as usize)
                || test_bit(&key_bits, BTN_TOOL_RUBBER as usize)
                || test_bit(&key_bits, BTN_STYLUS as usize));

        if !has_pressure || !has_stylus_btn {
            unsafe { libc::close(fd) };
            return None;
        }

        let mut p_info = InputAbsInfo::default();
        if unsafe { libc::ioctl(fd, eviocgabs(ABS_PRESSURE as u8) as _, &mut p_info) } < 0
            || p_info.maximum <= p_info.minimum
        {
            unsafe { libc::close(fd) };
            return None;
        }

        let tilt_x_range = if test_bit(&abs_bits, ABS_TILT_X as usize) {
            let mut info = InputAbsInfo::default();
            if unsafe { libc::ioctl(fd, eviocgabs(ABS_TILT_X as u8) as _, &mut info) } >= 0
                && info.maximum > info.minimum
            {
                Some((info.minimum as f32, info.maximum as f32))
            } else {
                None
            }
        } else {
            None
        };

        let tilt_y_range = if test_bit(&abs_bits, ABS_TILT_Y as usize) {
            let mut info = InputAbsInfo::default();
            if unsafe { libc::ioctl(fd, eviocgabs(ABS_TILT_Y as u8) as _, &mut info) } >= 0
                && info.maximum > info.minimum
            {
                Some((info.minimum as f32, info.maximum as f32))
            } else {
                None
            }
        } else {
            None
        };

        Some(EvdevTablet {
            fd,
            path: path.to_owned(),
            pressure_min: p_info.minimum as f32,
            pressure_max: p_info.maximum as f32,
            tilt_x_range,
            tilt_y_range,
            pending_pressure: None,
            pending_tilt_x: None,
            pending_tilt_y: None,
            pending_eraser: None,
            pending_prox: None,
            pending_tip: None,
            pending_b1: None,
            pending_b2: None,
        })
    }

    fn scan_evdev_tablets(existing: &mut Vec<EvdevTablet>) {
        let mut known: HashSet<String> = existing.iter().map(|t| t.path.clone()).collect();
        let Ok(entries) = fs::read_dir("/dev/input") else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.starts_with("event") {
                continue;
            }
            let path = format!("/dev/input/{name_str}");
            if known.contains(&path) {
                continue;
            }
            if let Some(tab) = try_open_evdev_tablet(&path) {
                known.insert(path);
                existing.push(tab);
            }
        }
    }

    fn normalize_signed(val: i32, min: f32, max: f32) -> f32 {
        let mid = (min + max) * 0.5;
        let half = ((max - min) * 0.5).max(1.0);
        ((val as f32 - mid) / half).clamp(-1.0, 1.0)
    }

    pub fn spawn_tablet_listeners(shared: &'static TabletShared) {
        static EVDEV_ACTIVE: AtomicBool = AtomicBool::new(false);

        // 1. Linux evdev listener (Wayland + X11 when user has read access to /dev/input/event*)
        let _ = thread::Builder::new()
            .name("notatnik-tablet-evdev".into())
            .spawn(move || {
                let mut tablets: Vec<EvdevTablet> = Vec::new();
                scan_evdev_tablets(&mut tablets);
                EVDEV_ACTIVE.store(!tablets.is_empty(), Ordering::Relaxed);
                if !tablets.is_empty() {
                    shared
                        .connected_devices
                        .store(tablets.len() as u32, Ordering::Relaxed);
                }

                let mut last_scan = Instant::now();
                let mut pollfds: Vec<libc::pollfd> = Vec::new();
                let mut buf = [InputEvent::default(); 64];

                loop {
                    if last_scan.elapsed() >= Duration::from_secs(4) {
                        scan_evdev_tablets(&mut tablets);
                        EVDEV_ACTIVE.store(!tablets.is_empty(), Ordering::Relaxed);
                        if !tablets.is_empty() {
                            shared
                                .connected_devices
                                .store(tablets.len() as u32, Ordering::Relaxed);
                        }
                        last_scan = Instant::now();
                    }

                    if tablets.is_empty() {
                        thread::sleep(Duration::from_millis(1200));
                        continue;
                    }

                    pollfds.clear();
                    for t in &tablets {
                        pollfds.push(libc::pollfd {
                            fd: t.fd,
                            events: libc::POLLIN,
                            revents: 0,
                        });
                    }

                    let rc = unsafe {
                        libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, 800)
                    };
                    if rc <= 0 {
                        continue;
                    }

                    let mut dead_indices = Vec::new();
                    for (idx, pfd) in pollfds.iter().enumerate() {
                        if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                            dead_indices.push(idx);
                            continue;
                        }
                        if (pfd.revents & libc::POLLIN) == 0 {
                            continue;
                        }
                        let tab = &mut tablets[idx];
                        loop {
                            let bytes = unsafe {
                                libc::read(
                                    tab.fd,
                                    buf.as_mut_ptr() as *mut libc::c_void,
                                    mem::size_of_val(&buf),
                                )
                            };
                            if bytes <= 0 {
                                if bytes < 0 {
                                    let err = std::io::Error::last_os_error();
                                    if err.kind() != std::io::ErrorKind::WouldBlock
                                        && err.kind() != std::io::ErrorKind::Interrupted
                                    {
                                        dead_indices.push(idx);
                                    }
                                }
                                break;
                            }
                            let count = (bytes as usize) / mem::size_of::<InputEvent>();
                            for ev in &buf[..count] {
                                match ev.type_ {
                                    EV_ABS => match ev.code {
                                        ABS_PRESSURE => {
                                            let span =
                                                (tab.pressure_max - tab.pressure_min).max(1.0);
                                            let norm = ((ev.value as f32 - tab.pressure_min)
                                                / span)
                                                .clamp(0.0, 1.0);
                                            tab.pending_pressure = Some(norm);
                                        }
                                        ABS_TILT_X => {
                                            if let Some((lo, hi)) = tab.tilt_x_range {
                                                tab.pending_tilt_x =
                                                    Some(normalize_signed(ev.value, lo, hi));
                                            }
                                        }
                                        ABS_TILT_Y => {
                                            if let Some((lo, hi)) = tab.tilt_y_range {
                                                tab.pending_tilt_y =
                                                    Some(normalize_signed(ev.value, lo, hi));
                                            }
                                        }
                                        _ => {}
                                    },
                                    EV_KEY => match ev.code {
                                        BTN_TOOL_PEN | BTN_TOOL_BRUSH | BTN_TOOL_PENCIL
                                        | BTN_TOOL_AIRBRUSH => {
                                            let down = ev.value != 0;
                                            tab.pending_prox = Some(down);
                                            if down {
                                                tab.pending_eraser = Some(false);
                                            } else {
                                                tab.pending_pressure = Some(0.0);
                                                tab.pending_tip = Some(false);
                                            }
                                        }
                                        BTN_TOOL_RUBBER => {
                                            let down = ev.value != 0;
                                            tab.pending_prox = Some(down);
                                            tab.pending_eraser = Some(down);
                                            if !down {
                                                tab.pending_pressure = Some(0.0);
                                                tab.pending_tip = Some(false);
                                            }
                                        }
                                        BTN_TOUCH => {
                                            let down = ev.value != 0;
                                            tab.pending_tip = Some(down);
                                            if !down {
                                                tab.pending_pressure = Some(0.0);
                                            }
                                        }
                                        BTN_STYLUS => tab.pending_b1 = Some(ev.value != 0),
                                        BTN_STYLUS2 | BTN_STYLUS3 => {
                                            tab.pending_b2 = Some(ev.value != 0)
                                        }
                                        _ => {}
                                    },
                                    EV_SYN => {
                                        if let Some(p) = tab.pending_pressure.take() {
                                            TabletShared::store_f32(&shared.pressure_bits, p);
                                        }
                                        if let Some(tx) = tab.pending_tilt_x.take() {
                                            TabletShared::store_f32(&shared.tilt_x_bits, tx);
                                        }
                                        if let Some(ty) = tab.pending_tilt_y.take() {
                                            TabletShared::store_f32(&shared.tilt_y_bits, ty);
                                        }
                                        if let Some(er) = tab.pending_eraser.take() {
                                            shared.is_eraser.store(er, Ordering::Relaxed);
                                        }
                                        if let Some(prox) = tab.pending_prox.take() {
                                            shared.in_proximity.store(prox, Ordering::Relaxed);
                                        }
                                        if let Some(tip) = tab.pending_tip.take() {
                                            shared.tip_down.store(tip, Ordering::Relaxed);
                                        }
                                        if let Some(b1) = tab.pending_b1.take() {
                                            shared.barrel_primary.store(b1, Ordering::Relaxed);
                                        }
                                        if let Some(b2) = tab.pending_b2.take() {
                                            shared.barrel_secondary.store(b2, Ordering::Relaxed);
                                        }
                                        shared.touch_timestamp();
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    if !dead_indices.is_empty() {
                        dead_indices.sort_unstable();
                        dead_indices.dedup();
                        for idx in dead_indices.into_iter().rev() {
                            tablets.remove(idx);
                        }
                        EVDEV_ACTIVE.store(!tablets.is_empty(), Ordering::Relaxed);
                        shared
                            .connected_devices
                            .store(tablets.len() as u32, Ordering::Relaxed);
                    }
                }
            });

        // 2. X11 XInput2 raw tablet listener (100% unprivileged on X11/XWayland when evdev unavailable)
        if std::env::var_os("DISPLAY")
            .as_deref()
            .is_some_and(|v| !v.is_empty())
        {
            let _ = thread::Builder::new()
                .name("notatnik-tablet-xinput2".into())
                .spawn(move || {
                    run_xinput2_listener(shared, &EVDEV_ACTIVE);
                });
        }
    }

    #[derive(Clone, Debug)]
    struct XiTabletDevice {
        pressure_num: u16,
        pressure_min: f64,
        pressure_max: f64,
        tilt_x: Option<(u16, f64, f64)>,
        tilt_y: Option<(u16, f64, f64)>,
        is_eraser: bool,
    }

    fn fp3232_to_f64(v: x11rb::protocol::xinput::Fp3232) -> f64 {
        f64::from(v.integral) + f64::from(v.frac) / (u32::MAX as f64 + 1.0)
    }

    fn valuator_axis_index(mask: &[u32], number: u16) -> Option<usize> {
        let word = (number as usize) / 32;
        let bit = (number as usize) % 32;
        let bits = *mask.get(word)?;
        if (bits & (1u32 << bit)) == 0 {
            return None;
        }
        let leading: u32 = mask.iter().take(word).map(|w| w.count_ones()).sum();
        let before = if bit == 0 {
            0
        } else {
            (bits & ((1u32 << bit) - 1)).count_ones()
        };
        Some((leading + before) as usize)
    }

    fn query_xi_tablet_devices<C: x11rb::connection::Connection>(
        conn: &C,
        atom_pressure: u32,
        atom_tilt_x: u32,
        atom_tilt_y: u32,
    ) -> HashMap<u16, XiTabletDevice> {
        use x11rb::protocol::xinput::{self, ConnectionExt as _};
        let mut out = HashMap::new();
        let Ok(cookie) = conn.xinput_xi_query_device(0u16) else {
            return out;
        };
        let Ok(reply) = cookie.reply() else {
            return out;
        };
        for dev in reply.infos {
            if dev.type_ != xinput::DeviceType::SLAVE_POINTER {
                continue;
            }
            let name = String::from_utf8_lossy(&dev.name).to_lowercase();
            let mut pressure: Option<(u16, f64, f64)> = None;
            let mut tilt_x: Option<(u16, f64, f64)> = None;
            let mut tilt_y: Option<(u16, f64, f64)> = None;
            for cls in &dev.classes {
                if let Some(val) = cls.data.as_valuator() {
                    let lo = fp3232_to_f64(val.min);
                    let hi = fp3232_to_f64(val.max);
                    if hi <= lo {
                        continue;
                    }
                    if val.label == atom_pressure {
                        pressure = Some((val.number, lo, hi));
                    } else if val.label == atom_tilt_x {
                        tilt_x = Some((val.number, lo, hi));
                    } else if val.label == atom_tilt_y {
                        tilt_y = Some((val.number, lo, hi));
                    }
                }
            }
            if let Some((pressure_num, pressure_min, pressure_max)) = pressure {
                let is_eraser = name.contains("eraser") || name.contains("rubber");
                out.insert(
                    dev.deviceid,
                    XiTabletDevice {
                        pressure_num,
                        pressure_min,
                        pressure_max,
                        tilt_x,
                        tilt_y,
                        is_eraser,
                    },
                );
            }
        }
        out
    }

    fn run_xinput2_listener(shared: &'static TabletShared, evdev_active: &'static AtomicBool) {
        use x11rb::connection::Connection;
        use x11rb::protocol::Event;
        use x11rb::protocol::xinput::{self, ConnectionExt as _};
        use x11rb::protocol::xproto::ConnectionExt as _;

        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return;
        };
        let Ok(ver_cookie) = conn.xinput_xi_query_version(2, 2) else {
            return;
        };
        let Ok(ver) = ver_cookie.reply() else {
            return;
        };
        if ver.major_version < 2 {
            return;
        }

        let intern = |name: &[u8]| -> u32 {
            conn.intern_atom(false, name)
                .ok()
                .and_then(|c| c.reply().ok())
                .map_or(0, |r| r.atom)
        };
        let atom_pressure = intern(b"Abs Pressure");
        let atom_tilt_x = intern(b"Abs Tilt X");
        let atom_tilt_y = intern(b"Abs Tilt Y");
        if atom_pressure == 0 {
            return;
        }

        let root = conn.setup().roots[screen_num].root;
        let mask = xinput::XIEventMask::RAW_MOTION
            | xinput::XIEventMask::RAW_BUTTON_PRESS
            | xinput::XIEventMask::RAW_BUTTON_RELEASE
            | xinput::XIEventMask::HIERARCHY;
        let _ = conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: 0, // XIAllDevices (slave device IDs preserved)
                mask: vec![mask],
            }],
        );
        let _ = conn.flush();

        let mut devices = query_xi_tablet_devices(&conn, atom_pressure, atom_tilt_x, atom_tilt_y);
        if !evdev_active.load(Ordering::Relaxed) && !devices.is_empty() {
            shared
                .connected_devices
                .store(devices.len() as u32, Ordering::Relaxed);
        }

        loop {
            let Ok(event) = conn.wait_for_event() else {
                break;
            };
            match event {
                Event::XinputHierarchy(_) => {
                    devices =
                        query_xi_tablet_devices(&conn, atom_pressure, atom_tilt_x, atom_tilt_y);
                    if !evdev_active.load(Ordering::Relaxed) {
                        shared
                            .connected_devices
                            .store(devices.len() as u32, Ordering::Relaxed);
                    }
                }
                Event::XinputRawMotion(ev) => {
                    if evdev_active.load(Ordering::Relaxed) {
                        continue;
                    }
                    let Some(dev) = devices.get(&ev.sourceid) else {
                        continue;
                    };
                    if let Some(idx) = valuator_axis_index(&ev.valuator_mask, dev.pressure_num)
                        && let Some(raw_val) = ev.axisvalues_raw.get(idx)
                    {
                        let v = fp3232_to_f64(*raw_val);
                        let norm = ((v - dev.pressure_min)
                            / (dev.pressure_max - dev.pressure_min).max(1.0))
                        .clamp(0.0, 1.0) as f32;
                        TabletShared::store_f32(&shared.pressure_bits, norm);
                        shared.tip_down.store(norm > 0.002, Ordering::Relaxed);
                    }
                    if let Some((num, lo, hi)) = dev.tilt_x
                        && let Some(idx) = valuator_axis_index(&ev.valuator_mask, num)
                        && let Some(raw_val) = ev.axisvalues_raw.get(idx)
                    {
                        let v = fp3232_to_f64(*raw_val);
                        let mid = (lo + hi) * 0.5;
                        let half = ((hi - lo) * 0.5).max(1.0);
                        TabletShared::store_f32(
                            &shared.tilt_x_bits,
                            ((v - mid) / half).clamp(-1.0, 1.0) as f32,
                        );
                    }
                    if let Some((num, lo, hi)) = dev.tilt_y
                        && let Some(idx) = valuator_axis_index(&ev.valuator_mask, num)
                        && let Some(raw_val) = ev.axisvalues_raw.get(idx)
                    {
                        let v = fp3232_to_f64(*raw_val);
                        let mid = (lo + hi) * 0.5;
                        let half = ((hi - lo) * 0.5).max(1.0);
                        TabletShared::store_f32(
                            &shared.tilt_y_bits,
                            ((v - mid) / half).clamp(-1.0, 1.0) as f32,
                        );
                    }
                    shared.is_eraser.store(dev.is_eraser, Ordering::Relaxed);
                    shared.in_proximity.store(true, Ordering::Relaxed);
                    shared.touch_timestamp();
                }
                Event::XinputRawButtonPress(ev) => {
                    if evdev_active.load(Ordering::Relaxed) {
                        continue;
                    }
                    if let Some(dev) = devices.get(&ev.sourceid) {
                        shared.is_eraser.store(dev.is_eraser, Ordering::Relaxed);
                        shared.in_proximity.store(true, Ordering::Relaxed);
                        if ev.detail == 1 {
                            shared.tip_down.store(true, Ordering::Relaxed);
                        } else if ev.detail == 2 {
                            shared.barrel_primary.store(true, Ordering::Relaxed);
                        } else if ev.detail == 3 {
                            shared.barrel_secondary.store(true, Ordering::Relaxed);
                        }
                        shared.touch_timestamp();
                    }
                }
                Event::XinputRawButtonRelease(ev) => {
                    if evdev_active.load(Ordering::Relaxed) {
                        continue;
                    }
                    if devices.contains_key(&ev.sourceid) {
                        if ev.detail == 1 {
                            shared.tip_down.store(false, Ordering::Relaxed);
                            TabletShared::store_f32(&shared.pressure_bits, 0.0);
                        } else if ev.detail == 2 {
                            shared.barrel_primary.store(false, Ordering::Relaxed);
                        } else if ev.detail == 3 {
                            shared.barrel_secondary.store(false, Ordering::Relaxed);
                        }
                        shared.touch_timestamp();
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_independent_stylus_button_assignments() {
        let bindings: StylusBindings =
            serde_json::from_str(r#"{"primary":"pan","secondary":"select"}"#).unwrap();
        let primary = TabletSample {
            barrel_primary: true,
            ..Default::default()
        };
        let secondary = TabletSample {
            barrel_secondary: true,
            ..Default::default()
        };

        assert!(
            bindings.action(primary).and_then(StylusAction::tool)
                == Some(super::super::model::ToolKind::Hand)
        );
        assert!(
            bindings.action(secondary).and_then(StylusAction::tool)
                == Some(super::super::model::ToolKind::Select)
        );
        assert!(bindings.action(TabletSample::default()).is_none());
    }

    #[test]
    fn default_tablet_sample_is_inactive() {
        let shared = TabletShared::default();
        let mon = TabletMonitor {
            shared: Box::leak(Box::new(shared)),
        };
        let s = mon.sample();
        assert!(!s.stylus_active);
        assert!(s.pressure.is_none());
        assert!(!s.is_eraser);
    }

    #[test]
    fn fresh_hardware_sample_reports_pressure_and_eraser() {
        let shared: &'static TabletShared = Box::leak(Box::new(TabletShared::default()));
        TabletShared::store_f32(&shared.pressure_bits, 0.65);
        TabletShared::store_f32(&shared.tilt_x_bits, 0.25);
        shared.is_eraser.store(true, Ordering::Relaxed);
        shared.in_proximity.store(true, Ordering::Relaxed);
        shared.tip_down.store(true, Ordering::Relaxed);
        shared.touch_timestamp();

        let mon = TabletMonitor { shared };
        let s = mon.sample();
        assert!(s.stylus_active);
        assert!(s.is_eraser);
        assert!(s.tip_down);
        assert!((s.pressure.unwrap() - 0.65).abs() < 1e-4);
        assert!((s.tilt_x - 0.25).abs() < 1e-4);
    }
}
