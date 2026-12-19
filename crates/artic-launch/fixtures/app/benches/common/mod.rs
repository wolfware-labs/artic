use std::ffi::OsString;
use std::io;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::ErrorKind;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, ImageFormat, MapState, Window,
};
use x11rb::rust_connection::RustConnection;

/// An X11 window and the RGB value of its center pixel.
type Pixel = (Window, [u8; 3]);
/// How long to wait for the first green frame or for the child to close.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The number of warm launches Criterion measures.
pub const SAMPLES: usize = 10;
/// The driver settings each child inherits from the benchmark.
const VARIABLES: [&str; 4] = [
    "WGPU_BACKEND",
    "WGPU_POWER_PREF",
    "WGPU_ADAPTER_NAME",
    "VK_LOADER_DRIVERS_SELECT",
];

/// Primes the driver and returns the cold launch time, or skips both launches in test mode.
pub fn prepare(test: bool, launch: &mut impl FnMut(bool) -> Duration) -> Option<Duration> {
    if test {
        return None;
    }
    launch(false);
    Some(launch(true))
}

/// Times a single warm launch and rejects batches that would combine several samples.
pub fn warm(iterations: u64, launch: &mut impl FnMut(bool) -> Duration) -> Duration {
    assert_eq!(iterations, 1, "one launch per sample");
    launch(false)
}

/// Sets the child's driver variables and disables shader caches for a cold launch.
/// Keep driver and shader cache settings in sync with stress/main.rs and budget.rs.
pub fn configure(command: &mut Command, driver: &[Option<OsString>; 4], cold: bool) {
    command.env_remove("WAYLAND_DISPLAY");
    for (key, value) in VARIABLES.into_iter().zip(driver) {
        command.env_remove(key);
        if let Some(value) = value {
            command.env(key, value);
        }
    }
    for (key, value) in [
        ("MESA_SHADER_CACHE_DISABLE", "true"),
        ("__GL_SHADER_DISK_CACHE", "0"),
    ] {
        command.env_remove(key);
        if cold {
            command.env(key, value);
        }
    }
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_PID,
        _NET_WM_NAME,
        UTF8_STRING,
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
    }
}

/// The X11 connection and driver settings shared by the launches.
pub struct Display {
    connection: RustConnection,
    root: Window,
    atoms: Atoms,
    driver: [Option<OsString>; 4],
}

impl Display {
    /// Opens the X display or skips the run if no display is available and none is required.
    pub fn connect() -> Option<Self> {
        let (connection, screen) = RustConnection::connect(None)
            .map_err(|error| {
                artic_test::require::no_display(format!("no X server answers: {error}"))
            })
            .ok()?;
        let root = connection.setup().roots[screen].root;
        let atoms = Atoms::new(&connection).unwrap().reply().unwrap();
        Some(Self {
            connection,
            root,
            atoms,
            driver: VARIABLES.map(std::env::var_os),
        })
    }

    /// Returns the time from spawning the child to seeing its first green frame.
    pub fn launch_once(&self, binary: &str, cold: bool) -> io::Result<Duration> {
        let mut command = Command::new(binary);
        configure(&mut command, &self.driver, cold);
        let start = Instant::now();
        let mut child = command.spawn()?;
        wait_for_fill(
            &mut child,
            || start.elapsed(),
            |pid| self.pixel(pid),
            |window, child| self.close(window, child),
        )
    }

    /// Asks the window to close and waits for the child to exit successfully.
    fn close(&self, window: Window, child: &mut Child) -> io::Result<()> {
        let event = ClientMessageEvent::new(
            32,
            window,
            self.atoms.WM_PROTOCOLS,
            [self.atoms.WM_DELETE_WINDOW, 0, 0, 0, 0],
        );
        self.connection
            .send_event(false, window, EventMask::NO_EVENT, event)
            .map_err(io::Error::other)?
            .check()
            .map_err(io::Error::other)?;
        let start = Instant::now();
        while start.elapsed() < TIMEOUT {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other(format!("window close failed: {status}")))
                };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "window did not close",
        ))
    }

    /// Finds the child's visible window and reads its center pixel, if present.
    fn pixel(&self, pid: u32) -> io::Result<Option<Pixel>> {
        let mut pending = vec![self.root];
        while let Some(window) = pending.pop() {
            match self.inspect(window, pid, &mut pending) {
                Ok(Some(rgb)) => return Ok(Some((window, rgb))),
                Ok(None) => {}
                Err(ReplyError::X11Error(e)) if e.error_kind == ErrorKind::Window => {}
                Err(error) => return Err(io::Error::other(error)),
            }
        }
        Ok(None)
    }

    /// Reads the matching window's center pixel or queues its children for inspection.
    fn inspect(
        &self,
        window: Window,
        pid: u32,
        pending: &mut Vec<Window>,
    ) -> Result<Option<[u8; 3]>, ReplyError> {
        let x = &self.connection;
        let owner = x
            .get_property(
                false,
                window,
                self.atoms._NET_WM_PID,
                AtomEnum::CARDINAL,
                0,
                1,
            )?
            .reply()?;
        let owner = owner.value32().and_then(|mut ids| ids.next());
        if owner == Some(pid) {
            let title = x
                .get_property(
                    false,
                    window,
                    self.atoms._NET_WM_NAME,
                    self.atoms.UTF8_STRING,
                    0,
                    64,
                )?
                .reply()?;
            let mapped = x.get_window_attributes(window)?.reply()?.map_state == MapState::VIEWABLE;
            if matches_client(pid, owner, &title.value, mapped) {
                let size = x.get_geometry(window)?.reply()?;
                let cx = (size.width / 2) as i16;
                let cy = (size.height / 2) as i16;
                let image = x
                    .get_image(ImageFormat::Z_PIXMAP, window, cx, cy, 1, 1, !0)?
                    .reply()?;
                return match image.data[..] {
                    [b, g, r, _] if image.depth >= 24 => Ok(Some([r, g, b])),
                    _ => Err(io::Error::other("expected a 32-bit X11 pixel").into()),
                };
            }
        }
        pending.extend(x.query_tree(window)?.reply()?.children);
        Ok(None)
    }
}

/// Checks that a visible window has the child's process id and startup title.
pub fn matches_client(pid: u32, owner: Option<u32>, title: &[u8], mapped: bool) -> bool {
    mapped && owner == Some(pid) && title == format!("Artic startup {pid}").as_bytes()
}

/// Stops and reaps the child on drop, including when a probe fails.
struct Reap<'a>(&'a mut Child);

impl Drop for Reap<'_> {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits for a green pixel, closes the window and returns the elapsed time before closing.
pub fn wait_for_fill(
    child: &mut Child,
    mut elapsed: impl FnMut() -> Duration,
    mut pixel: impl FnMut(u32) -> io::Result<Option<Pixel>>,
    close: impl FnOnce(Window, &mut Child) -> io::Result<()>,
) -> io::Result<Duration> {
    let child = Reap(child);
    while elapsed() < TIMEOUT {
        if let Some(status) = child.0.try_wait()? {
            return Err(io::Error::other(format!(
                "child exited before drawing: {status}"
            )));
        }
        if let Some((window, [0, 255, 0])) = pixel(child.0.id())? {
            let time = elapsed();
            if time >= TIMEOUT {
                break;
            }
            close(window, child.0)?;
            return Ok(time);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "no green window"))
}
