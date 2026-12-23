//! Workspace capture through shared memory: `ext-workspace-v1` names the workspace,
//! `hyprland-workspace-image-capture-source-v1` makes it a source, `ext-image-copy-capture-v1`
//! copies it.
//!
//! Synchronous on purpose: the caller's thread sends one capture request and reads events until the
//! frame is there. Between two frames nothing happens at all. If the compositor drops the connection
//! meanwhile, the next grab opens a new one.

use super::{Error, FrameSource, Mode, Target};
use crate::picture::FrameRef;
use crate::shm::{Memory, poll_readable};
use protocols::hyprland_workspace_image_capture_source_manager_v1::{self as source_manager, HyprlandWorkspaceImageCaptureSourceManagerV1 as SourceManager};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wayland_client::globals::{BindError, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_callback, wl_output::Transform, wl_registry::WlRegistry, wl_shm, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
    ext_workspace_handle_v1::{self as handle, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as workspace_manager, ExtWorkspaceManagerV1},
};

#[allow(non_upper_case_globals, non_camel_case_types, unused, clippy::all)]
mod protocols {
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols::ext::image_capture_source::v1::client::*;
    use wayland_protocols::ext::workspace::v1::client::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols::ext::image_capture_source::v1::client::__interfaces::*;
        use wayland_protocols::ext::workspace::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("./protocols/hyprland-workspace-image-capture-source-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("./protocols/hyprland-workspace-image-capture-source-v1.xml");
}

const SHM: &str = "wl_shm";
const COPY: &str = "ext_image_copy_capture_manager_v1";
const WORKSPACES: &str = "ext_workspace_manager_v1";
const SOURCES: &str = "hyprland_workspace_image_capture_source_manager_v1";

struct Workspace {
    handle: ExtWorkspaceHandleV1,
    name: String,
    number: Option<u32>,
}

#[derive(Clone, Default, Debug, PartialEq)]
struct Constraints {
    width: u32,
    height: u32,
    formats: Vec<wl_shm::Format>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Status {
    Pending,
    Ready,
    Failed(FailureReason),
}

/// What the compositor told us; filled in by the event handlers below.
struct Seen {
    synced: u32,
    workspaces: Vec<Workspace>,
    /// Being announced; valid with the next `done`.
    announced: Constraints,
    constraints: Option<Constraints>,
    stopped: bool,
    status: Status,
    transform: Transform,
}

struct Buffer {
    memory: Memory,
    wl: WlBuffer,
    width: u32,
    height: u32,
    format: wl_shm::Format,
}

struct Session {
    workspace: ExtWorkspaceHandleV1,
    source: ExtImageCaptureSourceV1,
    wl: ExtImageCopyCaptureSessionV1,
}

struct Link {
    connection: Connection,
    queue: EventQueue<Seen>,
    seen: Seen,
    shm: wl_shm::WlShm,
    copy: ExtImageCopyCaptureManagerV1,
    sources: SourceManager,
    session: Option<Session>,
    buffer: Option<Buffer>,
}

struct Picture {
    width: u32,
    height: u32,
    opaque: bool,
    /// Set when the picture had to be turned and so is not in the buffer.
    turned: Option<Vec<u8>>,
}

pub struct Capture {
    socket: PathBuf,
    target: Target,
    mode: Mode,
    link: Option<Link>,
    picture: Option<Picture>,
}

/// Why one attempt gave no frame.
enum Trouble {
    /// Worth another attempt on the same connection.
    Again(String),
    /// The connection is unusable.
    Lost(String),
    Final(Error),
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Self {
        Trouble::Final(e)
    }
}

impl Capture {
    pub fn open(socket: PathBuf, target: Target, mode: Mode) -> Result<Self, Error> {
        let link = Link::connect(&socket)?;
        Ok(Capture { socket, target, mode, link: Some(link), picture: None })
    }

    fn attempt(&mut self, deadline: Instant) -> Result<Picture, Trouble> {
        let link = match &mut self.link {
            Some(l) => l,
            none => none.insert(Link::connect(&self.socket)?),
        };
        link.pump(Instant::now(), |_| false)?;
        if link.session.is_none() || link.seen.stopped || link.workspace_gone() {
            link.start_session(&self.target, self.mode, deadline)?;
        }
        link.pump(deadline, |s| s.constraints.is_some() || s.stopped)?.or_timeout()?;
        link.fit_buffer(&mut self.picture)?;
        link.copy_frame(deadline)
    }
}

impl FrameSource for Capture {
    fn grab(&mut self, timeout: Duration) -> Result<(), Error> {
        let deadline = Instant::now() + timeout;
        let mut last = String::new();
        for round in 0..6 {
            match self.attempt(deadline) {
                Ok(p) => {
                    self.picture = Some(p);
                    return Ok(());
                }
                Err(Trouble::Again(why)) => last = why,
                Err(Trouble::Lost(why)) => {
                    self.link = None;
                    self.picture = None;
                    last = why;
                }
                Err(Trouble::Final(e)) => return Err(e),
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(round * 10));
        }
        Err(Error::Failed(last))
    }

