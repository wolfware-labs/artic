// The runner, driven as a host would: scheduling, frames, hooks and surfaces.

mod common;

use artic_core::dispatcher::{Dispatcher, Priority};
use artic_core::property::Property;
use artic_core::reactive::{Signal, effect};
use artic_core::testing::{ManualClock, scripted, wake_turn};
use artic_core::tree::{Handle, NodeId, TreeKind, UiTree};
use artic_element::events::{
    ATTACHED_TO_VISUAL_TREE, DETACHED_FROM_VISUAL_TREE, KEY_DOWN, LOADED, POINTER_ENTERED,
    POINTER_EXITED, POINTER_PRESSED, POINTER_WHEEL, SIZE_CHANGED, TEXT_INPUT, UNLOADED,
};
use artic_element::testing::TemplateHost;
use artic_element::{Children, ControlTemplate, Desktop, Handled, SizeToContent, Templated};
use artic_layout::geometry::{Point, Size};
use artic_platform::{
    AppHandler, Axes, Chrome, FrameStats, LogicalSize, Modifiers, PhysicalPoint, Pointer,
    PointerButton, PointerButtons, PointerId, PointerKind, PointerPhase, PointerWheel, Runner,
    StageTimes, SurfaceInfo, TextInput, Waker, WheelDelta, WindowDesc,
};
use artic_render::SurfaceId;
use common::{
    Context, Counter, Leaf, LeafHandles, Recorder, Wrap, application, column, count_after_drain,
    engine, info, key_a, label, leaf, one_window, pixels, surface, target, windows_with,
};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use artic_platform::{Error, Host, HostEvent, SurfaceLoss, run};
use artic_render::{PhysicalSize, RenderError, TargetKind};
const FIRST: SurfaceId = SurfaceId::new(1);
const SECOND: SurfaceId = SurfaceId::new(2);

/// Each surface's last frame stats, recorded through the `after_present` hook.
#[derive(Clone, Default)]
struct StatsLog(Rc<RefCell<HashMap<NodeId, FrameStats>>>);

impl StatsLog {
    fn attach(runner: &mut Runner<Counter>) -> StatsLog {
        let log = StatsLog::default();
        let stats = log.0.clone();
        runner.hooks().after_present(move |_, root, frame| {
            stats.borrow_mut().insert(root, *frame);
        });
        log
    }

    fn last(&self, root: NodeId) -> Option<FrameStats> {
        self.0.borrow().get(&root).copied()
    }
}

/// The nodes of the window a [`Fixture`] starts.
struct Nodes {
    surface: NodeId,
    content: NodeId,
    content_visible: Property<bool>,
    top: LeafHandles,
    bottom: LeafHandles,
}

/// A runner with one window holding two leaves, started, sized and drawn once.
struct Fixture {
    runner: Runner<Counter>,
    stats: StatsLog,
    surface: NodeId,
    cx: Context,
    renderer: Counter,
    top: LeafHandles,
    bottom: LeafHandles,
    title: Property<String>,
    is_open: Property<bool>,
}

impl Fixture {
    fn new(configure: impl FnOnce(&mut Runner<Counter>)) -> Fixture {
        Self::start(Context::default(), configure)
    }

    /// Starts the window with the given host capabilities.
    fn start(cx: Context, configure: impl FnOnce(&mut Runner<Counter>)) -> Fixture {
        Self::build(cx, |_, _| {}, configure)
    }

    /// Starts the window like [`start`](Self::start) after `prepare` changed the tree, which
    /// has the window's `Surface` and its leaves, to subscribe handlers, for example.
    fn prepared(prepare: impl FnOnce(&mut UiTree, &Nodes)) -> Fixture {
        Self::build(Context::default(), prepare, |_| {})
    }

    /// Starts the window like [`start`](Self::start), with `prepare` called on the tree first.
    fn build(
        mut cx: Context,
        prepare: impl FnOnce(&mut UiTree, &Nodes),
        configure: impl FnOnce(&mut Runner<Counter>),
    ) -> Fixture {
        let mut tree = UiTree::new();
        let top = leaf(&mut tree, 20.0);
        let bottom = leaf(&mut tree, 20.0);
        let (content, content_visible) = column(&mut tree, &[top.id, bottom.id]);
        let (application, surfaces) = application(&mut tree, &[("main", content)]);
        prepare(
            &mut tree,
            &Nodes {
                surface: surfaces[0],
                content,
                content_visible,
                top,
                bottom,
            },
        );
        let (title, is_open) = (
            surface(&tree, surfaces[0]).title,
            surface(&tree, surfaces[0]).is_open,
        );
        let renderer = Counter::default();
        let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
        let stats = StatsLog::attach(&mut runner);
        configure(&mut runner);
        runner.started(&mut cx, Waker::new(|| {}));
        runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
        let mut fixture = Fixture {
            runner,
            stats,
            surface: surfaces[0],
            cx,
            renderer,
            top,
            bottom,
            title,
            is_open,
        };
        fixture.frame();
        fixture.cx.clear();
        fixture
    }

    /// Runs a frame for the window and returns its stats.
    fn frame(&mut self) -> FrameStats {
        let mut buffer = pixels();
        self.runner
            .frame(&mut self.cx, FIRST, target(&mut buffer), Duration::ZERO);
        self.stats.last(self.surface).expect("the window drew")
    }

    /// Runs a frame for the window without reading its stats, which a frame that draws nothing
    /// leaves as the one before.
    fn frame_unchecked(&mut self) {
        let mut buffer = pixels();
        self.runner
            .frame(&mut self.cx, FIRST, target(&mut buffer), Duration::ZERO);
    }

    /// Settles a change made outside any call, as a host event would.
    fn settle(&mut self) {
        self.runner.woken(&mut self.cx);
    }
}

// The renderer gets the host's clock at startup and a redraw consumes no stage readings.
#[test]
fn host_clock_reaches_the_pipeline_and_renderer() {
    let _turn = wake_turn();
    let cx = Context {
        clock: scripted(&[0, 2, 10, 15, 20, 27, 31]),
        ..Context::default()
    };
    let mut fixture = Fixture::start(cx, |_| {});
    let first = fixture.stats.last(fixture.surface).expect("first frame");
    assert_eq!(
        first.times,
        StageTimes {
            layout: Duration::from_millis(2),
            record: Duration::from_millis(5),
            render: Duration::from_millis(7),
        }
    );
    assert_eq!(fixture.frame().times, StageTimes::default());
    let clocks = fixture.renderer.clocks.borrow();
    assert_eq!(clocks.len(), 1);
    assert_eq!(clocks[0].now(), Duration::from_millis(31));
}

// After a frame with nothing changed, an unrequested frame measures and records nothing, presents
// the last scene, and asks for no further frame, so the loop sleeps.
#[test]
fn clean_frame_is_skipped() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    let first = fixture.frame();
    let second = fixture.frame();

    assert_eq!(
        [first, second],
        [FrameStats {
            rendered: true,
            ..FrameStats::default()
        }; 2]
    );
    assert!(fixture.cx.frames.is_empty());
}

// An OS redraw, a frame nobody asked for, presents the last scene again.
#[test]
fn os_redraw_presents_the_last_scene() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    let before = fixture.renderer.rendered.get();

    fixture.frame();

    assert_eq!(fixture.renderer.rendered.get(), before + 1);
}

// The first frame lays out and draws the template's visual child.
#[test]
fn a_template_is_applied_before_the_first_layout() {
    let _turn = wake_turn();
    assert_template_laid_out(TemplateHost::new(|tree| leaf(tree, 20.0).id), |_, _| {});
}

// A template set by a before_layout hook reaches layout in that same frame.
#[test]
fn a_template_set_in_before_layout_applies_in_the_same_frame() {
    let _turn = wake_turn();
    let host = TemplateHost::new(|tree| leaf(tree, 20.0).id);
    let template = host.template().get().unwrap();
    host.template().set(None);
    assert_template_laid_out(host, move |runner, control| {
        runner.hooks().before_layout(move |tree, _, _, _| {
            control.get(tree).template().set(Some(template.clone()));
        });
    });
}

/// Runs one frame and checks that the host's visual child filled the window.
fn assert_template_laid_out(
    host: TemplateHost,
    setup: impl FnOnce(&mut Runner<Counter>, Handle<TemplateHost>),
) {
    let mut tree = UiTree::new();
    let host = tree.alloc_typed(host);
    let control = host.id();
    let (application, _) = application(&mut tree, &[("main", control)]);
    let (mut runner, mut cx) = started(tree, application);
    setup(&mut runner, host);
    let seen = Rc::new(Cell::new(None));
    let hook_seen = Rc::clone(&seen);
    runner.hooks().after_present(move |tree, _, _| {
        let child = tree
            .children(TreeKind::Visual, control)
            .next()
            .expect("the control has a visual child");
        assert_eq!(tree.parent(TreeKind::Logical, child), None);
        hook_seen.set(tree.get_as::<Leaf>(child).unwrap().seen.get());
    });
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(seen.get(), Some(Size::new(64.0, 64.0)));
}

// A render-only change asks for a frame, which records the one node and lays out nothing.
#[test]
fn render_only_change_skips_layout() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.top.color.set(0xff0000);
    fixture.settle();
    let stats = fixture.frame();

    assert_eq!(fixture.cx.frames, [FIRST]);
    assert_eq!(
        stats,
        FrameStats {
            recorded: 1,
            rendered: true,
            ..FrameStats::default()
        }
    );
}

// A layout change measures the changed node and its ancestors up to the surface, arranges them
// and the parent's children, and records only the node whose size changed.
#[test]
fn layout_change_remeasures_subtree() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.top.height.set(30.0);
    fixture.settle();
    let stats = fixture.frame();

    assert_eq!(
        stats,
        FrameStats {
            measured: 3,
            arranged: 4,
            recorded: 1,
            rendered: true,
            times: StageTimes::default(),
        }
    );
}

// A resize lays out the whole window again.
#[test]
fn resize_invalidates_root() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(48, 64, 1.0));
    let stats = fixture.frame();

    assert!(fixture.cx.frames.contains(&FIRST));
    assert_eq!((stats.measured, stats.arranged), (4, 4));
}

// A new scale at the same logical size, as when a window moves to a monitor with another scale,
// arranges the window again and measures nothing.
#[test]
fn scale_change_measures_nothing() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(128, 128, 2.0));
    let stats = fixture.frame();

    assert!(fixture.cx.frames.contains(&FIRST));
    assert_eq!((stats.measured, stats.arranged), (0, 4));
}

// Nodes layout gave a new size are recorded again although no property changed.
#[test]
fn resized_node_is_recorded_again() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(48, 64, 1.0));
    let stats = fixture.frame();

    assert_eq!(stats.recorded, 4);
}

// A write a before-layout hook makes, such as the style pass's, lands in the same frame and asks
// for no second one.
#[test]
fn style_write_lands_in_same_frame() {
    let _turn = wake_turn();
    let color = Rc::new(Cell::new(None));
    let hook_color = Rc::clone(&color);
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().before_layout(move |_, _, _, _| {
            if let Some(property) = hook_color.take() {
                common::set_color(property, 0x00ff00);
            }
        });
    });
    color.set(Some(fixture.top.color));

    let stats = fixture.frame();

    assert_eq!(stats.recorded, 1);
    assert!(fixture.cx.frames.is_empty());
}

// An effect that a hook's write triggers runs before the frame decides what's dirty, so its own
// write lands in the same frame too.
#[test]
fn hook_write_effects_land_in_same_frame() {
    let _turn = wake_turn();
    let signal = Signal::new(0_u32);
    let armed = Rc::new(Cell::new(false));
    let hook_armed = Rc::clone(&armed);
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().before_layout(move |_, _, _, _| {
            if hook_armed.replace(false) {
                signal.set(1);
            }
        });
    });
    let color = fixture.top.color;
    effect(move || {
        if signal.get() > 0 {
            color.set(0x0000ff);
        }
    });
    armed.set(true);

    let stats = fixture.frame();

    assert_eq!(stats.recorded, 1);
}

// A write after the frame was presented asks for exactly one more frame.
#[test]
fn write_after_present_requests_one_frame() {
    let _turn = wake_turn();
    let color = Rc::new(Cell::new(None));
    let hook_color = Rc::clone(&color);
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().after_present(move |_, _, _| {
            if let Some(property) = hook_color.take() {
                common::set_color(property, 0xffffff);
            }
        });
    });
    color.set(Some(fixture.top.color));

    fixture.top.height.set(25.0);
    fixture.settle();
    fixture.cx.clear();
    fixture.frame();
    let after_write = std::mem::take(&mut fixture.cx.frames);
    fixture.frame();

    assert_eq!(after_write, [FIRST]);
    assert!(fixture.cx.frames.is_empty());
}

// A hook that wants another frame, such as a running animation, gets one after each frame.
#[test]
fn wants_frame_requests_another() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|runner| runner.hooks().wants_frame(|| true));

    fixture.frame();

    assert_eq!(fixture.cx.frames, [FIRST]);
}

// Two hooks that want another frame ask for it once.
#[test]
fn two_hooks_wanting_frames_request_one() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().wants_frame(|| true);
        runner.hooks().wants_frame(|| true);
    });

    fixture.frame();

    assert_eq!(fixture.cx.frames, [FIRST]);
}

