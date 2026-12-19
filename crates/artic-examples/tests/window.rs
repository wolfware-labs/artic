// Draws into real windows through the artic-winit host and artic-vello's renderer, and reads the
// presented pixels back from the X server. It covers what a pixel buffer can't: the swapchain each
// window gets, its reconfiguring on a resize, and its drop when the host reports the surface lost.
// winit's loop must own the main thread, so this test runs without the harness. It needs X11:
// without an X server it skips, or fails when `ARTIC_REQUIRE_DISPLAY` is `1`. A run that hasn't
// finished after a minute fails.
// The test takes keyboard focus, sends keys to the second window and checks key and text events
// only if `GITHUB_ACTIONS=true` or a nonempty `ARTIC_PRIVATE_DISPLAY` matches `DISPLAY`, skipping
// this step otherwise.

use artic_core::error::Chain;
use artic_core::testing::scripted;
use artic_layout::geometry::Rect;
use artic_platform::{
    AppHandler, Axes, Chrome, Clock, Code, Host as _, HostContext, HostEvent, Key, KeyState,
    KeyValue, LogicalSize, Modifiers, SurfaceInfo, SurfaceLoss, TextInput, Waker, WindowDesc,
};
use artic_render::{
    Color, PhysicalSize, RawHandles, Renderer as _, Scene, SurfaceId, SurfaceView, Target,
};
use artic_test::require;
use raw_window_handle::RawWindowHandle;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x11rb::CURRENT_TIME;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    ConnectionExt as _, EventMask, ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    KeyButMask, KeyPressEvent, Window,
};
use x11rb::rust_connection::RustConnection;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const TIMEOUT: Duration = Duration::from_secs(60);

// A window shows what the renderer draws, at its first size and after a resize, and a surface the
// host reports lost is dropped, so its id can name another window's surface. On a private display,
// the second window also receives a repeated A and Control+A.
fn main() {
    if cfg!(any(target_os = "macos", windows)) {
        require::no_display("the window test reads pixels from an X server");
        return;
    }
    if let Err(error) = RustConnection::connect(None) {
        require::no_display(format!("no X server answers: {error}"));
        return;
    }
    // SAFETY: no other thread has started, so nothing reads the environment meanwhile.
    unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
    std::thread::spawn(|| {
        std::thread::sleep(TIMEOUT);
        eprintln!("the window test timed out waiting for drawing, resizing or keyboard delivery");
        std::process::exit(1);
    });
    let renderer = match artic_vello::Renderer::new() {
        Ok(renderer) => renderer,
        Err(
            error @ (artic_vello::Error::Adapter(_) | artic_vello::Error::UnsupportedAdapter(_)),
        ) => {
            require::no_gpu(Chain(&error));
            return;
        }
        Err(error) => panic!("the renderer failed to start: {}", Chain(&error)),
    };
    let done = Rc::new(Cell::new(false));
    let script = Script {
        renderer,
        sizes: HashMap::new(),
        step: Step::Draw,
        done: Rc::clone(&done),
    };
    artic_winit::Host::new()
        .expect("an X11 host")
        .run(script)
        .expect("the loop runs");
    assert!(done.get(), "the loop ended before the last step");
}

/// What the next frame or keyboard event checks.
enum Step {
    /// Window A's first frame: sizes without pixels, then red at its size.
    Draw,
    /// A frame of A after it was resized from the size it holds: blue at the new size, with a red
    /// square in its bottom-right corner that a frame stretched from the old size wouldn't show.
    Resized(PhysicalSize),
    /// Window B's first frame, after A was drawn: green to B under A's id, once A's surface is
    /// lost.
    Reused { lost: SurfaceId },
    /// The remaining key and text events for window B.
    Keyboard(VecDeque<HostEvent>),
}

struct Script {
    renderer: artic_vello::Renderer,
    sizes: HashMap<SurfaceId, PhysicalSize>,
    step: Step,
    done: Rc<Cell<bool>>,
}

/// CI uses Xvfb. Elsewhere, only the matching private display may take keyboard focus.
fn private_display() -> bool {
    std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true")
        || std::env::var_os("ARTIC_PRIVATE_DISPLAY")
            .is_some_and(|name| !name.is_empty() && std::env::var_os("DISPLAY") == Some(name))
}