    fn frame(&self) -> Option<FrameRef<'_>> {
        let p = self.picture.as_ref()?;
        let data = match &p.turned {
            Some(t) => t,
            None => self.link.as_ref()?.buffer.as_ref()?.memory.bytes(),
        };
        Some(FrameRef { data, width: p.width, height: p.height, opaque: p.opaque })
    }
}

/// Outcome of waiting for events.
struct Arrived(bool);

impl Arrived {
    fn or_timeout(self) -> Result<(), Trouble> {
        if self.0 { Ok(()) } else { Err(Trouble::Final(Error::Timeout)) }
    }
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

fn globals(socket: &Path) -> Result<(Connection, GlobalList, EventQueue<Seen>), Error> {
    fn connect(socket: &Path) -> Result<(Connection, GlobalList, EventQueue<Seen>), Box<dyn std::error::Error>> {
        let connection = Connection::from_socket(UnixStream::connect(socket)?)?;
        let (globals, queue) = wayland_client::globals::registry_queue_init(&connection)?;
        Ok((connection, globals, queue))
    }
    // On a thread, because it waits for the first answer without a time limit.
    let (done, result) = std::sync::mpsc::channel();
    let path = socket.to_path_buf();
    std::thread::spawn(move || done.send(connect(&path).map_err(|e| e.to_string())));
    match result.recv_timeout(CONNECT_TIMEOUT) {
        Ok(Err(e)) => Err(Error::Failed(format!("cannot connect to Wayland at {}: {e}", socket.display()))),
        Ok(Ok(link)) => Ok(link),
        Err(_) => Err(Error::Timeout),
    }
}

pub fn missing_protocols(socket: &Path) -> Result<Vec<&'static str>, Error> {
    let (_, globals, _) = globals(socket)?;
    let present: Vec<String> = globals.contents().with_list(|l| l.iter().map(|g| g.interface.clone()).collect());
    Ok([SHM, WORKSPACES, SOURCES, COPY].into_iter().filter(|n| !present.iter().any(|p| p == n)).collect())
}

impl Link {
    fn connect(socket: &Path) -> Result<Self, Error> {
        let (connection, globals, queue) = globals(socket)?;
        let qh = queue.handle();
        let missing = |name: &str| {
            let name = name.to_string();
            move |_: BindError| Error::Unsupported(name)
        };
        let shm = globals.bind(&qh, 1..=1, ()).map_err(missing(SHM))?;
        let copy = globals.bind(&qh, 1..=1, ()).map_err(missing(COPY))?;
        let sources = globals.bind(&qh, 1..=1, ()).map_err(missing(SOURCES))?;
        globals.bind::<ExtWorkspaceManagerV1, _, _>(&qh, 1..=1, ()).map_err(missing(WORKSPACES))?;
        let seen =
            Seen { synced: 0, workspaces: Vec::new(), announced: Constraints::default(), constraints: None, stopped: false, status: Status::Pending, transform: Transform::Normal };
        Ok(Link { connection, queue, seen, shm, copy, sources, session: None, buffer: None })
    }

    /// Handles events until `until` holds or the deadline passes. With a deadline in the past it
    /// handles what is there and returns.
    fn pump(&mut self, deadline: Instant, until: impl Fn(&Seen) -> bool) -> Result<Arrived, Trouble> {
        let lost = |e: String| Trouble::Lost(format!("the connection to Hyprland broke: {e}"));
        loop {
            self.queue.dispatch_pending(&mut self.seen).map_err(|e| lost(e.to_string()))?;
            if until(&self.seen) {
                return Ok(Arrived(true));
            }
            self.connection.flush().map_err(|e| lost(e.to_string()))?;
            let Some(guard) = self.queue.prepare_read() else { continue };
            let left = deadline.saturating_duration_since(Instant::now());
            let readable = poll_readable(&[guard.connection_fd()], Some(left)).map_err(|e| lost(e.to_string()))?;
            if readable {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(lost(e.to_string())),
                }
            } else if Instant::now() >= deadline {
                return Ok(Arrived(false));
            }
        }
    }