// An after-drain hook runs in every host call, once the tasks queued before it have run, and gets
// the tree.
#[test]
fn after_drain_hook_runs_after_each_drain_with_the_tree() {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let task_ran = Rc::new(Cell::new(false));
    let watched = Rc::new(Cell::new(None));
    let (hook_seen, hook_task_ran, hook_watched) =
        (Rc::clone(&seen), Rc::clone(&task_ran), Rc::clone(&watched));
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().after_drain(move |tree| {
            let in_tree = hook_watched.get().is_some_and(|node| tree.contains(node));
            hook_seen.borrow_mut().push((hook_task_ran.get(), in_tree));
        });
    });
    watched.set(Some(fixture.top.id));
    seen.borrow_mut().clear();
    let ran = Rc::clone(&task_ran);
    Dispatcher::post_local(move || ran.set(true));

    fixture.settle();

    assert_eq!(*seen.borrow(), [(true, true)]);
}

// A write an after-drain hook makes asks for a frame in the same call.
#[test]
fn after_drain_write_requests_a_frame() {
    let _turn = wake_turn();
    let color = Rc::new(Cell::new(None));
    let hook_color = Rc::clone(&color);
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().after_drain(move |_| {
            if let Some(property) = hook_color.take() {
                common::set_color(property, 0x00ff00);
            }
        });
    });
    color.set(Some(fixture.top.color));

    fixture.settle();

    assert_eq!(fixture.cx.frames, [FIRST]);
}

// A task an after-drain hook posts runs in the same call, and its write asks for a frame.
#[test]
fn task_posted_by_an_after_drain_hook_runs_in_the_same_call() {
    let _turn = wake_turn();
    let color = Rc::new(Cell::new(None::<Property<u32>>));
    let hook_color = Rc::clone(&color);
    let mut fixture = Fixture::new(|runner| {
        runner.hooks().after_drain(move |_| {
            if let Some(property) = hook_color.take() {
                Dispatcher::post_local(move || property.set(0x00ff00));
            }
        });
    });
    color.set(Some(fixture.top.color));

    fixture.settle();

    assert_eq!(fixture.top.color.get(), 0x00ff00);
    assert!(Dispatcher::is_idle());
    assert_eq!(fixture.cx.frames, [FIRST]);
}

// A frame for a suspended window draws nothing, and still ends with the after-drain hooks.
#[test]
fn frame_for_a_suspended_surface_runs_after_drain_hooks() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    let runs = count_after_drain(&mut fixture.runner);
    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Suspended);
    let rendered = fixture.renderer.rendered.get();
    let before = runs.get();
    let mut buffer = pixels();

    fixture
        .runner
        .frame(&mut fixture.cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(fixture.renderer.rendered.get(), rendered);
    assert_eq!(runs.get(), before + 1);
}

// A frame before the surface's first size draws nothing, and still ends with the after-drain hooks.
#[test]
fn frame_before_surface_info_runs_after_drain_hooks() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let mut runner = one_window(renderer.clone());
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    let before = runs.get();
    let mut buffer = pixels();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(renderer.rendered.get(), 0);
    assert_eq!(runs.get(), before + 1);
}

// An OS redraw with no scene to present again, after a first frame too large to draw, draws
// nothing, and still ends with the after-drain hooks.
#[test]
fn redraw_with_no_scene_runs_after_drain_hooks() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let mut runner = one_window(renderer.clone());
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    *renderer.fail.borrow_mut() = Some(too_large());
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    let before = runs.get();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(renderer.rendered.get(), 0);
    assert_eq!(runs.get(), before + 1);
}

// A frame that fails to render exits the app, and still ends with the after-drain hooks.
#[test]
fn failed_frame_runs_after_drain_hooks() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let mut runner = one_window(renderer.clone());
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    *renderer.fail.borrow_mut() = Some(RenderError::Backend("no device".into()));
    let before = runs.get();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert!(cx.exited);
    assert_eq!(runs.get(), before + 1);
}

// Two windows keep their own layout and drawings: a change in one doesn't make the other record
// again.
#[test]
fn windows_keep_their_own_caches() {
    let _turn = wake_turn();
    let mut leaves = Vec::new();
    let mut surfaces = Vec::new();
    let mut runner = windows_with(Counter::default(), 2, |_, nodes, handles| {
        surfaces.extend_from_slice(nodes);
        leaves.extend_from_slice(handles);
    });
    let log = StatsLog::attach(&mut runner);
    let mut cx = Context::default();
    let second = SurfaceId::new(2);
    runner.started(&mut cx, Waker::new(|| {}));
    for surface in [FIRST, second] {
        runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
    }
    let mut buffer = pixels();
    for surface in [FIRST, second] {
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    }

    leaves[0].color.set(0xff0000);
    runner.woken(&mut cx);
    for surface in [FIRST, second] {
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    }

    assert_eq!(log.last(surfaces[0]).unwrap().recorded, 1);
    assert_eq!(log.last(surfaces[1]).unwrap().recorded, 0);
}

// A child of a hidden panel resized while hidden is recorded again once the panel shows, though
// the child itself never changed.
#[test]
fn node_resized_while_hidden_is_recorded_when_shown() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (inner, inner_visible) = column(&mut tree, &[child.id]);
    let (root, _) = column(&mut tree, &[inner]);
    let (application, surfaces) = application(&mut tree, &[("main", root)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let log = StatsLog::attach(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    inner_visible.set(false);
    runner.woken(&mut cx);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    runner.surface_changed(&mut cx, FIRST, info(48, 64, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    inner_visible.set(true);
    runner.woken(&mut cx);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(log.last(surfaces[0]).unwrap().recorded, 2);
}

// A frame before the surface's first `surface_changed` has no size to lay out in, so it draws
// nothing.
#[test]
fn frame_before_surface_info_is_ignored() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (root, _) = column(&mut tree, &[]);
    let (application, surfaces) = application(&mut tree, &[("main", root)]);
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let log = StatsLog::attach(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(log.last(surfaces[0]), None);
    assert_eq!(renderer.rendered.get(), 0);
}

// The first frame for a surface draws in full even when the host sends it unasked.
#[test]
fn first_frame_without_a_request_draws() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let (application, surfaces) = application(&mut tree, &[("main", root)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let log = StatsLog::attach(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(log.last(surfaces[0]).unwrap().recorded, 3);
}

// Closing the last surface's window writes IsOpen = false, closes it through the host and exits.
#[test]
fn last_surface_closing_exits() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.runner.event(
        &mut fixture.cx,
        HostEvent::CloseRequested { surface: FIRST },
    );

    assert!(!fixture.is_open.get());
    assert_eq!(fixture.cx.closed, [FIRST]);
    assert!(fixture.cx.exited);
}

// A closed window's loss, which the host reports after the close, releases what the renderer kept
// for it, and the runner forgets the window.
#[test]
fn closed_window_is_released_from_the_renderer() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.runner.event(
        &mut fixture.cx,
        HostEvent::CloseRequested { surface: FIRST },
    );
    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Gone);

    assert_eq!(*fixture.renderer.lost.borrow(), [FIRST]);
    let rendered = fixture.renderer.rendered.get();
    let mut buffer = pixels();
    fixture
        .runner
        .frame(&mut fixture.cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(fixture.renderer.rendered.get(), rendered);
}

// A lost surface makes the renderer drop what it kept and asks for a frame that rebuilds it.
#[test]
fn surface_lost_render_error_resets_the_renderer() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    *fixture.renderer.fail.borrow_mut() = Some(RenderError::SurfaceLost);

    fixture.frame();

    assert_eq!(*fixture.renderer.lost.borrow(), [FIRST]);
    assert_eq!(fixture.cx.frames, [FIRST]);
}

/// A host whose surface is a pixel buffer and whose loop runs one frame.
struct OneFrame;

impl Host for OneFrame {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        let mut cx = Context::default();
        let mut buffer = pixels();
        app.started(&mut cx, Waker::new(|| {}));
        app.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
        app.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
        Ok(())
    }
}

/// A host that offers only window handles.
struct HandlesOnly;

impl Host for HandlesOnly {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Handles
    }

    fn run(self, _app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        panic!("a host with a mismatched renderer must not start");
    }
}

// A frame that fails to render ends the loop, and `run` returns the error.
#[test]
fn render_error_is_returned_from_run() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    *renderer.fail.borrow_mut() = Some(RenderError::Backend("no device".into()));

    let result = run(OneFrame, one_window(renderer));

    assert!(matches!(
        result,
        Err(Error::Render(RenderError::Backend(_)))
    ));
}

// A failed frame reaches the error hooks, the way an app on a host whose `run` returns at once
// learns of it.
#[test]
fn render_error_reaches_on_error() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    *renderer.fail.borrow_mut() = Some(RenderError::Backend("no device".into()));
    let seen = Rc::new(Cell::new(0));
    let hook_seen = Rc::clone(&seen);
    let mut runner = one_window(renderer);
    runner
        .hooks()
        .on_error(move |_| hook_seen.set(hook_seen.get() + 1));

    let _ = run(OneFrame, runner);

    assert_eq!(seen.get(), 1);
}

// A renderer that can't draw on what the host offers is rejected before the host starts.
#[test]
fn mismatched_renderer_is_rejected() {
    let _turn = wake_turn();
    let result = run(HandlesOnly, one_window(Counter::default()));

    assert!(matches!(
        result,
        Err(Error::Unsupported(TargetKind::Handles))
    ));
}

/// A host whose loop fails before calling the app.
struct LoopFails;

impl Host for LoopFails {
    type Error = std::io::Error;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, _app: impl AppHandler + 'static) -> Result<(), std::io::Error> {
        Err(std::io::Error::other("display lost"))
    }
}

/// A host that runs one frame, then fails.
struct FailsAfterAFrame;

impl Host for FailsAfterAFrame {
    type Error = std::io::Error;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, app: impl AppHandler + 'static) -> Result<(), std::io::Error> {
        let Ok(()) = OneFrame.run(app);
        Err(std::io::Error::other("display lost"))
    }
}

// A host whose loop fails returns its error from `run`, as the source of `Error::Host`.
#[test]
fn host_error_is_returned_from_run() {
    let _turn = wake_turn();
    let result = run(LoopFails, one_window(Counter::default()));

    let Err(Error::Host(source)) = result else {
        panic!("{result:?}")
    };
    let cause = source
        .downcast_ref::<std::io::Error>()
        .expect("the host's error");
    assert_eq!(
        (cause.kind(), cause.to_string()),
        (std::io::ErrorKind::Other, "display lost".to_owned())
    );
    assert_eq!(Error::Host(source).to_string(), "the host failed");
}

// When a frame failed and then the host did, `run` returns the frame's error, which is why the loop
// ended.
#[test]
fn render_error_comes_before_the_host_error() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    *renderer.fail.borrow_mut() = Some(RenderError::Backend("no device".into()));

    let result = run(FailsAfterAFrame, one_window(renderer));

    assert!(
        matches!(result, Err(Error::Render(RenderError::Backend(_)))),
        "{result:?}"
    );
}

// A loop that ends with neither the host nor a frame failing returns `Ok`.
#[test]
fn run_that_draws_returns_ok() {
    let _turn = wake_turn();
    assert!(run(OneFrame, one_window(Counter::default())).is_ok());
}

/// A host that draws once, then lends a frame for each of `outcomes`, which fails with its error,
/// if it has one.
struct Frames {
    fail: Rc<RefCell<Option<RenderError>>>,
    outcomes: Vec<Option<RenderError>>,
}

impl Host for Frames {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        let mut cx = Context::default();
        let mut buffer = pixels();
        app.started(&mut cx, Waker::new(|| {}));
        app.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
        app.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
        for outcome in self.outcomes {
            *self.fail.borrow_mut() = outcome;
            app.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
        }
        Ok(())
    }
}

// Of two failed frames, `run` returns the first, the one that ended the loop.
#[test]
fn first_render_error_is_returned() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let fail = Rc::clone(&renderer.fail);

    let outcomes = ["first", "second"].map(|cause| Some(RenderError::Backend(cause.into())));

    let result = run(
        Frames {
            fail,
            outcomes: outcomes.into(),
        },
        one_window(renderer),
    );

    let Err(Error::Render(RenderError::Backend(cause))) = result else {
        panic!("{result:?}")
    };
    assert_eq!(cause.to_string(), "first");
}

// A lost surface isn't a failure: the next frame rebuilds it, and `run` returns `Ok`.
#[test]
fn lost_surface_isnt_returned_from_run() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let fail = Rc::clone(&renderer.fail);
    let outcomes = vec![Some(RenderError::SurfaceLost), None];

    let result = run(Frames { fail, outcomes }, one_window(renderer));

    assert!(result.is_ok(), "{result:?}");
}

/// The error of a surface wider than the renderer can draw.
fn too_large() -> RenderError {
    RenderError::SurfaceTooLarge {
        size: PhysicalSize::new(20_000, 64),
        max: 16_384,
    }
}