/// Holding A repeats both the key and its text. Control+A produces only key events.
fn keyboard_events(surface: SurfaceId) -> VecDeque<HostEvent> {
    let plain = Modifiers::default();
    let control = Modifiers {
        control: true,
        ..plain
    };
    let key = |state, repeat, modifiers| HostEvent::Key {
        surface,
        key: Key {
            logical: KeyValue::Character("a".into()),
            physical: Code::KeyA,
            state,
            repeat,
            modifiers,
        },
    };
    let text = HostEvent::TextInput {
        surface,
        text: TextInput { text: "a".into() },
    };
    VecDeque::from([
        key(KeyState::Down, false, plain),
        text.clone(),
        key(KeyState::Down, true, plain),
        text,
        key(KeyState::Up, false, plain),
        key(KeyState::Down, false, control),
        key(KeyState::Up, false, control),
    ])
}

impl Script {
    /// Ends the loop once all required checks have passed.
    fn finish(&self, cx: &mut dyn HostContext) {
        self.done.set(true);
        cx.exit();
    }

    /// Fills `size` of the window behind `handles`, drawing as surface `id`, with `color`.
    fn fill(
        &mut self,
        id: SurfaceId,
        size: PhysicalSize,
        handles: &Arc<dyn RawHandles>,
        color: [u8; 3],
    ) {
        let scene =
            Scene::record(|builder| builder.fill(Rect::new(0.0, 0.0, 4096.0, 4096.0), rgb(color)));
        self.draw(id, size, handles, &scene);
    }

    /// Draws `scene` into `size` of the window behind `handles`, as surface `id`.
    fn draw(
        &mut self,
        id: SurfaceId,
        size: PhysicalSize,
        handles: &Arc<dyn RawHandles>,
        scene: &Scene,
    ) {
        let surface = SurfaceView {
            id,
            size,
            scale: 1.0,
            target: Target::Handles(handles),
        };
        self.renderer
            .render(scene, surface)
            .expect("draws into the window");
    }
}

/// The opaque color of an `[r, g, b]` triple, as the pixel checks name it.
fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::rgb(r, g, b)
}

impl AppHandler for Script {
    fn started(&mut self, cx: &mut dyn HostContext, _waker: Waker) {
        cx.windows()
            .expect("a desktop host has windows")
            .open(&desc("window A", 100.0, 80.0));
    }

    fn woken(&mut self, _cx: &mut dyn HostContext) {}

    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo) {
        self.sizes.insert(surface, info.size);
        cx.request_frame(surface);
    }

    fn surface_lost(&mut self, _cx: &mut dyn HostContext, _surface: SurfaceId, _loss: SurfaceLoss) {
    }

    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent) {
        if let Step::Keyboard(expected) = &mut self.step
            && matches!(event, HostEvent::Key { .. } | HostEvent::TextInput { .. })
        {
            assert_eq!(Some(event), expected.pop_front());
            if expected.is_empty() {
                eprintln!("window B received A, repeat, release and Control+A");
                self.finish(cx);
            }
        }
    }

    fn frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        _time: Duration,
    ) {
        let Target::Handles(handles) = target else {
            panic!("a window's target is its handles");
        };
        let size = self.sizes[&surface];
        match self.step {
            Step::Draw => {
                for empty in [
                    PhysicalSize::new(0, size.height),
                    PhysicalSize::new(size.width, 0),
                ] {
                    let view = SurfaceView {
                        id: surface,
                        size: empty,
                        scale: 1.0,
                        target: Target::Handles(handles),
                    };
                    self.renderer
                        .render(&Scene::default(), view)
                        .expect("a size without pixels draws nothing");
                }
                self.renderer.set_clock(scripted(&[0, 5]));
                self.fill(surface, size, handles, RED);
                assert_eq!(self.renderer.waited(), Duration::from_millis(5));
                self.renderer.set_clock(Clock::frozen());
                assert_shows(
                    handles,
                    size.width / 2,
                    size.height / 2,
                    RED,
                    "the first frame",
                );
                let windows = cx.windows().expect("a desktop host has windows");
                windows.update(surface, &desc("window A", 160.0, 120.0));
                self.step = Step::Resized(size);
            }
            Step::Resized(old) if size != old => {
                let (width, height) = (size.width as f32, size.height as f32);
                let scene = Scene::record(|builder| {
                    builder.fill(Rect::new(0.0, 0.0, width, height), rgb(BLUE));
                    builder.fill(Rect::new(width - 4.0, height - 4.0, 4.0, 4.0), rgb(RED));
                });
                self.draw(surface, size, handles, &scene);
                assert_eq!(self.renderer.waited(), Duration::ZERO);
                assert_shows(
                    handles,
                    size.width - 2,
                    size.height - 2,
                    RED,
                    "the corner after the resize",
                );
                assert_shows(
                    handles,
                    size.width - 8,
                    size.height - 8,
                    BLUE,
                    "beside the corner after the resize",
                );
                cx.windows()
                    .expect("a desktop host has windows")
                    .open(&desc("window B", 100.0, 80.0));
                self.step = Step::Reused { lost: surface };
            }
            Step::Reused { lost } if surface != lost => {
                self.renderer.surface_lost(lost);
                self.fill(lost, size, handles, GREEN);
                assert_shows(
                    handles,
                    size.width / 2,
                    size.height / 2,
                    GREEN,
                    "the second window",
                );
                if private_display() {
                    self.step = Step::Keyboard(keyboard_events(surface));
                    send_keys(handles);
                } else {
                    eprintln!("skipped keyboard check: the display is not marked private");
                    self.finish(cx);
                }
            }
            Step::Resized(_) | Step::Reused { .. } | Step::Keyboard(_) => {}
        }
    }
}