    fn sync(&mut self, deadline: Instant) -> Result<(), Trouble> {
        self.connection.display().sync(&self.queue.handle(), ());
        let want = self.seen.synced + 1;
        self.pump(deadline, |s| s.synced >= want)?.or_timeout()
    }

    fn workspace_gone(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !self.seen.workspaces.iter().any(|w| w.handle == s.workspace))
    }

    fn end_session(&mut self) {
        if let Some(s) = self.session.take() {
            s.wl.destroy();
            s.source.destroy();
        }
        self.seen.constraints = None;
        self.seen.stopped = false;
    }

    fn start_session(&mut self, target: &Target, mode: Mode, deadline: Instant) -> Result<(), Trouble> {
        self.end_session();
        self.sync(deadline)?;
        let workspace = choose(&self.seen.workspaces, |w| (&w.name, w.number), target)?.handle.clone();
        let qh = self.queue.handle();
        let mode = match mode {
            Mode::Windows => source_manager::CaptureMode::WindowsOnly,
            Mode::Everything => source_manager::CaptureMode::Everything,
        };
        let source = self.sources.create_source(&workspace, mode, &qh, ());
        let wl = self.copy.create_session(&source, Options::empty(), &qh, ());
        self.session = Some(Session { workspace, source, wl });
        Ok(())
    }

    /// Makes the buffer match what the compositor asks for. Usually it already does.
    fn fit_buffer(&mut self, picture: &mut Option<Picture>) -> Result<(), Trouble> {
        let Some(c) = &self.seen.constraints else { return Err(Trouble::Again("the capture session was stopped".into())) };
        let format = FORMATS.iter().map(|f| f.0).find(|f| c.formats.contains(f));
        let format = format.ok_or_else(|| Error::Failed(format!("no known pixel format among {:?}", c.formats)))?;
        if self.buffer.as_ref().is_some_and(|b| (b.width, b.height, b.format) == (c.width, c.height, format)) {
            return Ok(());
        }
        if c.width == 0 || c.height == 0 || c.width > 16_384 || c.height > 16_384 {
            return Err(Error::Failed(format!("impossible picture size {}x{}", c.width, c.height)).into());
        }
        *picture = None;
        if let Some(old) = self.buffer.take() {
            old.wl.destroy();
        }
        let (width, height) = (c.width, c.height);
        let len = width as usize * height as usize * 4;
        let memory = Memory::new(len).map_err(|e| Error::Failed(format!("shared memory: {e}")))?;
        let qh = self.queue.handle();
        let pool = self.shm.create_pool(memory.fd(), len as i32, &qh, ());
        let wl = pool.create_buffer(0, width as i32, height as i32, width as i32 * 4, format, &qh, ());
        pool.destroy();
        self.buffer = Some(Buffer { memory, wl, width, height, format });
        Ok(())
    }

    fn copy_frame(&mut self, deadline: Instant) -> Result<Picture, Trouble> {
        let (Some(session), Some(buffer)) = (&self.session, &self.buffer) else { return Err(Trouble::Again("no session".into())) };
        self.seen.status = Status::Pending;
        self.seen.transform = Transform::Normal;
        let frame = session.wl.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(&buffer.wl);
        frame.damage_buffer(0, 0, buffer.width as i32, buffer.height as i32);
        frame.capture();
        let arrived = self.pump(deadline, |s| s.status != Status::Pending);
        frame.destroy();
        arrived?.or_timeout()?;
        match self.seen.status {
            Status::Ready if self.workspace_gone() => return Err(Trouble::Again("the workspace was removed".into())),
            Status::Ready => {}
            Status::Failed(FailureReason::BufferConstraints) => {
                // The new constraints are on their way.
                self.sync(deadline)?;
                return Err(Trouble::Again("the monitor keeps changing its size".into()));
            }
            Status::Failed(FailureReason::Stopped) => {
                self.end_session();
                return Err(Trouble::Again("the capture session was stopped".into()));
            }
            _ => return Err(Trouble::Again("Hyprland refused the picture (a permission rule for screen copying?)".into())),
        }
        let buffer = self.buffer.as_mut().expect("still there");
        let opaque = to_bgra(buffer.memory.bytes_mut(), buffer.format);
        let (width, height, turned) = match self.seen.transform {
            Transform::Normal => (buffer.width, buffer.height, None),
            t => {
                let (w, h, data) = turn(buffer.memory.bytes(), buffer.width, buffer.height, t);
                (w, h, Some(data))
            }
        };
        Ok(Picture { width, height, opaque, turned })
    }
}

