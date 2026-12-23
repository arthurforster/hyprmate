//! `hyprpointer view`: a live window of a workspace. It only watches.
//!
//! One thread captures and scales, the other draws. The next picture is taken only after the
//! last one was shown, so a hidden viewer costs nothing.

use crate::capture::Mode;
use crate::instance::Instance;
use crate::picture::{Crop, Scaler};
use crate::pump::{Cursor, Feed};
use crate::shm::{Memory, poll_readable};
use crate::sprite;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_keyboard::{self, WlKeyboard},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::{self, WlSurface},
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

const FIRST_SIZE: (u32, u32) = (960, 540);
/// Linux key codes, the same places on nearly every layout.
const KEY_ESC: u32 = 1;
const KEY_Q: u32 = 16;

pub struct Options {
    pub workspace: String,
    pub agent: Option<String>,
    pub fps: f64,
    pub mode: Mode,
}

/// Hand-over from the capturing thread to the window.
#[derive(Default)]
struct Slot {
    /// Size of the window in physical pixels.
    window: (u32, u32),
    pixels: Vec<u8>,
    size: (u32, u32),
    fresh: bool,
    trouble: Option<String>,
    closed: bool,
}

struct Buffer {
    memory: Memory,
    wl: WlBuffer,
    size: (u32, u32),
    busy: bool,
}

struct Ui {
    shm: WlShm,
    surface: WlSurface,
    toplevel: XdgToplevel,
    viewport: Option<WpViewport>,
    qh: QueueHandle<Ui>,
    title: String,
    shown_title: String,
    logical: (u32, u32),
    /// Pending size from the toplevel, applied with the surface's configure.
    wanted: (u32, u32),
    /// In 120ths.
    scale: u32,
    configured: bool,
    waiting_for_frame: bool,
    redraw: bool,
    /// More than the pointer changed.
    all: bool,
    /// Where the pointer is on screen now: left, top, right, bottom.
    pointer: Option<(usize, usize, usize, usize)>,
    quit: bool,
    buffers: Vec<Buffer>,
}

pub fn run(instance: Instance, o: Options) -> Result<(), String> {
    let failed = |e: String| format!("cannot open a window: {e}");
    // The window belongs to the session of the terminal, normally the same as the instance's.
    let connection = match std::env::var_os("WAYLAND_DISPLAY").or(std::env::var_os("WAYLAND_SOCKET")) {
        Some(_) => Connection::connect_to_env().map_err(|e| failed(e.to_string()))?,
        None => {
            let s = UnixStream::connect(instance.wayland_socket()).map_err(|e| failed(e.to_string()))?;
            Connection::from_socket(s).map_err(|e| failed(e.to_string()))?
        }
    };
    let (globals, mut queue) = wayland_client::globals::registry_queue_init::<Ui>(&connection).map_err(|e| failed(e.to_string()))?;
    let qh = queue.handle();
    let need = |e: wayland_client::globals::BindError| failed(e.to_string());
    let compositor: WlCompositor = globals.bind(&qh, 4..=4, ()).map_err(need)?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).map_err(need)?;
    let shell: XdgWmBase = globals.bind(&qh, 1..=1, ()).map_err(need)?;
    let _seat: Option<WlSeat> = globals.bind(&qh, 1..=1, ()).ok();
    let viewporter: Option<WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let fractional: Option<WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, ()).ok();

    let title = match &o.agent {
        Some(a) => format!("{a} (workspace {})", o.workspace),
        None => format!("workspace {}", o.workspace),
    };
    let surface = compositor.create_surface(&qh, ());
    let viewport = viewporter.as_ref().map(|v| v.get_viewport(&surface, &qh, ()));
    if let (Some(f), Some(_)) = (&fractional, &viewport) {
        f.get_fractional_scale(&surface, &qh, ());
    }
    let xdg = shell.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_app_id("hyprpointer".into());
    toplevel.set_min_size(160, 90);
    surface.commit();
    let mut ui = Ui {
        shm,
        surface,
        toplevel,
        viewport,
        qh,
        title,
        shown_title: String::new(),
        logical: FIRST_SIZE,
        wanted: (0, 0),
        scale: 120,
        configured: false,
        waiting_for_frame: false,
        redraw: false,
        all: true,
        pointer: None,
        quit: false,
        buffers: Vec::new(),
    };
    ui.set_title(None);

    let (bell, mut ring) = UnixStream::pair().map_err(|e| e.to_string())?;
    let _ = (bell.set_nonblocking(true), ring.set_nonblocking(true));
    let bell = Arc::new(bell);
    let slot = Arc::new((Mutex::new(Slot { window: ui.physical(), ..Slot::default() }), Condvar::new()));
    let cursor_bell = bell.clone();
    let feed = Feed::new(instance, &o.workspace, o.mode, o.fps, Arc::new(move || drop((&*cursor_bell).write(&[1]))));
    let board = feed.board.clone();
    let shared = slot.clone();
    let worker = std::thread::spawn(move || capture_loop(feed, &shared, &bell));

    let mut picture = (Vec::new(), (0, 0));
    let mut cursor: Option<Cursor> = None;
    let result = loop {
        if let Err(e) = queue.dispatch_pending(&mut ui) {
            break Err(format!("the connection to Hyprland broke: {e}"));
        }
        if ui.quit {
            break Ok(());
        }
        let ready = ui.configured && !ui.waiting_for_frame;
        {
            let mut s = slot.0.lock().unwrap();
            let size = ui.physical();
            if s.window != size {
                s.window = size;
                (ui.redraw, ui.all) = (true, true);
                board.poke();
            }
            if ready && s.fresh {
                std::mem::swap(&mut picture.0, &mut s.pixels);
                picture.1 = s.size;
                s.fresh = false;
                (ui.redraw, ui.all) = (true, true);
                slot.1.notify_all();
            }
            let trouble = s.trouble.clone();
            drop(s);
            ui.set_title(trouble.as_deref());
        }
        let now = board.cursor();
        if now != cursor {
            cursor = now;
            ui.redraw = true;
        }
        if ready && ui.redraw {
            ui.draw(&picture.0, picture.1, cursor.as_ref())?;
        }
        if let Err(e) = connection.flush() {
            break Err(format!("the connection to Hyprland broke: {e}"));
        }
        let Some(guard) = queue.prepare_read() else { continue };
        match poll_readable(&[guard.connection_fd(), ring.as_fd()], Duration::from_secs(5)) {
            Ok(_) => {}
            Err(e) => break Err(e.to_string()),
        }
        let mut sink = [0; 256];
        while ring.read(&mut sink).is_ok_and(|n| n > 0) {}
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => break Err(format!("the connection to Hyprland broke: {e}")),
        }
    };
    slot.0.lock().unwrap().closed = true;
    slot.1.notify_all();
    board.stop();
    let _ = worker.join();
    result
}