// A surface too large to draw keeps the loop running: the error hooks hear of it once, and again
// only after a frame that drew.
#[test]
fn too_large_surface_is_reported_once_and_keeps_running() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    let fail = Rc::clone(&renderer.fail);
    let outcomes = vec![
        Some(too_large()),
        Some(too_large()),
        None,
        Some(too_large()),
    ];
    let seen = Rc::new(Cell::new(0));
    let hook_seen = Rc::clone(&seen);
    let mut runner = one_window(renderer);
    runner.hooks().on_error(move |error| {
        assert!(
            matches!(error, Error::Render(RenderError::SurfaceTooLarge { .. })),
            "{error:?}"
        );
        hook_seen.set(hook_seen.get() + 1);
    });

    let result = run(Frames { fail, outcomes }, runner);

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(seen.get(), 2);
}

// A too-large window's `wants_frame` hooks ask for no frame, even one that wants a frame every
// frame, and a change of its size asks for one again: a frame that's skipped at once has no vsync
// to wait on, and would spin the loop.
#[test]
fn too_large_surface_asks_for_no_frame_until_resized() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|runner| runner.hooks().wants_frame(|| true));
    *fixture.renderer.fail.borrow_mut() = Some(too_large());

    fixture.frame();
    assert!(fixture.cx.frames.is_empty(), "{:?}", fixture.cx.frames);

    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(32, 32, 1.0));
    assert_eq!(fixture.cx.frames, [FIRST]);
}

/// A host that makes every call of the seam once, recording what the app asked of it.
struct Scripted {
    cx: Rc<RefCell<Context>>,
    height: Property<f32>,
    frames_when_woken: Rc<RefCell<Vec<SurfaceId>>>,
}

impl Host for Scripted {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        let mut guard = self.cx.borrow_mut();
        let cx = &mut *guard;
        let mut buffer = pixels();
        app.started(cx, Waker::new(|| {}));
        app.surface_changed(cx, FIRST, info(64, 64, 1.0));
        app.frame(cx, FIRST, target(&mut buffer), Duration::ZERO);
        self.height.set(40.0);
        app.woken(cx);
        self.frames_when_woken.replace(cx.frames.clone());
        app.event(cx, HostEvent::CloseRequested { surface: FIRST });
        app.surface_lost(cx, FIRST, SurfaceLoss::Gone);
        Ok(())
    }
}

// `run`'s handler passes each host call to the runner: the window opens, frames are asked for and
// drawn, a woken write asks again, a close closes and exits without asking to draw the closing
// window, a loss releases the renderer.
#[test]
fn run_passes_every_host_call_to_the_runner() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, _) = application(&mut tree, &[("main", content.id)]);
    let renderer = Counter::default();
    let runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let cx = Rc::new(RefCell::new(Context::default()));
    let frames_when_woken = Rc::default();

    let result = run(
        Scripted {
            cx: Rc::clone(&cx),
            height: content.height,
            frames_when_woken: Rc::clone(&frames_when_woken),
        },
        runner,
    );

    assert!(result.is_ok(), "{result:?}");
    let cx = cx.borrow();
    assert_eq!(cx.opened.len(), 1);
    assert_eq!(*frames_when_woken.borrow(), [FIRST, FIRST]);
    assert_eq!(cx.frames, [FIRST, FIRST]);
    assert_eq!(renderer.rendered.get(), 1);
    assert_eq!(cx.closed, [FIRST]);
    assert!(cx.exited);
    assert_eq!(*renderer.lost.borrow(), [FIRST]);
}

/// A host whose loop can't block, like a browser's: it keeps the app and returns.
struct ReturnsAtOnce {
    app: Rc<RefCell<Option<Box<dyn AppHandler>>>>,
}

impl Host for ReturnsAtOnce {
    type Error = std::convert::Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, app: impl AppHandler + 'static) -> Result<(), std::convert::Infallible> {
        *self.app.borrow_mut() = Some(Box::new(app));
        Ok(())
    }
}

// `run` on a host that returns at once returns `Ok`, and a frame that fails later reaches
// `on_error`.
#[test]
fn host_that_returns_at_once_runs_ok() {
    let _turn = wake_turn();
    let renderer = Counter::default();
    *renderer.fail.borrow_mut() = Some(RenderError::Backend("no device".into()));
    let seen = Rc::new(Cell::new(0));
    let hook_seen = Rc::clone(&seen);
    let mut runner = one_window(renderer);
    runner
        .hooks()
        .on_error(move |_| hook_seen.set(hook_seen.get() + 1));
    let kept = Rc::new(RefCell::new(None));

    let result = run(
        ReturnsAtOnce {
            app: Rc::clone(&kept),
        },
        runner,
    );

    assert!(result.is_ok(), "{result:?}");
    let mut app = kept.borrow_mut().take().expect("the host kept the app");
    let mut cx = Context::default();
    let mut buffer = pixels();
    app.started(&mut cx, Waker::new(|| {}));
    app.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    app.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(seen.get(), 1);
    assert!(cx.exited);
}

// A window the host lost before ever reporting it, such as one that failed to open, is forgotten,
// and with no window left the app exits rather than running with none.
#[test]
fn window_that_failed_to_open_exits() {
    let _turn = wake_turn();
    let mut runner = one_window(Counter::default());
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));

    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Gone);

    assert!(cx.exited);
}

// With a window that failed to open, closing the other one, the last open window, exits.
#[test]
fn closing_the_last_open_window_exits_past_a_failed_one() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (first_root, _) = column(&mut tree, &[]);
    let (second_root, _) = column(&mut tree, &[]);
    let (application, _) =
        application(&mut tree, &[("first", first_root), ("second", second_root)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.surface_lost(&mut cx, SurfaceId::new(2), SurfaceLoss::Gone);
    assert!(!cx.exited);

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert!(cx.exited);
}

// A window lost while suspended keeps its place: it comes back on resume, so the app doesn't exit.
#[test]
fn suspended_window_is_kept() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Suspended);
    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(64, 64, 1.0));
    let stats = fixture.frame();

    assert!(!fixture.cx.exited);
    assert_eq!(fixture.cx.frames, [FIRST]);
    assert!(stats.rendered);
}

// A window the OS destroyed outside a suspend is gone for good, so with none left the app exits.
#[test]
fn destroyed_window_exits() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Gone);

    assert!(fixture.cx.exited);
    let rendered = fixture.renderer.rendered.get();
    let mut buffer = pixels();
    fixture
        .runner
        .frame(&mut fixture.cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(fixture.renderer.rendered.get(), rendered);
}

// A failed frame's message says a frame failed, and the renderer's error is its source, printed
// once by a chain reporter.
#[test]
fn render_error_shows_its_cause_once() {
    use std::error::Error as _;
    let error = Error::Render(RenderError::Backend("no device".into()));

    assert_eq!(error.to_string(), "a frame failed to render");
    assert_eq!(
        error.source().map(ToString::to_string),
        Some("no device".to_owned())
    );
}

/// A runner over `tree`'s `application`, started on a host with windows.
fn started(tree: UiTree, application: NodeId) -> (Runner<Counter>, Context) {
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    (runner, cx)
}

/// A tree with an Application holding one Surface per title, each showing a leaf 20 tall.
fn titled(titles: &[&str]) -> (UiTree, NodeId, Vec<NodeId>) {
    let mut tree = UiTree::new();
    let contents: Vec<(&str, NodeId)> = titles
        .iter()
        .map(|title| (*title, leaf(&mut tree, 20.0).id))
        .collect();
    let (application, surfaces) = application(&mut tree, &contents);
    (tree, application, surfaces)
}

// The runner exposes the application whose surfaces it presents.
#[test]
fn runner_returns_its_application() {
    let (tree, application, _) = titled(&["main"]);
    let runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);

    assert_eq!(runner.application(), application);
}

// Settings on the Application reach every Surface through inheritance, and a Surface's own value
// wins: the window opens at the Desktop size with the inherited chrome, resizable on both axes.
#[test]
fn surface_opens_at_desktop_size() {
    let _turn = wake_turn();
    let (mut tree, application, surfaces) = titled(&["main"]);
    Desktop::set_width(&mut tree, application, Some(300.0));
    Desktop::set_chrome(&mut tree, application, Chrome::None);
    Desktop::set_height(&mut tree, surfaces[0], Some(200.0));

    let (_runner, cx) = started(tree, application);

    assert_eq!(
        cx.opened,
        [WindowDesc {
            title: "main".into(),
            size: LogicalSize {
                width: Some(300.0),
                height: Some(200.0)
            },
            chrome: Chrome::None,
            resizable: Axes::BOTH,
        }]
    );
}

// A Desktop value the Application changes while its surfaces are open updates each of them.
#[test]
fn application_setting_updates_open_surfaces() {
    let _turn = wake_turn();
    let (mut tree, application, _) = titled(&["first", "second"]);
    let chrome = tree.attached_property(application, Desktop::CHROME);
    let (mut runner, mut cx) = started(tree, application);

    chrome.set(Chrome::None);
    runner.woken(&mut cx);

    let updated: Vec<(SurfaceId, Chrome)> = cx
        .updated
        .iter()
        .map(|(surface, desc)| (*surface, desc.chrome))
        .collect();
    assert_eq!(
        updated,
        [(FIRST, Chrome::None), (SurfaceId::new(2), Chrome::None)]
    );
}

// A new title updates the window once; settling again sends nothing.
#[test]
fn title_change_updates_once() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.title.set("renamed".to_owned());
    fixture.settle();
    fixture.settle();

    let titles: Vec<(SurfaceId, &str)> = fixture
        .cx
        .updated
        .iter()
        .map(|(surface, desc)| (*surface, desc.title.as_str()))
        .collect();
    assert_eq!(titles, [(FIRST, "renamed")]);
}

// A surface whose window description didn't change isn't updated.
#[test]
fn unchanged_surface_is_not_updated() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    fixture.title.set("renamed".to_owned());
    fixture.title.set("main".to_owned());
    fixture.settle();

    assert!(fixture.cx.updated.is_empty());
}

// The user closing a window writes IsOpen = false and closes it; setting IsOpen again opens a new
// window for the same surface.
#[test]
fn os_close_writes_is_open_and_reopens() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let is_open = surface(&tree, surfaces[0]).is_open;
    let (mut runner, mut cx) = started(tree, application);

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });
    assert!(!is_open.get());
    assert_eq!(cx.closed, [FIRST]);
    assert!(!cx.exited);

    is_open.set(true);
    runner.woken(&mut cx);

    let titles: Vec<&str> = cx.opened.iter().map(|desc| desc.title.as_str()).collect();
    assert_eq!(titles, ["first", "second", "first"]);
}

// A window that couldn't be created isn't opened again on the next settle, only after IsOpen goes
// false and then true.
#[test]
fn failed_open_is_not_retried() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["main"]);
    let is_open = surface(&tree, surfaces[0]).is_open;
    let (mut runner, mut cx) = started(tree, application);

    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Gone);
    runner.woken(&mut cx);
    assert_eq!(cx.opened.len(), 1);
    assert!(cx.exited);

    is_open.set(false);
    runner.woken(&mut cx);
    is_open.set(true);
    runner.woken(&mut cx);
    assert_eq!(cx.opened.len(), 2);
}

// A surface taken out of the Application closes its window; the other stays.
#[test]
fn removed_surface_closes() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let second = surfaces[1];
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.parent(TreeKind::Logical, second).is_some() {
            tree.detach(TreeKind::Logical, second);
            tree.detach(TreeKind::Visual, second);
        }
    });
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    let mut buffer = pixels();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(cx.closed, [SurfaceId::new(2)]);
    assert!(!cx.exited);
}

// An Application with no Surface has nothing to show, so the app exits.
#[test]
fn empty_application_exits() {
    let _turn = wake_turn();
    let (tree, application, _) = titled(&[]);

    let (_runner, cx) = started(tree, application);

    assert!(cx.exited);
}

// The root a runner presents must be a node of its tree: an id with no live node there is refused.
#[test]
#[should_panic(expected = "isn't in the tree")]
fn application_must_be_in_the_tree() {
    let (_, application, _) = titled(&["main"]);

    let _ = Runner::new(
        UiTree::new(),
        Counter::default(),
        Box::new(engine()),
        application,
    );
}

// Only Surfaces may be an Application's children.
#[test]
#[should_panic(expected = "isn't a Surface")]
fn application_child_must_be_a_surface() {
    let _turn = wake_turn();
    let (mut tree, application, _) = titled(&[]);
    let stray = leaf(&mut tree, 20.0);
    tree.add_child(TreeKind::Logical, application, stray.id);

    let _ = started(tree, application);
}

// A host without windows binds open surfaces to the surfaces it reports, in tree order.
#[test]
fn windowless_host_binds_in_tree_order() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let drawn = Rc::new(Cell::new(None));
    let hook_drawn = Rc::clone(&drawn);
    runner
        .hooks()
        .after_present(move |_, root, _| hook_drawn.set(Some(root)));
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, SurfaceId::new(9), info(64, 64, 1.0));

    runner.frame(
        &mut cx,
        SurfaceId::new(9),
        target(&mut buffer),
        Duration::ZERO,
    );

    assert!(cx.opened.is_empty());
    assert!(!cx.exited);
    assert_eq!(drawn.get(), Some(surfaces[0]));
}

// A host surface reported before any Surface takes it asks for a frame as soon as one does.
#[test]
fn lent_surface_reported_first_is_drawn_once_bound() {
    let _turn = wake_turn();
    let (tree, application, _) = titled(&["first"]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };

    runner.surface_changed(&mut cx, SurfaceId::new(9), info(64, 64, 1.0));
    runner.started(&mut cx, Waker::new(|| {}));

    assert_eq!(cx.frames, [SurfaceId::new(9)]);
}