/// A resizable window with the system's chrome, titled `title`, of `width` by `height` logical
/// pixels.
fn desc(title: &str, width: f32, height: f32) -> WindowDesc {
    WindowDesc {
        title: title.into(),
        size: LogicalSize {
            width: Some(width),
            height: Some(height),
        },
        chrome: Chrome::System,
        resizable: Axes::BOTH,
    }
}

/// The X11 id of the window the host supplied for this frame.
fn window_id(handles: &dyn RawHandles) -> Window {
    match handles
        .window_handle()
        .expect("the window's handle")
        .as_raw()
    {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).expect("an X11 window id"),
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        other => panic!("not an X11 window: {other:?}"),
    }
}

/// Sends the A key (evdev 30 plus the X11 offset of 8) only to this window's owner.
fn send_keys(handles: &dyn RawHandles) {
    let window = window_id(handles);
    let (connection, screen) = RustConnection::connect(None).expect("the X server");
    connection
        .set_input_focus(InputFocus::PARENT, window, CURRENT_TIME)
        .expect("requests keyboard focus")
        .check()
        .expect("the window accepts focus");
    let plain = KeyButMask::default();
    for (response_type, state) in [
        (KEY_PRESS_EVENT, plain),
        (KEY_PRESS_EVENT, plain),
        (KEY_RELEASE_EVENT, plain),
        (KEY_PRESS_EVENT, KeyButMask::CONTROL),
        (KEY_RELEASE_EVENT, KeyButMask::CONTROL),
    ] {
        let event = KeyPressEvent {
            response_type,
            detail: 38,
            root: connection.setup().roots[screen].root,
            event: window,
            state,
            same_screen: true,
            ..KeyPressEvent::default()
        };
        connection
            .send_event(false, window, EventMask::NO_EVENT, event)
            .expect("sends a key to the window owner")
            .check()
            .expect("the server accepts the key");
    }
}

/// Checks that the window behind `handles` shows `expected` at `x`, `y`, waiting up to 2 s for the
/// presented frame to reach the X server, which refuses to read a window it hasn't shown yet.
fn assert_shows(handles: &dyn RawHandles, x: u32, y: u32, expected: [u8; 3], what: &str) {
    let window = window_id(handles);
    let (connection, _) = RustConnection::connect(None).expect("the X server");
    let x = i16::try_from(x).expect("a pixel inside the window");
    let y = i16::try_from(y).expect("a pixel inside the window");
    let start = Instant::now();
    loop {
        let read = connection
            .get_image(ImageFormat::Z_PIXMAP, window, x, y, 1, 1, !0)
            .expect("asks for the pixel")
            .reply()
            .map(|image| match image.data[..] {
                [b, g, r, ..] => [r, g, b],
                _ => panic!("a 32-bit pixel, got {:?}", image.data),
            });
        if read.as_ref().is_ok_and(|rgb| *rgb == expected) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{what}: pixel {x},{y} is {read:?}, expected {expected:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