fn capture_loop(mut feed: Feed, slot: &(Mutex<Slot>, Condvar), bell: &UnixStream) {
    let mut scaler = Scaler::new();
    let mut pixels = Vec::new();
    let mut scaled_for = (0, 0);
    loop {
        let window = {
            let s = slot.1.wait_while(slot.0.lock().unwrap(), |s| s.fresh && !s.closed).unwrap();
            if s.closed {
                return;
            }
            s.window
        };
        // A new window size needs no new capture, only another scaling.
        let result = if window != scaled_for && feed.frame().is_some() { Ok(true) } else { feed.next() };
        let window = slot.0.lock().unwrap().window;
        let mut s = match (&result, feed.frame()) {
            (Ok(true), Some(f)) => {
                let factor = (window.0 as f64 / f.width as f64).min(window.1 as f64 / f.height as f64);
                let size = (((f.width as f64 * factor).round() as u32).max(1), ((f.height as f64 * factor).round() as u32).max(1));
                pixels.resize(size.0 as usize * size.1 as usize * 4, 0);
                scaler.scale(&f, Crop::full(&f), size.0, size.1, &mut pixels);
                scaled_for = window;
                let mut s = slot.0.lock().unwrap();
                std::mem::swap(&mut s.pixels, &mut pixels);
                (s.size, s.fresh) = (size, true);
                s
            }
            (Ok(_), _) => continue,
            (Err(_), _) => slot.0.lock().unwrap(),
        };
        let trouble = result.err();
        if s.fresh || s.trouble != trouble {
            s.trouble = trouble;
            let _ = (&*bell).write(&[1]);
        }
    }
}

impl Ui {
    /// Window size in physical pixels.
    fn physical(&self) -> (u32, u32) {
        let px = |v: u32| ((v * self.scale + 60) / 120).max(1);
        (px(self.logical.0), px(self.logical.1))
    }

    fn set_title(&mut self, trouble: Option<&str>) {
        let title = match trouble {
            Some(t) => format!("{} - waiting: {t}", self.title),
            None => self.title.clone(),
        };
        if title != self.shown_title {
            self.toplevel.set_title(title.clone());
            self.shown_title = title;
        }
    }