// A spare host surface, one no Surface holds, reported again keeps its newest size for the Surface
// that takes it.
#[test]
fn spare_surface_reported_again_keeps_its_newest_size() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (first, second) = (leaf(&mut tree, 20.0), leaf(&mut tree, 20.0));
    let (application, surfaces) =
        application(&mut tree, &[("first", first.id), ("second", second.id)]);
    let opened = surface(&tree, surfaces[1]).is_open;
    opened.set(false);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let seen = Rc::new(Cell::new(None));
    let hook_seen = Rc::clone(&seen);
    runner.hooks().after_present(move |tree, _, _| {
        hook_seen.set(
            tree.get_as::<Leaf>(second.id)
                .and_then(|leaf| leaf.seen.get()),
        )
    });
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    for (id, size) in [(9, 64), (10, 64), (11, 64), (10, 32)] {
        runner.surface_changed(&mut cx, SurfaceId::new(id), info(size, size, 1.0));
    }

    opened.set(true);
    runner.woken(&mut cx);
    runner.frame(
        &mut cx,
        SurfaceId::new(10),
        target(&mut buffer),
        Duration::ZERO,
    );

    assert_eq!(seen.get(), Some(Size::new(32.0, 32.0)));
}

// A spare host surface the host loses is forgotten: a Surface opened later doesn't take it.
#[test]
fn lost_spare_surface_is_forgotten() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let opened = surface(&tree, surfaces[1]).is_open;
    opened.set(false);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, SurfaceId::new(9), info(64, 64, 1.0));
    runner.surface_changed(&mut cx, SurfaceId::new(10), info(64, 64, 1.0));
    runner.surface_lost(&mut cx, SurfaceId::new(10), SurfaceLoss::Gone);

    opened.set(true);
    runner.woken(&mut cx);

    assert_eq!(cx.frames, [SurfaceId::new(9)]);
}

// On a host without windows, a closed surface gives its host surface to the next open one.
#[test]
fn closed_surface_frees_its_host_surface() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let first_open = surface(&tree, surfaces[0]).is_open;
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let drawn = Rc::new(Cell::new(None));
    let hook_drawn = Rc::clone(&drawn);
    runner
        .hooks()
        .after_present(move |_, root, _| hook_drawn.set(Some(root)));
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, SurfaceId::new(9), info(64, 64, 1.0));

    first_open.set(false);
    runner.woken(&mut cx);
    runner.frame(
        &mut cx,
        SurfaceId::new(9),
        target(&mut buffer),
        Duration::ZERO,
    );

    assert_eq!(drawn.get(), Some(surfaces[1]));
    assert!(cx.closed.is_empty());
}

// A window whose content sizes it opens at the content's measured size, and the user can't resize
// those axes.
#[test]
fn surface_opens_measured_to_content() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let top = leaf(&mut tree, 20.0);
    let bottom = leaf(&mut tree, 30.0);
    let (content, _) = column(&mut tree, &[top.id, bottom.id]);
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::WidthAndHeight);

    let (_runner, cx) = started(tree, application);

    assert_eq!(
        cx.opened[0].size,
        LogicalSize {
            width: Some(10.0),
            height: Some(50.0)
        }
    );
    assert_eq!(cx.opened[0].resizable, Axes::NONE);
}

/// A runner whose one window sizes to a `TemplateHost` that builds `build`, with the host's
/// template property.
fn templated_window(
    build: fn(&mut UiTree) -> NodeId,
) -> (Runner<Counter>, Context, Property<Option<ControlTemplate>>) {
    let mut tree = UiTree::new();
    let host = tree.alloc_typed(TemplateHost::new(build));
    let template = *host.get(&tree).template();
    let (application, surfaces) = application(&mut tree, &[("main", host.id())]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::WidthAndHeight);
    let (runner, cx) = started(tree, application);
    (runner, cx, template)
}

// A window whose content has a template opens at the size of the template's instance, and the first
// frame doesn't resize it.
#[test]
fn a_templated_window_opens_at_its_template_size() {
    let _turn = wake_turn();
    let (mut runner, mut cx, _) = templated_window(|tree| leaf(tree, 20.0).id);
    let mut buffer = pixels();

    runner.surface_changed(&mut cx, FIRST, info(10, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(
        cx.opened[0].size,
        LogicalSize {
            width: Some(10.0),
            height: Some(20.0)
        }
    );
    assert!(cx.updated.is_empty());
}

// A template written between frames resizes the window in the settle that sees it, not a frame
// later.
#[test]
fn a_template_written_between_frames_resizes_the_window_in_that_settle() {
    let _turn = wake_turn();
    let (mut runner, mut cx, template) = templated_window(|tree| leaf(tree, 20.0).id);
    let replacement = TemplateHost::new(|tree| leaf(tree, 40.0).id)
        .template()
        .get()
        .unwrap();
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(10, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    cx.clear();

    template.set(Some(replacement));
    runner.woken(&mut cx);

    let sizes: Vec<LogicalSize> = cx.updated.iter().map(|(_, desc)| desc.size).collect();
    assert_eq!(
        sizes,
        [LogicalSize {
            width: Some(10.0),
            height: Some(40.0)
        }]
    );
}

// When the OS gives a content-sized window another size than requested, such as clamping it to
// the screen, the runner doesn't ask again.
#[test]
fn size_to_content_settles() {
    let _turn = wake_turn();
    let (mut tree, application, surfaces) = titled(&["main"]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let (mut runner, mut cx) = started(tree, application);
    let mut buffer = pixels();

    runner.surface_changed(&mut cx, FIRST, info(64, 10, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(
        cx.opened[0].size,
        LogicalSize {
            width: None,
            height: Some(20.0)
        }
    );
    assert!(cx.updated.is_empty());
}

// A window the OS makes shorter than the content that sizes its height, such as one clamped to the
// screen, still lays the content out at its full height, across the host's width.
#[test]
fn clamped_window_lays_content_out_at_its_desired_size() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, surfaces) = application(&mut tree, &[("main", content.id)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let (mut runner, mut cx) = started(tree, application);
    let seen = Rc::new(Cell::new(None));
    let hook_seen = Rc::clone(&seen);
    runner.hooks().after_present(move |tree, _, _| {
        hook_seen.set(
            tree.get_as::<Leaf>(content.id)
                .and_then(|leaf| leaf.seen.get()),
        )
    });
    let mut buffer = pixels();

    runner.surface_changed(&mut cx, FIRST, info(64, 10, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(seen.get(), Some(Size::new(64.0, 20.0)));
}

// A window that stops sizing to its content at the same size draws again, laid out at the window's
// height instead of the content's.
#[test]
fn size_to_content_change_requests_a_frame() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, surfaces) = application(&mut tree, &[("main", content.id)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let sizes = tree.attached_property(surfaces[0], Desktop::SIZE_TO_CONTENT);
    let (mut runner, mut cx) = started(tree, application);
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(64, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    cx.clear();

    sizes.set(SizeToContent::Manual);
    runner.woken(&mut cx);

    assert_eq!(cx.frames, [FIRST]);
}

// Content that grows resizes a window sized to it, once.
#[test]
fn content_growth_resizes_window() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, surfaces) = application(&mut tree, &[("main", content.id)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let (mut runner, mut cx) = started(tree, application);
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(64, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    content.height.set(40.0);
    runner.woken(&mut cx);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    let sizes: Vec<LogicalSize> = cx.updated.iter().map(|(_, desc)| desc.size).collect();
    assert_eq!(
        sizes,
        [LogicalSize {
            width: None,
            height: Some(40.0)
        }]
    );
}

// Content that shrinks resizes a window sized to it too, once.
#[test]
fn shrinking_content_resizes_window() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, surfaces) = application(&mut tree, &[("main", content.id)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let (mut runner, mut cx) = started(tree, application);
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(64, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    content.height.set(10.0);
    runner.woken(&mut cx);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    let sizes: Vec<LogicalSize> = cx.updated.iter().map(|(_, desc)| desc.size).collect();
    assert_eq!(
        sizes,
        [LogicalSize {
            width: None,
            height: Some(10.0)
        }]
    );
}

// A surface on a host without windows fills its host surface: SizeToContent doesn't apply.
#[test]
fn windowless_surface_ignores_size_to_content() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = leaf(&mut tree, 20.0);
    let (application, surfaces) = application(&mut tree, &[("main", content.id)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::WidthAndHeight);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let seen = Rc::new(Cell::new(None));
    let hook_seen = Rc::clone(&seen);
    let leaf_id = content.id;
    runner.hooks().after_present(move |tree, _, _| {
        hook_seen.set(
            tree.get_as::<Leaf>(leaf_id)
                .and_then(|leaf| leaf.seen.get()),
        )
    });
    let mut cx = Context {
        windowless: true,
        ..Context::default()
    };
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, SurfaceId::new(9), info(64, 64, 1.0));

    runner.frame(
        &mut cx,
        SurfaceId::new(9),
        target(&mut buffer),
        Duration::ZERO,
    );

    assert_eq!(seen.get(), Some(Size::new(64.0, 64.0)));
    assert!(cx.updated.is_empty());
}

// A new width for a window whose content sizes its height measures the content at that width
// before updating the window, so the height sent with it fits.
#[test]
fn width_change_measures_content_at_the_new_width() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = tree.alloc(Box::new(Wrap::Down));
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    let width = tree.attached_property(surfaces[0], Desktop::WIDTH);
    width.set(Some(50.0));
    let (mut runner, mut cx) = started(tree, application);

    width.set(Some(100.0));
    runner.woken(&mut cx);

    assert_eq!(
        cx.opened[0].size,
        LogicalSize {
            width: Some(50.0),
            height: Some(20.0)
        }
    );
    let sizes: Vec<LogicalSize> = cx.updated.iter().map(|(_, desc)| desc.size).collect();
    assert_eq!(
        sizes,
        [LogicalSize {
            width: Some(100.0),
            height: Some(10.0)
        }]
    );
}

// A user resizing a window whose content sizes its height, at scale 2, refits the height to the
// new logical width at once, before a frame draws at the old height.
#[test]
fn host_width_refits_content_height_before_the_frame() {
    let _turn = wake_turn();
    assert_eq!(
        refit(SizeToContent::Height, Wrap::Down, info(100, 40, 2.0)),
        [LogicalSize {
            width: None,
            height: Some(20.0)
        }]
    );
}

// Turned, a window whose content sizes its width refits it to the new logical height.
#[test]
fn host_height_refits_content_width_before_the_frame() {
    let _turn = wake_turn();
    assert_eq!(
        refit(SizeToContent::Width, Wrap::Across, info(40, 100, 2.0)),
        [LogicalSize {
            width: Some(20.0),
            height: None
        }]
    );
}

// Once its Desktop.Width is applied, a window whose content sizes its height takes the width the
// user resizes it to: the height refits to it, and the next frames measure nothing again.
#[test]
fn host_width_wins_over_an_applied_desktop_width() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let content = tree.alloc(Box::new(Wrap::Down));
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::Height);
    tree.attached_property(surfaces[0], Desktop::WIDTH)
        .set(Some(50.0));
    let (mut runner, mut cx) = started(tree, application);
    let stats = StatsLog::attach(&mut runner);
    let mut buffer = pixels();

    runner.surface_changed(&mut cx, FIRST, info(100, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    runner.woken(&mut cx);
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    let sizes: Vec<LogicalSize> = cx.updated.iter().map(|(_, desc)| desc.size).collect();
    assert_eq!(
        sizes,
        [LogicalSize {
            width: Some(50.0),
            height: Some(10.0)
        }]
    );
    assert_eq!(stats.last(surfaces[0]).map(|frame| frame.measured), Some(0));
}

/// The sizes the runner sends after the host reports `info` for a window sized to `content` on
/// `sizes`.
fn refit(sizes: SizeToContent, content: Wrap, info: SurfaceInfo) -> Vec<LogicalSize> {
    let mut tree = UiTree::new();
    let content = tree.alloc(Box::new(content));
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], sizes);
    let (mut runner, mut cx) = started(tree, application);

    runner.surface_changed(&mut cx, FIRST, info);

    cx.updated.iter().map(|(_, desc)| desc.size).collect()
}

// A surface must be a visual child of the Application too, so no surface draws inside another;
// a hook that nests another surface under the one being drawn is caught before anything renders.
#[test]
fn surface_nested_in_another_panics_before_rendering() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let (first, second) = (surfaces[0], surfaces[1]);
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.parent(TreeKind::Visual, second) != Some(first) {
            tree.detach(TreeKind::Visual, second);
            tree.add_child(TreeKind::Visual, first, second);
        }
    });
    let mut buffer = pixels();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    }));

    let message = result.expect_err("nesting a surface panics");
    let message = message.downcast_ref::<String>().map_or("", String::as_str);
    assert!(
        message.contains("isn't a visual child of the Application"),
        "{message}"
    );
    assert_eq!(renderer.rendered.get(), 0);
}

// A hook that takes the surface being drawn out of the Application closes its window instead of
// drawing it once more.
#[test]
fn surface_removed_by_a_hook_isnt_drawn() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let first = surfaces[0];
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.parent(TreeKind::Logical, first).is_some() {
            tree.detach(TreeKind::Logical, first);
        }
    });
    let mut buffer = pixels();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(renderer.rendered.get(), 0);
    assert_eq!(cx.closed, [FIRST]);
}