/// The workspace that `target` means. Several can have the same name, and Hyprland tells the numbers
/// of a monitor's workspaces only if all of them have one.
fn choose<'a, T>(all: &'a [T], key: impl Fn(&T) -> (&str, Option<u32>), target: &Target) -> Result<&'a T, Error> {
    let named: Vec<&T> = all.iter().filter(|w| key(w).0 == target.name).collect();
    match named[..] {
        [one] => Ok(one),
        // Renamed a moment ago?
        [] => all.iter().find(|w| target.number.is_some() && key(w).1 == target.number).ok_or_else(|| Error::Gone(format!("workspace '{}' does not exist", target.name))),
        _ => {
            let mut fitting = named.iter().filter(|w| key(w).1 == target.number);
            match (fitting.next(), fitting.next()) {
                (Some(one), None) => Ok(one),
                _ => Err(Error::Failed(format!("several workspaces are called '{}' and Hyprland does not say which is which: rename one of them", target.name))),
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.end_session();
        let _ = self.connection.flush();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Bgra,
    Rgba,
    /// 10 bits per colour, blue in the low bits.
    Bgr30,
    /// 10 bits per colour, red in the low bits.
    Rgb30,
}

/// Known formats, best first: pixel layout and whether alpha means something.
const FORMATS: &[(wl_shm::Format, Layout, bool)] = &[
    (wl_shm::Format::Argb8888, Layout::Bgra, true),
    (wl_shm::Format::Abgr8888, Layout::Rgba, true),
    (wl_shm::Format::Xrgb8888, Layout::Bgra, false),
    (wl_shm::Format::Xbgr8888, Layout::Rgba, false),
    (wl_shm::Format::Argb2101010, Layout::Bgr30, true),
    (wl_shm::Format::Abgr2101010, Layout::Rgb30, true),
    (wl_shm::Format::Xrgb2101010, Layout::Bgr30, false),
    (wl_shm::Format::Xbgr2101010, Layout::Rgb30, false),
];

/// Converts in place to B, G, R, A bytes; returns true if alpha is to be ignored.
fn to_bgra(px: &mut [u8], format: wl_shm::Format) -> bool {
    let (_, layout, alpha) = *FORMATS.iter().find(|f| f.0 == format).expect("chosen from this list");
    let px = px.as_chunks_mut::<4>().0;
    match layout {
        Layout::Bgra => {}
        Layout::Rgba => px.iter_mut().for_each(|p| p.swap(0, 2)),
        Layout::Bgr30 | Layout::Rgb30 => {
            for p in px {
                let v = u32::from_le_bytes(*p);
                let (low, mid, high) = ((v >> 2) as u8, (v >> 12) as u8, (v >> 22) as u8);
                let a = (v >> 30) as u8 * 85;
                *p = if layout == Layout::Bgr30 { [low, mid, high, a] } else { [high, mid, low, a] };
            }
        }
    }
    !alpha
}

/// Undoes a buffer transform.
fn turn(src: &[u8], w: u32, h: u32, t: Transform) -> (u32, u32, Vec<u8>) {
    use Transform as T;
    let (w, h) = (w as usize, h as usize);
    let (ow, oh) = if matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270) { (h, w) } else { (w, h) };
    let mut out = vec![0u8; src.len()];
    for y in 0..oh {
        for x in 0..ow {
            // Where the upright pixel (x, y) lies in the buffer.
            let (sx, sy) = match t {
                T::_90 => (y, h - 1 - x),
                T::_180 => (w - 1 - x, h - 1 - y),
                T::_270 => (w - 1 - y, x),
                T::Flipped => (w - 1 - x, y),
                T::Flipped90 => (y, x),
                T::Flipped180 => (x, h - 1 - y),
                T::Flipped270 => (w - 1 - y, h - 1 - x),
                _ => (x, y),
            };
            let (i, o) = ((sy * w + sx) * 4, (y * ow + x) * 4);
            out[o..o + 4].copy_from_slice(&src[i..i + 4]);
        }
    }
    (ow as u32, oh as u32, out)
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_callback::WlCallback, ()> for Seen {
    fn event(s: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        s.synced += 1;
    }
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtWorkspaceManagerV1, event: workspace_manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let workspace_manager::Event::Workspace { workspace } = event {
            s.workspaces.push(Workspace { handle: workspace, name: String::new(), number: None });
        }
    }

    event_created_child!(Seen, ExtWorkspaceManagerV1, [
        workspace_manager::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        workspace_manager::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for Seen {
    fn event(s: &mut Self, handle: &ExtWorkspaceHandleV1, event: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(i) = s.workspaces.iter().position(|w| w.handle == *handle) else { return };
        match event {
            handle::Event::Name { name } => s.workspaces[i].name = name,
            handle::Event::Coordinates { coordinates } => {
                s.workspaces[i].number = coordinates.first_chunk::<4>().map(|c| u32::from_ne_bytes(*c));
            }
            handle::Event::Removed => {
                s.workspaces.remove(i);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtImageCopyCaptureSessionV1, event: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            session::Event::BufferSize { width, height } => (s.announced.width, s.announced.height) = (width, height),
            session::Event::ShmFormat { format: WEnum::Value(f) } => s.announced.formats.push(f),
            session::Event::Done => s.constraints = Some(std::mem::take(&mut s.announced)),
            session::Event::Stopped => s.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Seen {
    fn event(s: &mut Self, _: &ExtImageCopyCaptureFrameV1, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            frame::Event::Transform { transform: WEnum::Value(t) } => s.transform = t,
            frame::Event::Ready => s.status = Status::Ready,
            frame::Event::Failed { reason } => s.status = Status::Failed(reason.into_result().unwrap_or(FailureReason::Unknown)),
            _ => {}
        }
    }
}

delegate_noop!(Seen: ignore wl_shm::WlShm);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore ExtWorkspaceGroupHandleV1);
delegate_noop!(Seen: SourceManager);
delegate_noop!(Seen: ExtImageCaptureSourceV1);
delegate_noop!(Seen: ExtImageCopyCaptureManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_become_bgra() {
        let convert = |v: u32, f| {
            let mut b = v.to_le_bytes();
            (to_bgra(&mut b, f), b)
        };
        use wl_shm::Format::*;
        assert_eq!(convert(0x80112233, Argb8888), (false, [0x33, 0x22, 0x11, 0x80]));
        assert_eq!(convert(0x80112233, Xbgr8888), (true, [0x11, 0x22, 0x33, 0x80]));
        let v = 3 << 30 | 0x3FF << 20 | 0x200 << 10 | 0x004;
        assert_eq!(convert(v, Argb2101010), (false, [1, 0x80, 0xFF, 0xFF]));
        assert_eq!(convert(v, Xbgr2101010), (true, [0xFF, 0x80, 1, 0xFF]));
    }

    #[test]
    fn turning() {
        // 3x2 picture with pixels a b c / d e f, one value per pixel.
        let px = |s: &str| s.bytes().flat_map(|b| [b; 4]).collect::<Vec<u8>>();
        let turned = |t| {
            let (w, h, d) = turn(&px("abcdef"), 3, 2, t);
            (w, h, d.iter().step_by(4).map(|b| *b as char).collect::<String>())
        };
        assert_eq!(turned(Transform::_90), (2, 3, "daebfc".into()));
        assert_eq!(turned(Transform::_180), (3, 2, "fedcba".into()));
        assert_eq!(turned(Transform::_270), (2, 3, "cfbead".into()));
        assert_eq!(turned(Transform::Flipped), (3, 2, "cbafed".into()));
        assert_eq!(turned(Transform::Flipped180), (3, 2, "defabc".into()));
    }

    #[test]
    fn the_right_one_of_several_names() {
        let all = [("a", Some(1)), ("web", None), ("web", Some(3)), ("mail", None), ("mail", None), ("b", None)];
        let find = |name: &str, number| choose(&all, |w| (w.0, w.1), &Target { name: name.into(), number }).map(|w| all.iter().position(|a| std::ptr::eq(a, w)).unwrap());
        assert_eq!((find("a", Some(1)), find("b", Some(7)), find("web", Some(3)), find("web", None)), (Ok(0), Ok(5), Ok(2), Ok(1)));
        assert_eq!(find("new name", Some(3)), Ok(2));
        assert!(matches!(find("new name", None), Err(Error::Gone(_))));
        for number in [None, Some(4)] {
            assert!(matches!(find("mail", number), Err(Error::Failed(e)) if e.contains("rename one of them")));
        }
        assert!(matches!(find("web", Some(4)), Err(Error::Failed(_))));
    }
}