    fn free_buffer(&mut self, size: (u32, u32)) -> Result<Option<usize>, String> {
        self.buffers.retain(|b| {
            let keep = b.size == size || b.busy;
            if !keep {
                b.wl.destroy();
            }
            keep
        });
        if let Some(i) = self.buffers.iter().position(|b| !b.busy) {
            return Ok(Some(i));
        }
        if self.buffers.len() >= 4 {
            return Ok(None);
        }
        let (w, h) = (size.0 as i32, size.1 as i32);
        let memory = Memory::new((w * h * 4) as usize).map_err(|e| format!("shared memory: {e}"))?;
        let pool = self.shm.create_pool(memory.fd(), w * h * 4, &self.qh, ());
        let wl = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &self.qh, ());
        pool.destroy();
        self.buffers.push(Buffer { memory, wl, size, busy: false });
        Ok(Some(self.buffers.len() - 1))
    }

    fn draw(&mut self, pixels: &[u8], picture: (u32, u32), cursor: Option<&Cursor>) -> Result<(), String> {
        let size = self.physical();
        // No free buffer: a release event brings us back here.
        let Some(i) = self.free_buffer(size)? else { return Ok(()) };
        self.redraw = false;
        let buffer = &mut self.buffers[i];
        let out = buffer.memory.bytes_mut();
        let ((ww, wh), (pw, ph)) = ((size.0 as usize, size.1 as usize), (picture.0 as usize, picture.1 as usize));
        let (left, top) = (ww.saturating_sub(pw) / 2, wh.saturating_sub(ph) / 2);
        if (pw, ph) != (ww, wh) {
            out.fill(0);
        }
        let columns = pw.min(ww) * 4;
        for y in 0..ph.min(wh) {
            let to = ((top + y) * ww + left) * 4;
            out[to..to + columns].copy_from_slice(&pixels[y * pw * 4..][..columns]);
        }
        let size = self.scale as f32 / 120.0;
        let pointer = cursor.filter(|_| pw > 0).map(|c| {
            let (x, y) = (left as f64 + c.x * pw as f64, top as f64 + c.y * ph as f64);
            sprite::draw(out, ww, wh, x, y, size, c);
            sprite::bounds(ww, wh, x, y, size, c.pressed)
        });
        let before = std::mem::replace(&mut self.pointer, pointer);
        buffer.busy = true;
        self.surface.attach(Some(&buffer.wl), 0, 0);
        if std::mem::take(&mut self.all) {
            self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        } else {
            for (x0, y0, x1, y1) in [before, pointer].into_iter().flatten() {
                self.surface.damage_buffer(x0 as i32, y0 as i32, x1.saturating_sub(x0) as i32, y1.saturating_sub(y0) as i32);
            }
        }
        if let Some(v) = &self.viewport {
            v.set_destination(self.logical.0 as i32, self.logical.1 as i32);
        }
        self.surface.frame(&self.qh, ());
        self.waiting_for_frame = true;
        self.surface.commit();
        Ok(())
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Ui {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<XdgWmBase, ()> for Ui {
    fn event(_: &mut Self, shell: &XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Ui {
    fn event(ui: &mut Self, xdg: &XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            if ui.wanted.0 > 0 && ui.wanted.1 > 0 {
                ui.logical = ui.wanted;
            }
            ui.configured = true;
            (ui.redraw, ui.all) = (true, true);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Ui {
    fn event(ui: &mut Self, _: &XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => ui.wanted = (width.clamp(0, 16_384) as u32, height.clamp(0, 16_384) as u32),
            xdg_toplevel::Event::Close => ui.quit = true,
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for Ui {
    fn event(_: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = event
            && c.contains(wl_seat::Capability::Keyboard)
        {
            seat.get_keyboard(qh, ());
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Ui {
    fn event(ui: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { key: KEY_ESC | KEY_Q, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = event {
            ui.quit = true;
        }
    }
}

impl Dispatch<WlCallback, ()> for Ui {
    fn event(ui: &mut Self, _: &WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        ui.waiting_for_frame = false;
    }
}

impl Dispatch<WlBuffer, ()> for Ui {
    fn event(ui: &mut Self, buffer: &WlBuffer, event: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_buffer::Event::Release, Some(b)) = (event, ui.buffers.iter_mut().find(|b| b.wl == *buffer)) {
            b.busy = false;
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Ui {
    fn event(ui: &mut Self, _: &wp_fractional_scale_v1::WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            ui.scale = scale.clamp(60, 960);
            (ui.redraw, ui.all) = (true, true);
        }
    }
}

impl Dispatch<WlSurface, ()> for Ui {
    fn event(_: &mut Self, _: &WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(Ui: WlCompositor);
delegate_noop!(Ui: ignore WlShm);
delegate_noop!(Ui: WlShmPool);
delegate_noop!(Ui: WpViewporter);
delegate_noop!(Ui: WpViewport);
delegate_noop!(Ui: WpFractionalScaleManagerV1);