// A hook that gives the Application a child that isn't a Surface is caught before anything
// renders.
#[test]
fn application_child_added_by_a_hook_panics_before_rendering() {
    let _turn = wake_turn();
    let (mut tree, application, _) = titled(&["main"]);
    let stray = leaf(&mut tree, 20.0).id;
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.parent(TreeKind::Logical, stray).is_none() {
            tree.add_child(TreeKind::Logical, application, stray);
        }
    });
    let mut buffer = pixels();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    }));

    let message = result.expect_err("a stray child panics");
    let message = message.downcast_ref::<String>().map_or("", String::as_str);
    assert!(message.contains("isn't a Surface"), "{message}");
    assert_eq!(renderer.rendered.get(), 0);
}

// A surface taken out of the Application but left inside another surface's visual subtree is
// caught before the outer surface draws it.
#[test]
fn surface_detached_into_another_panics_before_rendering() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let (first, second) = (surfaces[0], surfaces[1]);
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.parent(TreeKind::Logical, second).is_some() {
            tree.detach(TreeKind::Logical, second);
            tree.detach(TreeKind::Visual, second);
            tree.add_child(TreeKind::Visual, first, second);
        }
    });
    let mut buffer = pixels();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    }));

    let message = result.expect_err("a surface inside another panics");
    let message = message.downcast_ref::<String>().map_or("", String::as_str);
    assert!(message.contains("is inside the Surface"), "{message}");
    assert_eq!(renderer.rendered.get(), 0);
}

// A surface built inside another surface's content is caught at the first settle, before any
// window opens.
#[test]
fn surface_nested_from_the_start_panics_at_started() {
    let _turn = wake_turn();
    let (mut tree, application, surfaces) = titled(&["first", "second"]);
    let (first, second) = (surfaces[0], surfaces[1]);
    tree.detach(TreeKind::Logical, second);
    tree.detach(TreeKind::Visual, second);
    tree.add_child(TreeKind::Visual, first, second);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner.started(&mut cx, Waker::new(|| {}));
    }));

    let message = result.expect_err("nesting a surface panics");
    let message = message.downcast_ref::<String>().map_or("", String::as_str);
    assert!(message.contains("is inside the Surface"), "{message}");
    assert!(cx.opened.is_empty());
}

// A surface nested inside a closed surface is caught too: the rule is about the tree, not about
// what is drawn.
#[test]
fn surface_nested_in_a_closed_surface_panics_at_started() {
    let _turn = wake_turn();
    let (mut tree, application, surfaces) = titled(&["first", "second", "third"]);
    let (first, third) = (surfaces[0], surfaces[2]);
    surface(&tree, first).is_open.set(false);
    tree.detach(TreeKind::Logical, third);
    tree.detach(TreeKind::Visual, third);
    tree.add_child(TreeKind::Visual, first, third);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner.started(&mut cx, Waker::new(|| {}));
    }));

    let message = result.expect_err("nesting a surface panics");
    let message = message.downcast_ref::<String>().map_or("", String::as_str);
    assert!(message.contains("is inside the Surface"), "{message}");
}

// A hook that frees a bound surface closes its window at the frame's settle, and the other surface
// is drawn.
#[test]
fn surface_freed_by_a_hook_closes_its_window() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let second = surfaces[1];
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.hooks().before_layout(move |tree, _, _, _| {
        if tree.contains(second) {
            tree.free(second);
        }
    });
    let mut buffer = pixels();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(cx.closed, [SurfaceId::new(2)]);
    assert_eq!(renderer.rendered.get(), 1);
}

// A hook that closes the surface being drawn closes its window instead of drawing it once more.
#[test]
fn surface_closed_by_a_hook_isnt_drawn() {
    let _turn = wake_turn();
    let (tree, application, surfaces) = titled(&["first", "second"]);
    let is_open = surface(&tree, surfaces[0]).is_open;
    let renderer = Counter::default();
    let mut runner = Runner::new(tree, renderer.clone(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner
        .hooks()
        .before_layout(move |_, _, _, _| is_open.set(false));
    let mut buffer = pixels();

    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(renderer.rendered.get(), 0);
    assert_eq!(cx.closed, [FIRST]);
}

// Every surface's layout shapes its text with the one engine the runner was given.
#[test]
fn one_engine_serves_every_surface() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (first, _) = label(&mut tree, "first");
    let (second, _) = label(&mut tree, "second");
    let (application, _) = application(&mut tree, &[("one", first), ("two", second)]);
    let text = Recorder::default();
    let mut runner = Runner::new(
        tree,
        Counter::default(),
        Box::new(text.clone()),
        application,
    );
    let mut cx = Context::default();

    runner.started(&mut cx, Waker::new(|| {}));
    for id in [1, 2] {
        let surface = SurfaceId::new(id);
        runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
        runner.frame(&mut cx, surface, target(&mut pixels()), Duration::ZERO);
    }

    let mut asked = text.asked.borrow().clone();
    asked.sort();
    asked.dedup();
    assert_eq!(asked, ["first", "second"]);
}

// A window its content sizes is opened at the size of the text, measured through the engine.
#[test]
fn content_sized_window_measures_text() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (content, _) = label(&mut tree, "twelve chars");
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::WidthAndHeight);
    let mut runner = Runner::new(
        tree,
        Counter::default(),
        Box::new(Recorder::default()),
        application,
    );
    let mut cx = Context::default();

    runner.started(&mut cx, Waker::new(|| {}));

    assert_eq!(
        cx.opened[0].size,
        LogicalSize {
            width: Some(96.0),
            height: Some(16.0)
        }
    );
}

// A screen reader that starts reading gives an idle window a frame, and each such frame hands over
// the whole tree: the surface, its content and the two leaves.
#[test]
fn accessibility_request_draws_the_whole_tree() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    fixture.cx.reading.push(FIRST);

    let mut wholes = Vec::new();
    for _ in 0..2 {
        fixture.cx.clear();
        fixture.runner.event(
            &mut fixture.cx,
            HostEvent::AccessibilityRequested { surface: FIRST },
        );
        assert_eq!(fixture.cx.frames, [FIRST]);
        fixture.frame();
        let (surface, update) = fixture.cx.accessibility_updates.pop().expect("an update");
        wholes.push((surface, update.tree.is_some(), update.nodes.len()));
    }

    assert_eq!(wholes, [(FIRST, true, 4); 2]);
}

// A screen reader that starts again on a suspended window asks for no frame; the window's first
// frame after it comes back hands over the whole tree.
#[test]
fn accessibility_request_waits_for_a_suspended_window() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    fixture.cx.reading.push(FIRST);
    fixture.runner.event(
        &mut fixture.cx,
        HostEvent::AccessibilityRequested { surface: FIRST },
    );
    fixture.frame();
    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Suspended);
    fixture.cx.clear();

    fixture.runner.event(
        &mut fixture.cx,
        HostEvent::AccessibilityRequested { surface: FIRST },
    );
    let asked = std::mem::take(&mut fixture.cx.frames);
    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(64, 64, 1.0));
    fixture.frame();

    let (_, update) = fixture.cx.accessibility_updates.pop().expect("an update");
    assert_eq!((asked, update.tree.is_some()), (vec![], true));
}

// Each raw input event runs the after-drain hook once and asks for no frame.
#[test]
fn input_events_only_settle() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    let runs = count_after_drain(&mut fixture.runner);
    let position = PhysicalPoint { x: 12.0, y: 24.0 };
    let modifiers = Modifiers::default();
    for event in [
        HostEvent::Pointer {
            surface: FIRST,
            pointer: Pointer {
                id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                phase: PointerPhase::Move,
                position,
                buttons: PointerButtons::default(),
                pressure: None,
                tilt: None,
                modifiers,
            },
        },
        HostEvent::PointerWheel {
            surface: FIRST,
            wheel: PointerWheel {
                delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
                position,
                modifiers,
            },
        },
        key_in(FIRST),
        HostEvent::TextInput {
            surface: FIRST,
            text: TextInput { text: "a".into() },
        },
    ] {
        let before = runs.get();
        fixture.runner.event(&mut fixture.cx, event);
        assert_eq!(runs.get(), before + 1);
        assert!(fixture.cx.frames.is_empty());
    }
}

// A screen reader on a surface the runner doesn't present, and the app's background and foreground
// events, ask for no frame.
#[test]
fn other_events_ask_for_no_frame() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});

    for event in [
        HostEvent::AccessibilityRequested {
            surface: SurfaceId::new(9),
        },
        HostEvent::Suspended,
        HostEvent::Resumed,
    ] {
        fixture.runner.event(&mut fixture.cx, event);
    }

    assert!(fixture.cx.frames.is_empty());
}

const DELAY: Duration = Duration::from_millis(50);

/// Starts the standard window on a clock the test can advance.
fn timed_window() -> (Runner<Counter>, Context, ManualClock) {
    let clock = ManualClock::default();
    let mut cx = Context {
        clock: clock.clock(),
        ..Context::default()
    };
    let mut runner = one_window(Counter::default());
    runner.started(&mut cx, Waker::new(|| {}));
    (runner, cx, clock)
}

/// Reports completion of a timer started inside a future.
fn after_delay() -> Rc<Cell<bool>> {
    let done = Rc::new(Cell::new(false));
    let completed = Rc::clone(&done);
    Dispatcher::spawn(async move {
        Dispatcher::timer(DELAY).await;
        completed.set(true);
    })
    .detach();
    done
}

// A timer started after startup runs on this host's clock.
#[test]
fn started_sets_the_dispatcher_clock() {
    let _turn = wake_turn();
    let (mut runner, mut cx, clock) = timed_window();
    let done = after_delay();
    runner.woken(&mut cx);
    assert!(!done.get());
    clock.advance(DELAY);
    runner.woken(&mut cx);
    assert!(done.get());
}

// The first drain can poll a future that was spawned while the application was built.
#[test]
fn a_future_spawned_before_the_start_awaits_a_timer() {
    let _turn = wake_turn();
    let done = after_delay();
    let (mut runner, mut cx, clock) = timed_window();
    assert!(!done.get());
    clock.advance(DELAY);
    runner.woken(&mut cx);
    assert!(done.get());
}

// The handler passed to the host by run forwards the absolute deadline from idle.
#[test]
fn idle_returns_the_next_timer_deadline() {
    let _turn = wake_turn();
    let kept = Rc::new(RefCell::new(None));
    let host = ReturnsAtOnce {
        app: Rc::clone(&kept),
    };
    run(host, one_window(Counter::default())).unwrap();
    let mut app = kept.borrow_mut().take().unwrap();
    let clock = ManualClock::default();
    let mut cx = Context {
        clock: clock.clock(),
        ..Context::default()
    };
    app.started(&mut cx, Waker::new(|| {}));
    clock.advance(DELAY);
    let _task = Dispatcher::spawn(Dispatcher::timer(DELAY));

    assert_eq!(app.idle(&mut cx), Some(DELAY * 2));
}

// The host can sleep indefinitely with empty queues and no timer.
#[test]
fn idle_returns_none_with_no_timer() {
    let _turn = wake_turn();
    let (mut runner, mut cx, _) = timed_window();
    assert_eq!(runner.idle(&mut cx), None);
}

// A requested frame draws before any background work runs.
#[test]
fn idle_runs_background_work_after_the_frame() {
    let _turn = wake_turn();
    let done = Rc::new(Cell::new(false));
    let completed = Rc::clone(&done);
    Dispatcher::post_local_with(Priority::Background, move || completed.set(true));
    let mut fixture = Fixture::new(|_| {});
    assert_eq!(fixture.renderer.rendered.get(), 1);
    assert!(!done.get());

    assert_eq!(fixture.runner.idle(&mut fixture.cx), None);
    assert!(done.get());
}

// Background work takes precedence over a future deadline until its last job runs.
#[test]
fn idle_returns_zero_while_background_work_is_left() {
    let _turn = wake_turn();
    let (mut runner, mut cx, _) = timed_window();
    let _task = Dispatcher::spawn(Dispatcher::timer(DELAY));
    Dispatcher::post_local_with(Priority::Background, || {});
    Dispatcher::post_local_with(Priority::Background, || {});

    assert_eq!(runner.idle(&mut cx), Some(Duration::ZERO));
    assert_eq!(runner.idle(&mut cx), Some(DELAY));
}

// A background job can leave work for a normal job in the following settle.
#[test]
fn idle_checks_for_background_work_after_settle() {
    let _turn = wake_turn();
    let (mut runner, mut cx, _) = timed_window();
    Dispatcher::post_local_with(Priority::Background, || {
        Dispatcher::post_local(|| Dispatcher::post_local_with(Priority::Background, || {}));
    });

    assert_eq!(runner.idle(&mut cx), Some(Duration::ZERO));
    assert_eq!(runner.idle(&mut cx), None);
}

// The idle settle consumes pending writes and requests a frame.
#[test]
fn a_background_write_requests_a_frame() {
    let _turn = wake_turn();
    let mut fixture = Fixture::new(|_| {});
    let color = fixture.top.color;
    Dispatcher::post_local_with(Priority::Background, move || {
        common::set_color(color, 0x00ff00)
    });

    assert_eq!(fixture.runner.idle(&mut fixture.cx), None);
    assert_eq!(fixture.cx.frames, [FIRST]);
}

/// A press of the primary mouse button at the physical point `x`, `y` of the window.
fn press(x: f32, y: f32) -> HostEvent {
    HostEvent::Pointer {
        surface: FIRST,
        pointer: Pointer {
            id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            phase: PointerPhase::Down(PointerButton::Primary),
            position: PhysicalPoint { x, y },
            buttons: PointerButtons::default(),
            pressure: None,
            tilt: None,
            modifiers: Modifiers::default(),
        },
    }
}

/// The `a` key going down in `surface`.
fn key_in(surface: SurfaceId) -> HostEvent {
    HostEvent::Key {
        surface,
        key: key_a(),
    }
}

// A press reaches the element under it, and the handler sees its position in logical pixels: the
// physical point over the surface's scale.
#[test]
fn a_pointer_press_reaches_the_element_under_it() {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        POINTER_PRESSED.subscribe(tree, nodes.content, move |cx, args| {
            store
                .borrow_mut()
                .push((cx.source(), args.location.position));
            Handled::No
        });
    });
    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(128, 128, 2.0));
    fixture.frame();

    fixture.runner.event(&mut fixture.cx, press(40.0, 20.0));

    assert_eq!(*seen.borrow(), [(fixture.top.id, Point::new(20.0, 10.0))]);
}

// A key reaches the surface's root with no frame drawn and no surface size reported.
#[test]
fn a_key_reaches_the_surface_root_before_any_frame() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (content, _) = column(&mut tree, &[]);
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    let keys = Rc::new(Cell::new(0));
    let counted = Rc::clone(&keys);
    KEY_DOWN.subscribe(&mut tree, surfaces[0], move |_, _| {
        counted.set(counted.get() + 1);
        Handled::No
    });
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));

    runner.event(&mut cx, key_in(FIRST));

    assert_eq!(keys.get(), 1);
}

// Input for a surface the runner doesn't know, or one that is suspended, is dropped.
#[test]
fn input_for_an_unknown_or_suspended_surface_is_dropped() {
    let _turn = wake_turn();
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        KEY_DOWN.subscribe(tree, nodes.surface, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    fixture
        .runner
        .event(&mut fixture.cx, key_in(SurfaceId::new(9)));
    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Suspended);

    fixture.runner.event(&mut fixture.cx, key_in(FIRST));

    assert_eq!(calls.get(), 0);
}

// A write a handler makes asks for a frame in the same call.
#[test]
fn a_handler_write_asks_for_a_frame() {
    let _turn = wake_turn();
    let mut fixture = Fixture::prepared(|tree, nodes| {
        let color = nodes.top.color;
        KEY_DOWN.subscribe(tree, nodes.surface, move |_, _| {
            common::set_color(color, 0x00ff00);
            Handled::No
        });
    });

    fixture.runner.event(&mut fixture.cx, key_in(FIRST));

    assert_eq!(fixture.cx.frames, [FIRST]);
}

// A drawn frame checks again what a still pointer is over: an element that shrank away from it is
// exited.
#[test]
fn a_drawn_frame_refreshes_what_the_pointer_is_over() {
    let _turn = wake_turn();
    let exits = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&exits);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        POINTER_EXITED.subscribe(tree, nodes.top.id, move |cx, _| {
            store.borrow_mut().push(cx.source());
            Handled::No
        });
    });
    let mut enter = press(10.0, 10.0);
    if let HostEvent::Pointer { pointer, .. } = &mut enter {
        pointer.phase = PointerPhase::Enter;
    }
    fixture.runner.event(&mut fixture.cx, enter);
    fixture.top.height.set(0.0);
    fixture.settle();

    fixture.frame();

    assert_eq!(*exits.borrow(), [fixture.top.id]);
}

thread_local! {
    /// The parts a template built by `entered_part` or `other_entered_part` had entered, in order.
    static ENTERED_PARTS: RefCell<Vec<(&'static str, NodeId)>> = const { RefCell::new(Vec::new()) };
}

/// Builds a leaf that records its own entry under `name`.
fn recording_part(tree: &mut UiTree, name: &'static str) -> NodeId {
    let part = leaf(tree, 20.0).id;
    POINTER_ENTERED.subscribe(tree, part, move |cx, _| {
        ENTERED_PARTS.with(|parts| parts.borrow_mut().push((name, cx.source())));
        Handled::No
    });
    part
}

/// The first template's part.
fn entered_part(tree: &mut UiTree) -> NodeId {
    recording_part(tree, "first")
}

/// The replacement template's part.
fn other_entered_part(tree: &mut UiTree) -> NodeId {
    recording_part(tree, "second")
}

// A press reaches the control through its template part, and replacing the template while the
// pointer rests there frees the part, enters its successor and leaves the control alone.
#[test]
fn a_replaced_template_part_is_freed_and_its_successor_entered() {
    let _turn = wake_turn();
    ENTERED_PARTS.with(|parts| parts.borrow_mut().clear());
    let mut tree = UiTree::new();
    let host = tree.alloc_typed(TemplateHost::new(entered_part));
    let control = host.id();
    let template = *host.get(&tree).template();
    let replacement = TemplateHost::new(other_entered_part)
        .template()
        .get()
        .unwrap();
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let host_events = Rc::new(RefCell::new(Vec::new()));
    let pressed_log = Rc::clone(&pressed);
    POINTER_PRESSED.subscribe(&mut tree, control, move |cx, _| {
        pressed_log.borrow_mut().push(cx.source());
        Handled::No
    });
    let (entered_log, exited_log) = (Rc::clone(&host_events), Rc::clone(&host_events));
    POINTER_ENTERED.subscribe(&mut tree, control, move |_, _| {
        entered_log.borrow_mut().push("entered");
        Handled::No
    });
    POINTER_EXITED.subscribe(&mut tree, control, move |_, _| {
        exited_log.borrow_mut().push("exited");
        Handled::No
    });
    let (application, _) = application(&mut tree, &[("main", control)]);
    let (mut runner, mut cx) = started(tree, application);
    let first_part = Rc::new(Cell::new(None));
    let old_is_freed = Rc::new(Cell::new(false));
    let (seen_part, freed) = (Rc::clone(&first_part), Rc::clone(&old_is_freed));
    runner.hooks().after_present(move |tree, _, _| {
        let part = tree
            .children(TreeKind::Visual, control)
            .next()
            .expect("the control has a visual child");
        match seen_part.get() {
            None => seen_part.set(Some(part)),
            Some(first) => freed.set(!tree.contains(first)),
        }
    });
    let mut buffer = pixels();
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    let first = first_part.get().expect("the first frame drew the part");

    runner.event(&mut cx, press(10.0, 10.0));
    let events_before = host_events.borrow().len();
    template.set(Some(replacement));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);

    assert_eq!(*pressed.borrow(), [first]);
    assert!(old_is_freed.get());
    let entered = ENTERED_PARTS.with(|parts| parts.borrow().clone());
    assert_eq!(
        entered.first().map(|(name, id)| (*name, *id)),
        Some(("first", first))
    );
    assert_eq!(entered.last().map(|(name, _)| *name), Some("second"));
    assert_eq!(entered.len(), 2);
    assert_eq!(host_events.borrow()[events_before..], [] as [&str; 0]);
}

// A write an `after_present` hook makes is hit-tested after the frame that draws it, not before:
// hiding the column in a hook exits nothing until the next drawn frame.
#[test]
fn a_hook_write_after_present_is_not_hit_tested_before_it_is_drawn() {
    let _turn = wake_turn();
    let exits = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&exits);
    let visible = Rc::new(Cell::new(None));
    let handle = Rc::clone(&visible);
    let hide = Rc::new(Cell::new(false));
    let armed = Rc::clone(&hide);
    let mut fixture = Fixture::build(
        Context::default(),
        |tree, nodes| {
            visible.set(Some(nodes.content_visible));
            POINTER_EXITED.subscribe(tree, nodes.top.id, move |cx, _| {
                store.borrow_mut().push(cx.source());
                Handled::No
            });
        },
        |runner| {
            runner.hooks().after_present(move |_, _, _| {
                if let (true, Some(property)) = (armed.get(), handle.get()) {
                    common::set_visible(property, false);
                }
            });
        },
    );
    let mut enter = press(10.0, 10.0);
    if let HostEvent::Pointer { pointer, .. } = &mut enter {
        pointer.phase = PointerPhase::Enter;
    }
    fixture.runner.event(&mut fixture.cx, enter);
    hide.set(true);

    fixture.frame();

    assert_eq!(*exits.borrow(), Vec::<NodeId>::new());
    fixture.settle();
    fixture.frame();
    assert_eq!(*exits.borrow(), [fixture.top.id]);
}

/// A wheel turn of one line at the physical point `x`, `y` of the window.
fn wheel_at(x: f32, y: f32) -> HostEvent {
    HostEvent::PointerWheel {
        surface: FIRST,
        wheel: PointerWheel {
            delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
            position: PhysicalPoint { x, y },
            modifiers: Modifiers::default(),
        },
    }
}

// A wheel turn reaches the element under it, with its position in logical pixels: the physical
// point over the surface's scale.
#[test]
fn a_wheel_at_scale_two_reaches_the_element_under_it() {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        POINTER_WHEEL.subscribe(tree, nodes.content, move |cx, args| {
            store
                .borrow_mut()
                .push((cx.source(), args.location.position));
            Handled::No
        });
    });
    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(128, 128, 2.0));
    fixture.frame();

    fixture.runner.event(&mut fixture.cx, wheel_at(40.0, 20.0));

    assert_eq!(*seen.borrow(), [(fixture.top.id, Point::new(20.0, 10.0))]);
}

// Entered text reaches the surface root, as a key does.
#[test]
fn text_input_reaches_the_surface_root() {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(String::new()));
    let store = Rc::clone(&seen);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        TEXT_INPUT.subscribe(tree, nodes.surface, move |_, args| {
            store.borrow_mut().push_str(&args.input.text);
            Handled::No
        });
    });

    fixture.runner.event(
        &mut fixture.cx,
        HostEvent::TextInput {
            surface: FIRST,
            text: TextInput { text: "é".into() },
        },
    );

    assert_eq!(*seen.borrow(), "é");
}

// A still pointer is re-targeted at the surface's new scale when the next frame draws: its
// physical position reads as another logical one, over another leaf.
#[test]
fn a_scale_change_retargets_a_still_pointer_at_the_next_frame() {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (exits, enters) = (Rc::clone(&seen), Rc::clone(&seen));
    let mut fixture = Fixture::prepared(|tree, nodes| {
        POINTER_EXITED.subscribe(tree, nodes.bottom.id, move |cx, _| {
            exits.borrow_mut().push(("exited", cx.source()));
            Handled::No
        });
        POINTER_ENTERED.subscribe(tree, nodes.top.id, move |cx, _| {
            enters.borrow_mut().push(("entered", cx.source()));
            Handled::No
        });
    });
    let mut enter = press(10.0, 30.0);
    if let HostEvent::Pointer { pointer, .. } = &mut enter {
        pointer.phase = PointerPhase::Enter;
    }
    fixture.runner.event(&mut fixture.cx, enter);
    fixture.frame();
    assert_eq!(*seen.borrow(), []);

    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(128, 128, 2.0));
    fixture.frame();

    assert_eq!(
        *seen.borrow(),
        [("exited", fixture.bottom.id), ("entered", fixture.top.id)]
    );
}

// A pointer reported before the surface has its first size routes nothing: its scale is unknown.
#[test]
fn a_pointer_before_the_first_surface_size_raises_nothing() {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let (content, _) = column(&mut tree, &[]);
    let (application, surfaces) = application(&mut tree, &[("main", content)]);
    let presses = Rc::new(Cell::new(0));
    let counted = Rc::clone(&presses);
    POINTER_PRESSED.subscribe(&mut tree, surfaces[0], move |_, _| {
        counted.set(counted.get() + 1);
        Handled::No
    });
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));

    runner.event(&mut cx, press(1.0, 1.0));

    assert_eq!(presses.get(), 0);
}

/// A fixture whose top leaf counts the exits of a mouse over it, with the mouse entered over it.
fn hovering_the_top_leaf() -> (Fixture, Rc<Cell<usize>>) {
    let exits = Rc::new(Cell::new(0));
    let counted = Rc::clone(&exits);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        POINTER_EXITED.subscribe(tree, nodes.top.id, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    let mut enter = press(10.0, 10.0);
    if let HostEvent::Pointer { pointer, .. } = &mut enter {
        pointer.phase = PointerPhase::Enter;
    }
    fixture.runner.event(&mut fixture.cx, enter);
    (fixture, exits)
}

// A suspended surface ends the hover of every pointer: the host no longer says where they are, so
// the leaf is exited then, and after the resume a frame exits nothing again.
#[test]
fn a_suspended_surface_ends_its_hovers() {
    let _turn = wake_turn();
    let (mut fixture, exits) = hovering_the_top_leaf();

    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Suspended);
    assert_eq!(exits.get(), 1);
    fixture
        .runner
        .surface_changed(&mut fixture.cx, FIRST, info(64, 64, 1.0));
    fixture.frame();

    assert_eq!(exits.get(), 1);
}

// A surface that is gone ends the hover of every pointer before the runner forgets it.
#[test]
fn a_gone_surface_ends_its_hovers() {
    let _turn = wake_turn();
    let (mut fixture, exits) = hovering_the_top_leaf();

    fixture
        .runner
        .surface_lost(&mut fixture.cx, FIRST, SurfaceLoss::Gone);

    assert_eq!(exits.get(), 1);
}

/// `count` windows, the first `FIRST` and the second `SECOND`, each showing one leaf, started,
/// sized and drawn, after `prepare` changed the tree. `prepare` gets the surfaces and the leaves.
fn windows_started(
    count: usize,
    prepare: impl FnOnce(&mut UiTree, &[NodeId], &[LeafHandles]),
) -> (Runner<Counter>, Context) {
    let mut runner = windows_with(Counter::default(), count, prepare);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    let mut buffer = pixels();
    for number in 1..=count as u64 {
        let surface = SurfaceId::new(number);
        runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    }
    (runner, cx)
}

/// A pointer enters the leaf of window `number`, counted from 1: the mouse in the first window and
/// a touch contact in each other one.
fn hover_window(runner: &mut Runner<Counter>, cx: &mut Context, number: u64) {
    let mut enter = press(10.0, 10.0);
    if let HostEvent::Pointer {
        surface: to,
        pointer,
    } = &mut enter
    {
        *to = SurfaceId::new(number);
        pointer.phase = PointerPhase::Enter;
        if number > 1 {
            pointer.id = PointerId(number + 5);
            pointer.kind = PointerKind::Touch;
        }
    }
    runner.event(cx, enter);
}

/// `count` windows started, sized and drawn like `windows_started` has them, with a pointer over
/// each window's leaf, after `prepare` changed the tree. What the setup asked of the host is
/// forgotten.
fn windows_hovered(
    count: usize,
    prepare: impl FnOnce(&mut UiTree, &[NodeId], &[LeafHandles]),
) -> (Runner<Counter>, Context) {
    let (mut runner, mut cx) = windows_started(count, prepare);
    for number in 1..=count as u64 {
        hover_window(&mut runner, &mut cx, number);
    }
    cx.clear();
    (runner, cx)
}

// A window the runner stops showing ends its hovers first: the leaf a mouse is over is exited
// when the window closes, and the other window's leaf is not.
#[test]
fn closing_a_hovered_window_exits_its_hovered_elements() {
    let _turn = wake_turn();
    let exits = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (Rc::clone(&exits), Rc::clone(&exits));
    let (mut runner, mut cx) = windows_hovered(2, |tree, _, leaves| {
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |cx, _| {
            first.borrow_mut().push(cx.source());
            Handled::No
        });
        POINTER_EXITED.subscribe(tree, leaves[1].id, move |cx, _| {
            second.borrow_mut().push(cx.source());
            Handled::No
        });
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.closed, [FIRST]);
    assert_eq!(exits.borrow().len(), 1);
}

// A write an exit handler makes while its window closes reaches the window that stays open in the
// same call, though the closing runs after the settle has read the pending flag.
#[test]
fn an_exit_handler_write_during_a_close_asks_for_a_frame() {
    let _turn = wake_turn();
    let (mut runner, mut cx) = windows_hovered(2, |tree, _, leaves| {
        let color = leaves[1].color;
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |_, _| {
            common::set_color(color, 0x00ff00);
            Handled::No
        });
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.frames, [SECOND]);
}

// An exit handler that closes another window doesn't wait for a later call: the window goes in
// the same settle, on the loop's next pass.
#[test]
fn an_exit_handler_closing_another_window_removes_it_in_the_same_settle() {
    let _turn = wake_turn();
    let (mut runner, mut cx) = windows_hovered(2, |tree, surfaces, leaves| {
        let is_open = surface(tree, surfaces[1]).is_open;
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |_, _| {
            is_open.set(false);
            Handled::No
        });
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.closed, [FIRST, SECOND]);
}

// An exit handler that frees another window's Surface doesn't stop the runner: the next pass of
// the settle loop lists the surfaces again and takes that window down in the same call.
#[test]
fn an_exit_handler_freeing_another_window_does_not_stop_the_runner() {
    let _turn = wake_turn();
    let exits = Rc::new(Cell::new(0));
    let counted = Rc::clone(&exits);
    let (mut runner, mut cx) = windows_hovered(2, |tree, surfaces, leaves| {
        let second = surfaces[1];
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |route, _| {
            counted.set(counted.get() + 1);
            route.tree_mut().free(second);
            Handled::No
        });
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(exits.get(), 1);
    assert_eq!(cx.closed, [FIRST, SECOND]);
}

/// A `prepare` step for two windows: an exit handler on the first leaf sets `signal`, and an effect
/// that watches it repaints the second leaf.
fn exit_repaints_second_window(
    signal: Signal<u32>,
) -> impl FnOnce(&mut UiTree, &[NodeId], &[LeafHandles]) {
    move |tree, _, leaves| {
        let color = leaves[1].color;
        effect(move || {
            if signal.get() > 0 {
                common::set_color(color, 0x0000ff);
            }
        });
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |_, _| {
            signal.set(1);
            Handled::No
        });
    }
}

// A write an exit handler makes through an effect is drained before the window that stays open is
// marked, so that window gets its frame request in the same call.
#[test]
fn an_exit_handler_effect_write_asks_for_a_frame_in_the_same_call() {
    let _turn = wake_turn();
    let signal = Signal::new(0_u32);
    let (mut runner, mut cx) = windows_hovered(2, exit_repaints_second_window(signal));

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.frames, [SECOND]);
}

// A handler that frees the very leaf it is subscribed on is harmless: the close goes on.
#[test]
fn an_exit_handler_freeing_its_own_leaf_is_harmless() {
    let _turn = wake_turn();
    let exits = Rc::new(Cell::new(0));
    let counted = Rc::clone(&exits);
    let (mut runner, mut cx) = windows_hovered(2, |tree, _, leaves| {
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |route, _| {
            counted.set(counted.get() + 1);
            let own = route.source();
            route.tree_mut().free(own);
            Handled::No
        });
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(exits.get(), 1);
    assert_eq!(cx.closed, [FIRST]);
}

// Each of three windows has a hovering pointer, and each one's exit handler closes the next window:
// one close request takes all three down in the same call, in order. That takes the settle loop
// one pass for each hovering router and a last one that finds nothing, its bound.
#[test]
fn handlers_closing_every_next_window_end_the_settle_at_the_bound() {
    let _turn = wake_turn();
    let (mut runner, mut cx) = windows_hovered(3, |tree, surfaces, leaves| {
        for number in 0..2 {
            let is_open = surface(tree, surfaces[number + 1]).is_open;
            POINTER_EXITED.subscribe(tree, leaves[number].id, move |_, _| {
                is_open.set(false);
                Handled::No
            });
        }
    });

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.closed, [FIRST, SECOND, SurfaceId::new(3)]);
}

// The after-drain hooks run once for a call from the host, though closing a hovered window takes
// the settle two passes.
#[test]
fn after_drain_hooks_run_once_in_a_settle_with_a_removal() {
    let _turn = wake_turn();
    let (mut runner, mut cx) = windows_hovered(2, |_, _, _| {});
    let runs = count_after_drain(&mut runner);

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(runs.get(), 1);
}

// With a hover in the first window only, a write the exit handler makes through an effect still
// reaches the window that stays open in the same call: the settle goes a pass beyond the one that
// ends the hover, though no other router holds a hover.
#[test]
fn an_exit_handler_effect_write_with_one_hovering_window_asks_for_a_frame() {
    let _turn = wake_turn();
    let signal = Signal::new(0_u32);
    let (mut runner, mut cx) = windows_started(2, exit_repaints_second_window(signal));
    hover_window(&mut runner, &mut cx, 1);
    cx.clear();

    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });

    assert_eq!(cx.frames, [SECOND]);
}

// The same when the first window is lost instead: it is queued before the settle begins, so the
// settle counts it among the routers that hold a hover.
#[test]
fn an_exit_handler_effect_write_during_a_gone_loss_asks_for_a_frame() {
    let _turn = wake_turn();
    let signal = Signal::new(0_u32);
    let (mut runner, mut cx) = windows_started(2, exit_repaints_second_window(signal));
    hover_window(&mut runner, &mut cx, 1);
    cx.clear();

    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Gone);

    assert_eq!(cx.frames, [SECOND]);
}

// A suspended surface ends its hovers in the first pass of the settle, after the drain and the
// after-drain hooks, so what an exit handler writes marks the surfaces that stay in the same call.
#[test]
fn a_suspended_loss_ends_its_hovers_in_the_settle_pass() {
    let _turn = wake_turn();
    let order = Rc::new(RefCell::new(Vec::new()));
    let exits = Rc::clone(&order);
    let (mut runner, mut cx) = windows_started(2, |tree, _, leaves| {
        let color = leaves[1].color;
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |_, _| {
            exits.borrow_mut().push("exit");
            common::set_color(color, 0x00ff00);
            Handled::No
        });
    });
    hover_window(&mut runner, &mut cx, 1);
    cx.clear();
    let drained = Rc::clone(&order);
    runner
        .hooks()
        .after_drain(move |_| drained.borrow_mut().push("drain"));

    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Suspended);

    assert_eq!(*order.borrow(), ["drain", "exit"]);
    assert_eq!(cx.frames, [SECOND]);
}

/// Two windows started and drawn, with a flag that makes an after-drain hook take the second
/// window out of the application on the next settle, and a log of what its elements are told:
/// `Detached` for the window's surface and its leaf, and `Unloaded` for the surface.
struct Removable {
    runner: Runner<Counter>,
    cx: Context,
    remove: Rc<Cell<bool>>,
    log: Rc<RefCell<Vec<&'static str>>>,
}

fn removable_second_window() -> Removable {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (surface_log, leaf_log, unloaded_log) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
    let (mut runner, cx) = windows_started(2, |tree, surfaces, leaves| {
        DETACHED_FROM_VISUAL_TREE.subscribe(tree, surfaces[1], move |_, _| {
            surface_log.borrow_mut().push("surface");
            Handled::No
        });
        DETACHED_FROM_VISUAL_TREE.subscribe(tree, leaves[1].id, move |_, _| {
            leaf_log.borrow_mut().push("leaf");
            Handled::No
        });
        UNLOADED.subscribe(tree, surfaces[1], move |_, _| {
            unloaded_log.borrow_mut().push("unloaded");
            Handled::No
        });
    });
    let remove = Rc::new(Cell::new(false));
    let (application, flag) = (runner.application(), Rc::clone(&remove));
    runner.hooks().after_drain(move |tree| {
        if flag.replace(false) {
            let second = tree
                .children(TreeKind::Logical, application)
                .nth(1)
                .expect("the second window");
            tree.unlink_both(application, second)
                .expect("a window of the application");
        }
    });
    Removable {
        runner,
        cx,
        remove,
        log,
    }
}

// A window taken out of the application is detached, deepest first, and then unloaded, in the
// settle that closes its host window.
#[test]
fn a_window_removed_from_the_application_is_unloaded() {
    let _turn = wake_turn();
    let Removable {
        mut runner,
        mut cx,
        remove,
        log,
    } = removable_second_window();
    log.borrow_mut().clear();

    remove.set(true);
    runner.woken(&mut cx);

    assert_eq!(cx.closed, [SECOND]);
    assert_eq!(*log.borrow(), ["leaf", "surface", "unloaded"]);
}

// A window that is closed but still in the application stays attached and loaded.
#[test]
fn a_closed_window_stays_loaded() {
    let _turn = wake_turn();
    let Removable {
        mut runner,
        mut cx,
        log,
        ..
    } = removable_second_window();
    log.borrow_mut().clear();

    runner.event(&mut cx, HostEvent::CloseRequested { surface: SECOND });

    assert_eq!(cx.closed, [SECOND]);
    assert_eq!(*log.borrow(), Vec::<&str>::new());
}

// A node linked after the drain, once a posted task asked for it, is attached in that same
// settle.
#[test]
fn nodes_linked_by_a_task_are_attached_in_the_same_settle() {
    let _turn = wake_turn();
    let attached = Rc::new(Cell::new(0));
    let (mut runner, mut cx) = windows_started(1, |_, _, _| {});
    let asked = Rc::new(Cell::new(false));
    let (application, wanted, counted) = (
        runner.application(),
        Rc::clone(&asked),
        Rc::clone(&attached),
    );
    runner.hooks().after_drain(move |tree| {
        if wanted.replace(false) {
            let surface = tree
                .children(TreeKind::Visual, application)
                .next()
                .expect("the window");
            let content = tree
                .children(TreeKind::Visual, surface)
                .next()
                .expect("its content");
            let node = leaf(tree, 10.0).id;
            let counted = Rc::clone(&counted);
            ATTACHED_TO_VISUAL_TREE.subscribe(tree, node, move |_, _| {
                counted.set(counted.get() + 1);
                Handled::No
            });
            tree.add_child(TreeKind::Visual, content, node);
        }
    });

    Dispatcher::post_local(move || asked.set(true));
    runner.woken(&mut cx);

    assert_eq!(attached.get(), 1);
}

/// Makes `node` link a new leaf under itself for each time it is attached, and the new leaf do
/// the same, so each settle pass attaches one more node. `attached` counts the attaches.
fn grow(tree: &mut UiTree, node: NodeId, attached: &Rc<Cell<usize>>) {
    let attached = Rc::clone(attached);
    ATTACHED_TO_VISUAL_TREE.subscribe(tree, node, move |route, _| {
        attached.set(attached.get() + 1);
        let parent = route.node();
        let tree = route.tree_mut();
        let child = leaf(tree, 1.0).id;
        tree.add_child(TreeKind::Visual, parent, child);
        grow(tree, child, &attached);
        Handled::No
    });
}

// Handlers that link a node on every attach never settle: the loop stops at its cap and reports
// it once for the call, and the next call raises what is left, as far as its own cap.
#[test]
fn a_settle_that_reaches_the_cap_reports_unsettled() {
    let _turn = wake_turn();
    let attached = Rc::new(Cell::new(0));
    let mut runner = windows_with(Counter::default(), 1, |tree, _, leaves| {
        grow(tree, leaves[0].id, &attached);
    });
    let reports = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&reports);
    runner
        .hooks()
        .on_error(move |error| heard.borrow_mut().push(error.to_string()));
    let mut cx = Context::default();

    runner.started(&mut cx, Waker::new(|| {}));

    let message = "lifecycle events did not settle within 64 passes";
    assert_eq!(*reports.borrow(), [message]);
    assert_eq!(attached.get(), 64);

    runner.woken(&mut cx);

    assert_eq!(*reports.borrow(), [message, message]);
    assert_eq!(attached.get(), 128);
}

/// A started window whose content gains `late`, a leaf `subscribe` has set up, in the settle after
/// the returned flag is set.
fn late_leaf(subscribe: impl FnOnce(&mut UiTree, &Nodes, NodeId)) -> (Fixture, Rc<Cell<bool>>) {
    let link = Rc::new(Cell::new(false));
    let place = Rc::new(Cell::new(None));
    let slot = Rc::clone(&place);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        let late = leaf(tree, 10.0).id;
        subscribe(tree, nodes, late);
        slot.set(Some((nodes.content, late)));
    });
    let (content, late) = place.get().expect("the window was prepared");
    let wanted = Rc::clone(&link);
    fixture.runner.hooks().after_drain(move |tree| {
        if wanted.replace(false) {
            tree.add_child(TreeKind::Visual, content, late);
        }
    });
    (fixture, link)
}

/// What `node`'s leaf was last drawn at, read after each frame is presented.
fn seen_after_present(fixture: &mut Fixture, node: NodeId) -> Rc<Cell<Option<Size>>> {
    let seen = Rc::new(Cell::new(None));
    let read = Rc::clone(&seen);
    fixture.runner.hooks().after_present(move |tree, _, _| {
        read.set(tree.get_as::<Leaf>(node).expect("a leaf").seen.get());
    });
    seen
}

/// Forgets what `node`'s leaf was drawn at, so a later `seen` shows it was drawn again.
fn forget_drawn(tree: &UiTree, node: NodeId) {
    tree.get_as::<Leaf>(node).expect("a leaf").seen.set(None);
}

// What a `Loaded` handler writes is drawn in the frame that shows its element: the leaf it
// repaints is recorded again before the frame composes.
#[test]
fn loaded_runs_before_the_frame_composes() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let (top, color) = (nodes.top.id, nodes.top.color);
        LOADED.subscribe(tree, late, move |route, _| {
            forget_drawn(route.tree(), top);
            color.set(0xff0000);
            Handled::No
        });
    });
    let top = fixture.top.id;
    let seen = seen_after_present(&mut fixture, top);

    link.set(true);
    fixture.settle();
    fixture.frame();

    assert_eq!(seen.get(), Some(Size::new(64.0, 20.0)));
}

// A `Loaded` handler's layout write is laid out in the same frame, which draws the new size,
// asks for no second frame, and leaves the next frame a plain redraw.
#[test]
fn a_loaded_write_lays_out_again_in_the_same_frame() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let height = nodes.top.height;
        LOADED.subscribe(tree, late, move |_, _| {
            height.set(30.0);
            Handled::No
        });
    });
    let top = fixture.top.id;
    let seen = seen_after_present(&mut fixture, top);
    link.set(true);
    fixture.settle();
    fixture.cx.clear();

    fixture.frame();

    assert_eq!(seen.get(), Some(Size::new(64.0, 30.0)));
    assert_eq!(fixture.cx.frames, []);
    assert_eq!(
        fixture.frame(),
        FrameStats {
            rendered: true,
            ..FrameStats::default()
        }
    );
}

// A `SizeChanged` handler runs in the frame that resized its element, hears both sizes, and what
// it writes is drawn in that frame.
#[test]
fn size_changed_runs_in_the_frame_that_resized() {
    let _turn = wake_turn();
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&sizes);
    let mut fixture = Fixture::prepared(|tree, nodes| {
        let (bottom, color) = (nodes.bottom.id, nodes.bottom.color);
        SIZE_CHANGED.subscribe(tree, nodes.top.id, move |route, args| {
            heard.borrow_mut().push((args.previous, args.size));
            forget_drawn(route.tree(), bottom);
            color.set(0x0000ff);
            Handled::No
        });
    });
    let bottom = fixture.bottom.id;
    let seen = seen_after_present(&mut fixture, bottom);

    fixture.top.height.set(30.0);
    fixture.settle();
    fixture.frame();

    assert_eq!(
        *sizes.borrow(),
        [(Size::new(64.0, 20.0), Size::new(64.0, 30.0))]
    );
    assert_eq!(seen.get(), Some(Size::new(64.0, 20.0)));
}

// Handlers that resize their elements again on every layout stop at the frame's cap: the report
// comes once, every node the last layout resized hears its size change, and the next frame raises
// the rest.
#[test]
fn frame_rounds_stop_at_the_cap() {
    let _turn = wake_turn();
    let (tops, bottoms) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let reports = Rc::new(RefCell::new(Vec::new()));
    let (heard_top, heard_bottom, heard) =
        (Rc::clone(&tops), Rc::clone(&bottoms), Rc::clone(&reports));
    let mut fixture = Fixture::build(
        Context::default(),
        |tree, nodes| {
            let (top, bottom) = (nodes.top.height, nodes.bottom.height);
            SIZE_CHANGED.subscribe(tree, nodes.top.id, move |_, _| {
                heard_top.set(heard_top.get() + 1);
                top.set(top.get() + 1.0);
                bottom.set(bottom.get() + 1.0);
                Handled::No
            });
            SIZE_CHANGED.subscribe(tree, nodes.bottom.id, move |_, _| {
                heard_bottom.set(heard_bottom.get() + 1);
                Handled::No
            });
        },
        |runner| {
            runner
                .hooks()
                .on_error(move |error| heard.borrow_mut().push(error.to_string()));
        },
    );

    fixture.top.height.set(30.0);
    fixture.bottom.height.set(30.0);
    fixture.settle();
    fixture.frame();

    let message = "lifecycle events did not settle within 8 passes";
    assert_eq!((tops.get(), bottoms.get()), (8, 8));
    assert_eq!(*reports.borrow(), [message]);

    fixture.frame();

    assert_eq!((tops.get(), bottoms.get()), (16, 16));
    assert_eq!(*reports.borrow(), [message, message]);
}

// A chain of handlers that needs exactly the frame's cap of layouts, the last raising events that
// change nothing, is no feedback loop: nothing is reported, and the next frame is a plain redraw.
#[test]
fn a_quiet_last_round_is_not_reported() {
    let _turn = wake_turn();
    let calls = Rc::new(Cell::new(0));
    let reports = Rc::new(RefCell::new(Vec::new()));
    let (counted, heard) = (Rc::clone(&calls), Rc::clone(&reports));
    let mut fixture = Fixture::build(
        Context::default(),
        |tree, nodes| {
            let top = nodes.top.height;
            SIZE_CHANGED.subscribe(tree, nodes.top.id, move |_, _| {
                counted.set(counted.get() + 1);
                if counted.get() < 8 {
                    top.set(top.get() + 1.0);
                }
                Handled::No
            });
        },
        |runner| {
            runner
                .hooks()
                .on_error(move |error| heard.borrow_mut().push(error.to_string()));
        },
    );

    fixture.top.height.set(30.0);
    fixture.settle();
    fixture.cx.clear();
    fixture.frame();

    assert_eq!(calls.get(), 8);
    assert_eq!(*reports.borrow(), Vec::<String>::new());
    assert_eq!(fixture.cx.frames, []);
    assert_eq!(
        fixture.frame(),
        FrameStats {
            rendered: true,
            ..FrameStats::default()
        }
    );
}

thread_local! {
    /// The color a template's build writes through a task, when a test wants it to.
    static TEMPLATE_WRITES: Cell<Option<Property<u32>>> = const { Cell::new(None) };
}

/// A template whose build posts a task that repaints the leaf `TEMPLATE_WRITES` holds.
fn writing_template(tree: &mut UiTree) -> NodeId {
    if let Some(color) = TEMPLATE_WRITES.get() {
        Dispatcher::post_local(move || color.set(0x00ff00));
    }
    leaf(tree, 10.0).id
}

// A templated control a `Loaded` handler adds applies its template in the frame, and what the
// template's build queued is drawn in that frame, with no second frame asked for.
#[test]
fn a_template_applied_in_a_round_writes_in_the_same_frame() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let (top, color, content) = (nodes.top.id, nodes.top.color, nodes.content);
        TEMPLATE_WRITES.set(Some(color));
        LOADED.subscribe(tree, late, move |route, _| {
            forget_drawn(route.tree(), top);
            let tree = route.tree_mut();
            let host = tree.alloc_typed(TemplateHost::new(writing_template));
            tree.add_child(TreeKind::Visual, content, host.id());
            Handled::No
        });
    });
    let top = fixture.top.id;
    let seen = seen_after_present(&mut fixture, top);
    link.set(true);
    fixture.settle();
    fixture.cx.clear();

    fixture.frame();
    TEMPLATE_WRITES.set(None);

    assert_eq!(seen.get(), Some(Size::new(64.0, 20.0)));
    assert_eq!(fixture.cx.frames, []);
}

/// The stats of the frame that shows `late`, a leaf whose `Loaded` handler runs `on_loaded`.
fn late_leaf_frame(on_loaded: impl Fn(&Nodes) -> Box<dyn Fn()> + 'static) -> FrameStats {
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let handler = on_loaded(nodes);
        LOADED.subscribe(tree, late, move |_, _| {
            handler();
            Handled::No
        });
    });
    link.set(true);
    fixture.settle();
    fixture.frame()
}

// A frame of several layouts reports the sum of their measured and arranged nodes, and records
// each node once.
#[test]
fn a_frame_sums_its_rounds_stats() {
    let _turn = wake_turn();
    let alone = late_leaf_frame(|_| Box::new(|| {}));

    let resized = late_leaf_frame(|nodes| {
        let height = nodes.top.height;
        Box::new(move || height.set(30.0))
    });

    assert_eq!(resized.measured, alone.measured + 3);
    assert_eq!(resized.arranged, alone.arranged + 5);
    assert_eq!(resized.recorded, alone.recorded + 1);
}

// A `Loaded` handler that closes its own window: the frame composes and presents nothing, and the
// settle closes the host window.
#[test]
fn a_loaded_handler_that_closes_its_window_presents_nothing() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let is_open = surface(tree, nodes.surface).is_open;
        LOADED.subscribe(tree, late, move |_, _| {
            is_open.set(false);
            Handled::No
        });
    });
    link.set(true);
    fixture.settle();
    fixture.cx.clear();
    let before = fixture.renderer.rendered.get();

    fixture.frame_unchecked();

    assert_eq!(fixture.renderer.rendered.get(), before);
    assert_eq!(fixture.cx.closed, [FIRST]);
}

// A `Loaded` handler that frees its window's surface: nothing is composed, nothing panics, and the
// settle closes the host window.
#[test]
fn a_loaded_handler_that_frees_the_surface_root_presents_nothing() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let window = nodes.surface;
        LOADED.subscribe(tree, late, move |route, _| {
            route.tree_mut().free(window);
            Handled::No
        });
    });
    link.set(true);
    fixture.settle();
    fixture.cx.clear();
    let before = fixture.renderer.rendered.get();

    fixture.frame_unchecked();

    assert_eq!(fixture.renderer.rendered.get(), before);
    assert_eq!(fixture.cx.closed, [FIRST]);
}

// A `Loaded` handler that adds a node that is no surface to the application hits the shape check
// before anything renders, as a `before_layout` hook that does so would.
#[test]
#[should_panic(expected = "isn't a Surface")]
fn a_loaded_handler_that_breaks_the_application_shape_panics_before_rendering() {
    let _turn = wake_turn();
    let (mut fixture, link) = late_leaf(|tree, nodes, late| {
        let window = nodes.surface;
        LOADED.subscribe(tree, late, move |route, _| {
            let tree = route.tree_mut();
            let application = tree
                .parent(TreeKind::Visual, window)
                .expect("the window's application");
            let stray = leaf(tree, 1.0).id;
            Children::add(tree, application, stray);
            Handled::No
        });
    });
    link.set(true);
    fixture.settle();

    fixture.frame_unchecked();
}
