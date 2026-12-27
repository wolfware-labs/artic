// Draw a changing tree on the desktop, then let the app go idle. Run the release binary on
// Linux with the driver settings and display described in CONTRIBUTING.md.

mod budget;
mod figures;
mod proc;

use artic::Report;
use artic::controls::{Border, StackPanel, TextBlock};
use artic_core::error::Chain;
use artic_core::tree::{Handle, NodeId, UiTree};
use artic_element::{Application, Desktop, Surface};
use artic_platform::{FrameStats, Host as _, Runner, SurfaceInfo};
use artic_render::{
    Clock, Color, RenderError, Renderer, Scene, SurfaceId, SurfaceView, TargetKind,
};
use artic_vello::Settings;
use budget::{Budgets, Machine, VARIABLES};
use figures::{Figures, percentiles};
use std::cell::{Cell, RefCell};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const PRESENTED: &str = "stress: presented";
const MACHINE_LINE: &str = "stress: machine ";
const FIGURES_LINE: &str = "stress: figures ";

#[derive(Debug, PartialEq)]
enum Mode {
    Runs(usize),
    Child(u32),
}

/// Parses a measured run count or the private invocation for one window.
fn mode(args: &[impl AsRef<OsStr>]) -> io::Result<Mode> {
    let usage = || io::Error::other("usage: stress [--runs 3..50 | --child <pid>]");
    let (flag, value) = match args {
        [] => return Ok(Mode::Runs(5)),
        [flag, value] => (flag.as_ref(), value.as_ref()),
        _ => return Err(usage()),
    };
    let digits = value
        .to_str()
        .filter(|n| n.bytes().all(|b| b.is_ascii_digit()));
    match flag.to_str() {
        Some("--child") => digits
            .and_then(|n| n.parse().ok())
            .filter(|n| *n != 0)
            .map(Mode::Child),
        Some("--runs") => digits
            .and_then(|n| n.parse().ok())
            .filter(|n| (3..=50).contains(n))
            .map(Mode::Runs),
        _ => None,
    }
    .ok_or_else(usage)
}

/// Reads and validates the reference file before starting a window.
fn load_budgets() -> io::Result<Budgets> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/stress-budgets.json");
    fs::read_to_string(path)
        .and_then(|text| Budgets::parse(&text))
        .map_err(|e| io::Error::other(format!("{path}: {e}")))
}

/// Reads the driver selection without treating invalid text as a missing variable.
fn driver_env(
    read: impl Fn(&str) -> Result<String, env::VarError>,
) -> io::Result<[Option<String>; 4]> {
    let mut values = VARIABLES.map(|_| None);
    for (key, value) in VARIABLES.into_iter().zip(&mut values) {
        match read(key) {
            Ok(text) => *value = Some(text),
            Err(env::VarError::NotPresent) => {}
            Err(env::VarError::NotUnicode(_)) => {
                return Err(io::Error::other(format!("invalid text in {key}")));
            }
        }
    }
    Ok(values)
}

/// Gives every run the same driver selection. Only run one disables shader caches.
fn configure(command: &mut Command, env: &[Option<String>; 4], cold: bool) {
    for (key, value) in VARIABLES.into_iter().zip(env) {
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

/// Gives the child a minute beyond its scheduled phases to start and exit.
fn deadline(start: Instant, phases: [Duration; 3]) -> io::Result<Instant> {
    phases
        .into_iter()
        .chain([Duration::from_secs(60)])
        .try_fold(start, |at, span| at.checked_add(span))
        .ok_or_else(|| io::Error::other("seconds exceed the run deadline range"))
}

/// A completed child run with the startup interval measured by its parent.
#[derive(Debug)]
struct Measurement {
    startup: Duration,
    machine: Machine,
    figures: Figures,
}

/// Protocol messages received so far from one child.
#[derive(Default)]
struct Output {
    presented: Option<Duration>,
    machine: Option<Machine>,
    figures: Option<Figures>,
}

impl Output {
    /// Accepts the three protocol messages in order and forwards other output.
    fn push(&mut self, line: &str, start: Instant) -> io::Result<()> {
        if line == PRESENTED {
            if self.presented.is_some() {
                return Err(io::Error::other("duplicate presentation"));
            }
            self.presented = Some(start.elapsed());
        } else if let Some(json) = line.strip_prefix(MACHINE_LINE) {
            if self.presented.is_none() || self.machine.is_some() {
                return Err(io::Error::other("unexpected machine line"));
            }
            self.machine = Some(Machine::parse(json)?);
        } else if let Some(json) = line.strip_prefix(FIGURES_LINE) {
            if self.machine.is_none() || self.figures.is_some() {
                return Err(io::Error::other("unexpected figures line"));
            }
            self.figures = Some(Figures::parse(json)?);
        } else {
            eprintln!("{line}");
        }
        Ok(())
    }

    /// A successful child must report its first presentation, machine and figures.
    fn finish(self) -> io::Result<Measurement> {
        let (Some(startup), Some(machine), Some(figures)) =
            (self.presented, self.machine, self.figures)
        else {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "missing presentation, machine or figures",
            ));
        };
        Ok(Measurement {
            startup,
            machine,
            figures,
        })
    }
}

/// Forwards each line until the collector stops listening.
fn send_lines(
    lines: impl Iterator<Item = io::Result<String>>,
    tx: mpsc::Sender<io::Result<String>>,
) {
    for line in lines {
        if tx.send(line).is_err() {
            return;
        }
    }
}

/// A child in its own process group whose stdout lines arrive from a reader thread.
struct Running {
    child: process::Child,
    lines: mpsc::Receiver<io::Result<String>>,
    reader: thread::JoinHandle<()>,
}

/// Starts the child with piped stdout and a reader thread that forwards its lines.
fn spawn(mut command: Command) -> io::Result<Running> {
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let stdout = child.stdout.take().expect("piped child output");
    let (tx, lines) = mpsc::channel();
    let reader = thread::spawn(move || send_lines(BufReader::new(stdout).lines(), tx));
    Ok(Running {
        child,
        lines,
        reader,
    })
}

/// Kills the child's process group where there is one, then the child itself.
fn kill_group(child: &mut process::Child) {
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--"])
        .arg(format!("-{}", child.id()))
        .status();
    let _ = child.kill();
}

/// Bounds both output and exit by one deadline. On failure before reaping the child, stop
/// its process group and leave the reader detached in case another process holds stdout.
fn collect(running: Running, start: Instant, end: Instant) -> io::Result<Measurement> {
    let Running {
        mut child,
        lines,
        reader,
    } = running;
    let timeout = || io::Error::new(io::ErrorKind::TimedOut, "child exceeded its deadline");
    let result = (|| {
        let mut output = Output::default();
        loop {
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or_else(timeout)?;
            match lines.recv_timeout(left) {
                Ok(line) => output.push(&line?, start)?,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(timeout()),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok((output, status));
            }
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or_else(timeout)?;
            thread::sleep(left.min(Duration::from_millis(10)));
        }
    })();
    let (output, status) = match result {
        Ok(done) => done,
        Err(error) => {
            kill_group(&mut child);
            child.wait()?;
            return Err(error);
        }
    };
    if !status.success() {
        return Err(io::Error::other(format!("child exited with {status}")));
    }
    let report = output.finish()?;
    reader
        .join()
        .map_err(|_| io::Error::other("child output reader panicked"))?;
    Ok(report)
}

/// Builds a child command with the harness PID and this run's driver settings.
fn child_command(binary: &Path, env: &[Option<String>; 4], cold: bool) -> Command {
    let mut command = Command::new(binary);
    command.arg("--child").arg(process::id().to_string());
    configure(&mut command, env, cold);
    command
}

/// Starts the clock before launching the child and collects its report by the deadline.
fn launch(command: Command, phases: [Duration; 3]) -> io::Result<Measurement> {
    let start = Instant::now();
    let end = deadline(start, phases)?;
    collect(spawn(command)?, start, end)
}

/// Discards a priming run, then compares the cold run and the warm medians to their budgets.
fn measure(
    budgets: &Budgets,
    env: &[Option<String>; 4],
    count: usize,
    mut run: impl FnMut(bool) -> io::Result<Measurement>,
    out: &mut impl Write,
) -> io::Result<()> {
    for (key, value) in VARIABLES.into_iter().zip(env) {
        writeln!(out, "{key}={value:?}")?;
    }
    let mut runs = Vec::with_capacity(count);
    for index in 0..=count {
        let label = match index {
            0 => "prime",
            1 => "cold (shader caches disabled)",
            _ => "warm",
        };
        writeln!(out, "run {index} {label}")?;
        let Measurement {
            startup,
            machine,
            mut figures,
        } = run(index == 1).map_err(|e| io::Error::other(format!("run {index}: {e}")))?;
        let errors = budgets.mismatches(env, &machine, &figures);
        if !errors.is_empty() {
            return Err(io::Error::other(format!("run {index}: {errors}")));
        }
        if index != 0 {
            let key = if index == 1 {
                "startup_cold_ms"
            } else {
                "startup_warm_ms"
            };
            figures.set(key, Some(startup.as_secs_f64() * 1000.0));
            writeln!(out, "run {index} {}", figures.line())?;
            runs.push(figures);
        }
    }
    let (table, passed) = budgets.table(&runs[0], &runs[1..]);
    write!(out, "{table}")?;
    if passed {
        Ok(())
    } else {
        Err(io::Error::other("stress budgets failed"))
    }
}

/// Allows the harness to read process statistics on Linux.
#[cfg(target_os = "linux")]
fn require_linux() -> io::Result<()> {
    Ok(())
}

/// Rejects platforms without Linux procfs before loading budgets.
#[cfg(not(target_os = "linux"))]
fn require_linux() -> io::Result<()> {
    Err(io::Error::other("stress needs Linux procfs"))
}

fn main() -> Result<(), Report> {
    let mode = mode(&env::args_os().skip(1).collect::<Vec<_>>())?;
    require_linux()?;
    let budgets = load_budgets()?;
    match mode {
        Mode::Child(parent) => window(budgets.phases(), parent),
        Mode::Runs(count) => {
            let env = driver_env(|key| env::var(key))?;
            let binary = env::current_exe()?;
            measure(
                &budgets,
                &env,
                count,
                |cold| launch(child_command(&binary, &env, cold), budgets.phases()),
                &mut io::stdout(),
            )?;
            Ok(())
        }
    }
}

/// The controls that change from one busy frame to the next.
struct Changes {
    labels: Vec<Handle<TextBlock>>,
    border: Handle<Border>,
}

impl Changes {
    /// Changes layout on every tenth label and paint at the bottom of the deep branch.
    fn update(&self, tree: &UiTree, frame: u64) {
        for (index, label) in self.labels.iter().enumerate() {
            label.get(tree).text.set(format!("{index}  frame {frame}"));
        }
        let color = Color::rgb(frame as u8, 120, 220);
        self.border.get(tree).background.set(Some(color.into()));
    }
}

/// Builds forty groups of fifty labels and a final branch one hundred borders deep.
fn build(tree: &mut UiTree) -> (NodeId, Changes) {
    let mut groups = Vec::new();
    let mut labels = Vec::new();
    for group in 0..40 {
        let mut children = Vec::new();
        for index in 0..50 {
            let label = TextBlock::new()
                .text(format!("group {group}  row {index}"))
                .build(tree);
            if index % 10 == 0 {
                labels.push(label);
            }
            children.push(label);
        }
        let panel = StackPanel::new().children(children).build(tree);
        groups.push(Border::new().child(panel).build(tree));
    }
    let leaf = TextBlock::new().text("deep").build(tree);
    let border = Border::new().child(leaf).build(tree);
    let mut branch = border;
    for _ in 1..100 {
        branch = Border::new().child(branch).build(tree);
    }
    groups.push(branch);
    let root = StackPanel::new().children(groups).build(tree);
    let surface = Surface::new().title("artic stress").child(root).build(tree);
    Desktop::set_width(tree, surface.id(), Some(1280.0));
    Desktop::set_height(tree, surface.id(), Some(800.0));
    let app = Application::new().surfaces([surface]).build(tree);
    (app.id(), Changes { labels, border })
}

/// Shares the most recent render's new interval and the live allocator with the present hook.
#[derive(Clone)]
struct Gpu {
    renderer: Rc<RefCell<artic_vello::Renderer>>,
    interval: Rc<Cell<Option<Duration>>>,
}

/// The process, device and clock readings taken at presentation.
trait Probe {
    /// The current time on the run's monotonic clock.
    fn now(&self) -> Instant;
    /// Process and device memory at this point in the run.
    fn memory(&self) -> io::Result<Memory>;
    /// CPU ticks used by the process.
    fn ticks(&self) -> io::Result<u64>;
    /// The adapter name and driver description.
    fn adapter(&self) -> (String, String);
    /// Takes the latest unread GPU interval.
    fn interval(&self) -> Option<Duration>;
}

impl Probe for Gpu {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn memory(&self) -> io::Result<Memory> {
        Memory::read(|| self.renderer.borrow().gpu_memory())
    }

    fn ticks(&self) -> io::Result<u64> {
        process_ticks()
    }

    fn adapter(&self) -> (String, String) {
        let adapter = self.renderer.borrow().adapter_info();
        (adapter.name, adapter.driver_info)
    }

    fn interval(&self) -> Option<Duration> {
        self.interval.take()
    }
}

impl Renderer for Gpu {
    fn accepts(&self, kind: TargetKind) -> bool {
        self.renderer.borrow().accepts(kind)
    }

    fn render(&mut self, scene: &Scene, surface: SurfaceView<'_>) -> Result<(), RenderError> {
        let mut renderer = self.renderer.borrow_mut();
        renderer.render(scene, surface)?;
        self.interval.set(renderer.take_gpu_time());
        Ok(())
    }

    fn surface_lost(&mut self, id: SurfaceId) {
        self.renderer.borrow_mut().surface_lost(id);
    }

    fn set_clock(&mut self, clock: Clock) {
        self.renderer.borrow_mut().set_clock(clock);
    }

    fn waited(&self) -> Duration {
        self.renderer.borrow().waited()
    }
}

/// The intervals between presentations and the work of the corresponding frames.
#[derive(Default)]
struct Samples {
    previous: Option<Instant>,
    frame: Vec<f64>,
    layout: Vec<f64>,
    record: Vec<f64>,
    render: Vec<f64>,
    gpu: Vec<f64>,
}

impl Samples {
    /// Skips redraws and the first frame, which has no preceding interval.
    fn push(&mut self, now: Instant, stats: &FrameStats, gpu: Option<Duration>) {
        if !stats.rendered
            || *stats
                == (FrameStats {
                    rendered: true,
                    ..FrameStats::default()
                })
        {
            return;
        }
        let Some(last) = self.previous.replace(now) else {
            return;
        };
        let ms = |span: Duration| span.as_secs_f64() * 1000.0;
        self.frame.push(ms(now - last));
        self.layout.push(ms(stats.times.layout));
        self.record.push(ms(stats.times.record));
        self.render.push(ms(stats.times.render));
        if let Some(interval) = gpu {
            self.gpu.push(ms(interval));
        }
    }

    /// Records each distribution separately because the GPU may skip a draw.
    fn record(&mut self, out: &mut Figures) -> io::Result<()> {
        if self.frame.len() < 100 {
            return Err(io::Error::other("fewer than 100 busy frames"));
        }
        out.set("frames", Some(self.frame.len() as f64));
        out.set("gpu_samples", Some(self.gpu.len() as f64));
        for (name, values) in [
            ("frame", &mut self.frame),
            ("layout", &mut self.layout),
            ("record", &mut self.record),
            ("render", &mut self.render),
            ("gpu", &mut self.gpu),
        ] {
            if let Some(times) = percentiles(values) {
                for (p, value) in [50, 95, 99].into_iter().zip(times) {
                    out.set(&format!("{name}_p{p}_ms"), Some(value));
                }
            }
        }
        Ok(())
    }
}

/// Returns process utilization as a percentage of one logical CPU, at 100 Linux ticks per second.
fn cpu(start: u64, end: u64, span: Duration) -> io::Result<f64> {
    let used = end
        .checked_sub(start)
        .filter(|_| !span.is_zero())
        .ok_or_else(|| io::Error::other("invalid CPU measurement interval"))?;
    Ok(used as f64 / span.as_secs_f64())
}

/// Returns the percentage change in PSS since warm-up.
fn growth(warm: u64, end: u64) -> io::Result<f64> {
    if warm == 0 {
        return Err(io::Error::other("zero PSS after warm-up"));
    }
    Ok((end as f64 - warm as f64) * 100.0 / warm as f64)
}

/// Process and device memory in bytes at one point in a run.
struct Memory {
    rss: u64,
    anon: u64,
    file: u64,
    pss: u64,
    device: Option<u64>,
}

impl Memory {
    /// Reads resident and proportional memory before querying the device.
    fn read(device: impl FnOnce() -> Option<u64>) -> io::Result<Self> {
        let [rss, anon, file] = proc::resident(&fs::read_to_string("/proc/self/status")?)?;
        let pss = proc::proportional(&fs::read_to_string("/proc/self/smaps_rollup")?)?;
        Ok(Self {
            rss,
            anon,
            file,
            pss,
            device: device(),
        })
    }

    /// Records the readings for this phase and returns PSS for the growth check.
    fn record(&self, out: &mut Figures, at: &str) -> u64 {
        for (key, bytes) in [
            ("rss", Some(self.rss)),
            ("anon", Some(self.anon)),
            ("file", Some(self.file)),
            ("pss", Some(self.pss)),
            ("gpu", self.device),
        ] {
            out.set(&format!("{key}_{at}_bytes"), bytes.map(|n| n as f64));
        }
        self.pss
    }
}

/// Counts CPU ticks for all threads in this process.
fn process_ticks() -> io::Result<u64> {
    proc::ticks(&fs::read_to_string("/proc/self/stat")?)
}

/// Lets the event loop sleep while another thread measures its idle cost.
fn idle(mut out: Figures, duration: Duration, report: &mut impl Write) -> io::Result<()> {
    let ticks = process_ticks()?;
    let start = Instant::now();
    thread::sleep(duration);
    out.set(
        "cpu_idle_percent",
        Some(cpu(ticks, process_ticks()?, start.elapsed())?),
    );
    writeln!(report, "{FIGURES_LINE}{}", out.line())?;
    Ok(())
}

/// The state kept between presentations of the one surface.
#[derive(Default)]
struct Run {
    first: Option<Instant>,
    refresh_hz: Option<f64>,
    busy: Option<(Instant, u64, u64)>,
    samples: Samples,
    out: Figures,
}

impl Run {
    /// A window can present before its display is known. Keep the first rate during warm-up.
    fn observe_refresh(&mut self, rate: Option<f32>) {
        if self.busy.is_none() {
            self.refresh_hz = self.refresh_hz.or_else(|| rate.map(f64::from));
        }
    }

    /// Starts each phase on a presentation and hands the busy results to the idle sampler.
    fn presented(
        &mut self,
        probe: &impl Probe,
        stats: &FrameStats,
        info: SurfaceInfo,
        [warmup, busy]: [Duration; 2],
        report: &mut impl Write,
        hand_off: impl FnOnce(Figures),
    ) -> io::Result<bool> {
        let now = probe.now();
        self.observe_refresh(info.refresh_rate);
        let Some(first) = self.first else {
            writeln!(report, "{PRESENTED}")?;
            self.first = Some(now);
            self.out.set("width", Some(f64::from(info.size.width)));
            self.out.set("height", Some(f64::from(info.size.height)));
            self.out.set("scale", Some(f64::from(info.scale)));
            probe.memory()?.record(&mut self.out, "start");
            return Ok(true);
        };
        if self.out.get("width") != Some(f64::from(info.size.width))
            || self.out.get("height") != Some(f64::from(info.size.height))
            || self.out.get("scale") != Some(f64::from(info.scale))
        {
            return Err(io::Error::other(
                "display size or scale changed during a run",
            ));
        }
        if now - first < warmup {
            return Ok(true);
        }
        let Some((start, ticks, pss)) = self.busy else {
            let (gpu, driver) = probe.adapter();
            let machine = Machine {
                gpu,
                driver,
                refresh_hz: self.refresh_hz,
            };
            writeln!(report, "{MACHINE_LINE}{}", machine.line())?;
            let warm = probe.memory()?.record(&mut self.out, "warm");
            self.busy = Some((probe.now(), probe.ticks()?, warm));
            return Ok(true);
        };
        self.samples.push(now, stats, probe.interval());
        if now - start < busy {
            return Ok(true);
        }
        self.out.set(
            "cpu_busy_percent",
            Some(cpu(ticks, probe.ticks()?, now - start)?),
        );
        let end = probe.memory()?.record(&mut self.out, "end");
        self.out.set("pss_growth_percent", Some(growth(pss, end)?));
        self.samples.record(&mut self.out)?;
        hand_off(std::mem::take(&mut self.out));
        Ok(false)
    }
}

/// Returns the child's exit status after writing the idle report.
fn idle_status(out: Figures, duration: Duration, report: &mut impl Write) -> i32 {
    match idle(out, duration, report) {
        Ok(()) => 0,
        Err(error) => failure(error),
    }
}

/// Prints the measurement error and returns a failing exit status.
fn failure(error: impl std::fmt::Display) -> i32 {
    eprintln!("stress: {error}");
    1
}

/// Ends a child whose frame or process measurements failed.
fn fail(error: impl std::fmt::Display) -> ! {
    process::exit(failure(error))
}

/// Returns true if the harness that launched the window is gone.
#[cfg(unix)]
fn orphaned(parent: u32) -> bool {
    std::os::unix::process::parent_id() != parent
}

/// Draws the workload until the idle sampler prints the results and exits.
fn window(phases: [Duration; 3], _parent: u32) -> Result<(), Report> {
    let renderer = artic_vello::Renderer::with_settings(Settings::default().with_gpu_timing(true))?;
    eprintln!("{renderer:?}");
    let gpu = Gpu {
        renderer: Rc::new(RefCell::new(renderer)),
        interval: Rc::new(Cell::new(None)),
    };
    let mut tree = UiTree::new();
    let (app, changes) = build(&mut tree);
    let mut runner = Runner::new(
        tree,
        gpu.clone(),
        Box::new(artic_text::Engine::system()),
        app,
    );
    let active = Rc::new(Cell::new(true));
    let info = Rc::new(Cell::new(None));
    let screen = Rc::clone(&info);
    let updating = Rc::clone(&active);
    let mut frame = 0;
    runner.hooks().before_layout(move |tree, _, surface, _| {
        screen.set(Some(*surface));
        if updating.get() {
            frame += 1;
            changes.update(tree, frame);
        }
    });
    let drawing = Rc::clone(&active);
    runner.hooks().wants_frame(move || drawing.get());
    let mut run = Run::default();
    runner.hooks().after_present(move |_, _, stats| {
        if active.get() {
            #[cfg(unix)]
            if orphaned(_parent) {
                fail("the harness exited");
            }
            let surface = info.get().expect("layout precedes presentation");
            match run.presented(
                &gpu,
                stats,
                surface,
                [phases[0], phases[1]],
                &mut io::stdout(),
                |out| {
                    thread::spawn(move || {
                        process::exit(idle_status(out, phases[2], &mut io::stdout().lock()))
                    });
                },
            ) {
                Ok(keep_drawing) => active.set(keep_drawing),
                Err(error) => fail(error),
            }
        }
    });
    runner.hooks().on_error(|error| fail(Chain(error)));
    artic_winit::Host::new()?.run(runner)?;
    Err(io::Error::other("window closed before the measurement finished").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only a child invocation or a bounded count of measured runs is accepted.
    #[test]
    fn arguments() {
        assert_eq!(mode(&[] as &[&str]).unwrap(), Mode::Runs(5));
        assert_eq!(mode(&["--child", "42"]).unwrap(), Mode::Child(42));
        for count in [3, 50] {
            assert_eq!(
                mode(&["--runs", &count.to_string()]).unwrap(),
                Mode::Runs(count)
            );
        }
        for args in [
            &["--runs=5"][..],
            &["-r", "5"],
            &["--runs"],
            &["--runs", "2"],
            &["--runs", "51"],
            &["--runs", "+5"],
            &["--runs", "05x"],
            &["other"],
            &["--child"],
            &["--child", "0"],
            &["--child", "x"],
            &["--child", "-1"],
            &["--child", "+42"],
            &["--child", "4294967296"],
            &["--child", "--runs", "5"],
        ] {
            assert!(
                mode(args).unwrap_err().to_string().contains("usage"),
                "{args:?}"
            );
        }
    }

    // Only the process that launched the window can be its harness.
    #[cfg(unix)]
    #[test]
    fn a_new_parent_means_the_harness_exited() {
        assert!(!orphaned(std::os::unix::process::parent_id()));
        let mut child = Command::new("true").spawn().unwrap();
        assert!(child.wait().unwrap().success());
        assert!(orphaned(child.id()));
    }

    // Invalid text must fail in arguments and in driver settings.
    #[cfg(unix)]
    #[test]
    fn invalid_unicode() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let invalid = OsString::from_vec(vec![0xff]);
        assert!(mode(&[&invalid]).unwrap_err().to_string().contains("usage"));
        let error = driver_env(|key| match key {
            "WGPU_POWER_PREF" => Err(env::VarError::NotUnicode(invalid.clone())),
            _ => Err(env::VarError::NotPresent),
        })
        .unwrap_err();
        assert!(error.to_string().contains("WGPU_POWER_PREF"));
    }

    // Driver values keep their positions even when other variables are absent.
    #[test]
    fn selected_driver_variables() {
        let values = driver_env(|key| match key {
            "WGPU_BACKEND" => Ok("vulkan".into()),
            "WGPU_ADAPTER_NAME" => Ok("Intel".into()),
            _ => Err(env::VarError::NotPresent),
        })
        .unwrap();
        assert_eq!(
            values,
            [Some("vulkan".into()), None, Some("Intel".into()), None]
        );
    }

    /// The sample budget and its driver settings in child environment order.
    fn reference() -> (Budgets, [Option<String>; 4]) {
        let file = budget::sample();
        let env = VARIABLES.map(|key| file["machine"][key].as_str().map(str::to_owned));
        (Budgets::parse(&file.to_string()).unwrap(), env)
    }

    /// The device and refresh rate sent by the sample child.
    fn reference_machine() -> Machine {
        Machine::parse(DEVICE_LINE.strip_prefix(MACHINE_LINE).unwrap()).unwrap()
    }

    /// A report from the reference display, with startup still to be recorded by the parent.
    fn measurement(ms: u64) -> Measurement {
        let mut figures = Figures::default();
        for row in figures::FIGURES {
            if row.rule == figures::Rule::Warm && row.key != "startup_warm_ms" {
                figures.set(row.key, Some(1.0));
            }
        }
        figures.set("width", Some(1280.0));
        figures.set("height", Some(800.0));
        figures.set("scale", Some(1.0));
        Measurement {
            startup: Duration::from_millis(ms),
            machine: reference_machine(),
            figures,
        }
    }

    // The prime run has no figures line and only run one gets the cold startup reading.
    #[test]
    fn harness_reports_measured_runs() {
        let (budgets, env) = reference();
        let mut calls = Vec::new();
        let mut out = Vec::new();
        measure(
            &budgets,
            &env,
            3,
            |cold| {
                calls.push(cold);
                Ok(measurement(calls.len() as u64))
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(calls, [false, true, false, false]);

        let output = String::from_utf8(out).unwrap();
        let mut lines = output.lines();
        for (key, value) in VARIABLES.into_iter().zip(&env) {
            assert_eq!(lines.next().unwrap(), format!("{key}={value:?}"));
        }
        assert_eq!(lines.next(), Some("run 0 prime"));
        for (index, label) in [
            (1, "cold (shader caches disabled)"),
            (2, "warm"),
            (3, "warm"),
        ] {
            assert_eq!(lines.next().unwrap(), format!("run {index} {label}"));
            let line = lines
                .next()
                .unwrap()
                .strip_prefix(&format!("run {index} "))
                .unwrap();
            let run = Figures::parse(line).unwrap();
            assert_eq!(
                run.get("startup_cold_ms"),
                if index == 1 { Some(2.0) } else { None }
            );
            assert_eq!(
                run.get("startup_warm_ms"),
                if index > 1 {
                    Some(f64::from(index + 1))
                } else {
                    None
                }
            );
        }
        assert_eq!(
            lines.next(),
            Some("figure unit cold warm_median budget margin verdict")
        );
        for row in figures::FIGURES {
            let line = lines.next().unwrap();
            assert_eq!(line.split_whitespace().next(), Some(row.key));
            if row.rule != figures::Rule::Report {
                assert!(line.ends_with(" pass"), "{line}");
            }
        }
        assert_eq!(lines.next(), None);
    }

    // The first failed child stops the run sequence and the error names its index.
    #[test]
    fn harness_stops_on_child_error() {
        let (budgets, env) = reference();
        let mut calls = 0;
        let error = measure(
            &budgets,
            &env,
            3,
            |_| {
                calls += 1;
                if calls == 3 {
                    return Err(io::Error::other("child failed"));
                }
                Ok(measurement(1))
            },
            &mut Vec::new(),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "run 2: child failed");
        assert_eq!(calls, 3);
    }

    // A mismatch on the prime run fails before any measured run.
    #[test]
    fn harness_checks_prime_machine() {
        let (budgets, env) = reference();
        let error = measure(
            &budgets,
            &env,
            3,
            |_| {
                let mut report = measurement(1);
                report.machine.gpu = "other".into();
                Ok(report)
            },
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(
            error.to_string().starts_with("run 0: gpu expected"),
            "{error}"
        );
    }

    // The final table identifies the warm figure that exceeded its budget.
    #[test]
    fn harness_reports_failed_budget() {
        let (budgets, env) = reference();
        let mut out = Vec::new();
        let error = measure(
            &budgets,
            &env,
            3,
            |cold| {
                let mut report = measurement(1);
                if !cold {
                    report.figures.set("frame_p95_ms", Some(11.0));
                }
                Ok(report)
            },
            &mut out,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "stress budgets failed");
        let output = String::from_utf8(out).unwrap();
        assert!(
            output
                .lines()
                .any(|line| line.starts_with("frame_p95_ms ") && line.ends_with(" FAIL"))
        );
    }

    // Driver selection, including an absent variable, is identical on every run.
    #[test]
    fn child_environment() {
        let (_, env) = reference();
        let binary = Path::new("stress");
        for cold in [true, false] {
            let command = child_command(binary, &env, cold);
            assert_eq!(command.get_program(), binary);
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [
                    OsStr::new("--child"),
                    OsStr::new(&process::id().to_string())
                ]
            );
            let vars: std::collections::BTreeMap<_, _> = command.get_envs().collect();
            for (key, value) in VARIABLES.into_iter().zip(&env) {
                assert_eq!(vars[OsStr::new(key)], value.as_deref().map(OsStr::new));
            }
            for (key, disabled) in [
                ("MESA_SHADER_CACHE_DISABLE", "true"),
                ("__GL_SHADER_DISK_CACHE", "0"),
            ] {
                assert_eq!(
                    vars.get(OsStr::new(key)).copied().flatten(),
                    cold.then(|| OsStr::new(disabled))
                );
            }
        }
    }

    // A failed idle write reaches the thread that ends the child.
    #[cfg(target_os = "linux")]
    #[test]
    fn idle_reports_a_failed_write() {
        let mut full: &mut [u8] = &mut [];
        let error = idle(Figures::default(), Duration::ZERO, &mut full).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
    }

    // A failed write gives the idle thread a failing exit status.
    #[cfg(target_os = "linux")]
    #[test]
    fn idle_status_fails_on_a_failed_write() {
        let mut full: &mut [u8] = &mut [];
        assert_eq!(
            idle_status(Figures::default(), Duration::ZERO, &mut full),
            1
        );
        let mut report = Vec::new();
        assert_eq!(
            idle_status(Figures::default(), Duration::ZERO, &mut report),
            0
        );
        assert!(report.starts_with(FIGURES_LINE.as_bytes()));
    }

    // A run includes every phase and one minute for startup and shutdown.
    #[test]
    fn deadline_includes_all_phases() {
        let start = Instant::now();
        let phases = [5, 60, 5].map(Duration::from_secs);
        assert_eq!(
            deadline(start, phases).unwrap() - start,
            Duration::from_secs(130)
        );
        assert!(deadline(start, [Duration::MAX; 3]).is_err());
    }

    const DEVICE_LINE: &str = r#"stress: machine {"gpu":"GPU","driver":"driver","refresh_hz":60}"#;

    // A failed send leaves the next line unread.
    #[test]
    fn reader_stops_when_receiver_closes() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        let mut lines = ["first", "second"]
            .map(|line| Ok(line.to_owned()))
            .into_iter();
        send_lines(lines.by_ref(), tx);
        assert_eq!(lines.next().unwrap().unwrap(), "second");
    }

    // The machine line belongs exactly once between presentation and figures.
    #[test]
    fn protocol_order() {
        let line = format!("stress: figures {}", Figures::default().line());
        let start = Instant::now();
        let mut missing = Output::default();
        missing.push("stress: presented", start).unwrap();
        assert!(missing.push(&line, start).is_err());
        assert_eq!(
            missing.finish().unwrap_err().to_string(),
            "missing presentation, machine or figures"
        );

        let mut report = Output::default();
        report.push("starting the renderer", start).unwrap();
        assert!(report.presented.is_none());
        assert!(report.machine.is_none());
        assert!(report.figures.is_none());
        assert!(report.push(&line, start).is_err());
        assert_eq!(
            report.push(DEVICE_LINE, start).unwrap_err().to_string(),
            "unexpected machine line"
        );
        report.push("stress: presented", start).unwrap();
        assert!(report.push("stress: presented", start).is_err());
        assert!(report.push("stress: machine {}", start).is_err());
        report.push(DEVICE_LINE, start).unwrap();
        assert!(report.push(DEVICE_LINE, start).is_err());
        assert!(report.push("stress: figures {}", start).is_err());
        report.push(&line, start).unwrap();
        assert!(report.push(DEVICE_LINE, start).is_err());
        assert!(report.push(&line, start).is_err());
        check_report(report.finish().unwrap(), start);
    }

    /// The reader preserves the machine identity and the first presentation time.
    fn check_report(report: Measurement, start: Instant) {
        assert!(report.startup <= start.elapsed());
        assert_eq!(report.figures, Figures::default());
        assert_eq!(report.machine.gpu, "GPU");
        assert_eq!(report.machine.driver, "driver");
        assert_eq!(report.machine.refresh_hz, Some(60.0));
    }

    /// Presentation readings the test advances independently of the host.
    struct FakeProbe {
        now: Cell<Instant>,
        pss: Option<u64>,
        ticks: Option<u64>,
        interval: Cell<Option<Duration>>,
    }

    impl Probe for FakeProbe {
        fn now(&self) -> Instant {
            self.now.get()
        }

        fn memory(&self) -> io::Result<Memory> {
            let pss = self.pss.ok_or_else(|| io::Error::other("memory failed"))?;
            self.advance(Duration::from_millis(50));
            Ok(Memory {
                rss: 200,
                anon: 140,
                file: 60,
                pss,
                device: Some(40),
            })
        }

        fn ticks(&self) -> io::Result<u64> {
            self.ticks.ok_or_else(|| io::Error::other("ticks failed"))
        }

        fn adapter(&self) -> (String, String) {
            ("GPU".into(), "driver".into())
        }

        fn interval(&self) -> Option<Duration> {
            self.interval.take()
        }
    }

    impl FakeProbe {
        /// Starts the clock with a known process footprint and CPU usage.
        fn new() -> Self {
            Self {
                now: Cell::new(Instant::now()),
                pss: Some(80),
                ticks: Some(20),
                interval: Cell::new(None),
            }
        }

        /// Moves the next presentation or reading forward by this much.
        fn advance(&self, span: Duration) {
            self.now.set(self.now() + span);
        }
    }

    const PHASES: [Duration; 2] = [Duration::from_secs(1); 2];
    const SCREEN: SurfaceInfo = SurfaceInfo {
        size: artic_render::PhysicalSize::new(1280, 800),
        scale: 1.0,
        display: artic_platform::DisplayId::new(1),
        refresh_rate: Some(60.0),
    };

    /// A frame that recorded one item and counts toward the busy interval.
    fn busy_frame() -> FrameStats {
        FrameStats {
            rendered: true,
            recorded: 1,
            ..FrameStats::default()
        }
    }

    /// Presents a frame before the idle sampler can take over.
    fn present(
        run: &mut Run,
        probe: &FakeProbe,
        info: SurfaceInfo,
        report: &mut impl Write,
    ) -> io::Result<bool> {
        run.presented(probe, &busy_frame(), info, PHASES, report, |_| {
            panic!("unexpected handoff")
        })
    }

    /// Checks all five memory figures from the fake probe for one phase.
    fn check_memory(out: &Figures, at: &str, pss: f64) {
        for (key, expected) in [
            ("rss", 200.0),
            ("anon", 140.0),
            ("file", 60.0),
            ("pss", pss),
            ("gpu", 40.0),
        ] {
            let name = format!("{key}_{at}_bytes");
            assert_eq!(out.get(&name), Some(expected), "{name}");
        }
    }

    // The first frame reports its size and memory. Warm-up keeps the first refresh rate.
    #[test]
    fn presentation_warms_up() {
        let mut run = Run::default();
        let mut probe = FakeProbe::new();
        let mut out = Vec::new();
        assert!(present(&mut run, &probe, SCREEN, &mut out).unwrap());
        assert_eq!(out, b"stress: presented\n");
        assert_eq!(run.out.get("width"), Some(1280.0));
        assert_eq!(run.out.get("height"), Some(800.0));
        assert_eq!(run.out.get("scale"), Some(1.0));
        check_memory(&run.out, "start", 80.0);

        out.clear();
        let later = SurfaceInfo {
            refresh_rate: Some(75.0),
            ..SCREEN
        };
        probe.advance(Duration::from_millis(949));
        assert!(present(&mut run, &probe, later, &mut out).unwrap());
        assert!(out.is_empty());
        probe.advance(Duration::from_millis(1));
        probe.pss = Some(100);
        assert!(present(&mut run, &probe, later, &mut out).unwrap());
        let line = std::str::from_utf8(&out).unwrap();
        let json = line
            .strip_prefix(MACHINE_LINE)
            .unwrap()
            .strip_suffix('\n')
            .unwrap();
        assert_eq!(Machine::parse(json).unwrap(), reference_machine());
        check_memory(&run.out, "warm", 100.0);
        assert_eq!(run.busy, Some((probe.now(), 20, 100)));
    }

    // A change on either axis or to the scale invalidates the run.
    #[test]
    fn presentation_requires_the_same_display() {
        let mut run = Run::default();
        let probe = FakeProbe::new();
        let mut out = Vec::new();
        assert!(present(&mut run, &probe, SCREEN, &mut out).unwrap());
        let [mut wider, mut taller, mut scaled] = [SCREEN; 3];
        wider.size.width += 1;
        taller.size.height += 1;
        scaled.scale = 2.0;
        for info in [wider, taller, scaled] {
            let error = present(&mut run, &probe, info, &mut out).unwrap_err();
            assert_eq!(
                error.to_string(),
                "display size or scale changed during a run"
            );
        }
    }

    /// Presents the first frame and ends warm-up with a fresh busy interval.
    fn busy_run(probe: &FakeProbe) -> Run {
        let mut run = Run::default();
        let mut report = Vec::new();
        assert!(present(&mut run, probe, SCREEN, &mut report).unwrap());
        probe.advance(PHASES[0]);
        assert!(present(&mut run, probe, SCREEN, &mut report).unwrap());
        run
    }

    // The last busy frame transfers the complete figures once and stops drawing.
    #[test]
    fn presentation_hands_off_busy_figures() {
        let mut probe = FakeProbe::new();
        let mut run = busy_run(&probe);
        let mut out = Vec::new();
        for _ in 0..100 {
            probe.interval.set(Some(Duration::from_millis(3)));
            assert!(present(&mut run, &probe, SCREEN, &mut out).unwrap());
            probe.advance(Duration::from_millis(10));
        }
        probe.pss = Some(100);
        probe.ticks = Some(50);
        probe.interval.set(Some(Duration::from_millis(3)));
        let mut handed = None;
        let drawing = run
            .presented(&probe, &busy_frame(), SCREEN, PHASES, &mut out, |figures| {
                handed = Some(figures);
            })
            .unwrap();
        assert!(!drawing);
        assert!(out.is_empty());
        assert_eq!(run.out, Figures::default());
        let figures = handed.expect("idle figures");
        assert_eq!(figures.get("frames"), Some(100.0));
        assert_eq!(figures.get("cpu_busy_percent"), Some(30.0));
        assert_eq!(figures.get("pss_growth_percent"), Some(25.0));
        assert_eq!(figures.get("gpu_samples"), Some(100.0));
        assert_eq!(figures.get("gpu_p50_ms"), Some(3.0));
        check_memory(&figures, "end", 100.0);
    }

    // A run with too few frames never reaches the idle sampler.
    #[test]
    fn presentation_refuses_short_sample() {
        let probe = FakeProbe::new();
        let mut run = busy_run(&probe);
        probe.advance(PHASES[1]);
        let error = present(&mut run, &probe, SCREEN, &mut Vec::new()).unwrap_err();
        assert_eq!(error.to_string(), "fewer than 100 busy frames");
    }

    // Read failures reach the caller on the first frame and at the end of warm-up.
    #[test]
    fn presentation_propagates_probe_errors() {
        let mut probe = FakeProbe::new();
        let mut out = Vec::new();
        probe.pss = None;
        let error = present(&mut Run::default(), &probe, SCREEN, &mut out).unwrap_err();
        assert_eq!(error.to_string(), "memory failed");

        let mut run = Run::default();
        probe.pss = Some(80);
        assert!(present(&mut run, &probe, SCREEN, &mut out).unwrap());
        probe.advance(PHASES[0]);
        probe.ticks = None;
        let error = present(&mut run, &probe, SCREEN, &mut out).unwrap_err();
        assert_eq!(error.to_string(), "ticks failed");
    }

    // Both the presentation and machine lines report a failed write.
    #[test]
    fn presentation_reports_a_failed_write() {
        let mut run = Run::default();
        let probe = FakeProbe::new();
        let mut full: &mut [u8] = &mut [];
        let error = present(&mut run, &probe, SCREEN, &mut full).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert!(present(&mut run, &probe, SCREEN, &mut Vec::new()).unwrap());
        probe.advance(PHASES[0]);
        let error = present(&mut run, &probe, SCREEN, &mut full).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
    }

    // The live probe reads this renderer and consumes each GPU interval exactly once.
    #[cfg(target_os = "linux")]
    #[test]
    fn gpu_probe() {
        let renderer = match artic_vello::Renderer::new() {
            Err(
                error
                @ (artic_vello::Error::Adapter(_) | artic_vello::Error::UnsupportedAdapter(_)),
            ) => {
                return artic_test::require::no_gpu(Chain(&error));
            }
            result => result.unwrap(),
        };
        let adapter = renderer.adapter_info();
        let device = renderer.gpu_memory();
        let mut gpu = Gpu {
            renderer: Rc::new(RefCell::new(renderer)),
            interval: Rc::new(Cell::new(Some(Duration::from_millis(4)))),
        };
        let check = |gpu: &Gpu| {
            assert!(gpu.accepts(TargetKind::Pixels));
            assert!(gpu.accepts(TargetKind::Handles));
            assert!(!gpu.accepts(TargetKind::Custom));
        };
        check(&gpu);
        gpu.surface_lost(SurfaceId::new(1));
        check(&gpu);
        assert_eq!(gpu.interval(), Some(Duration::from_millis(4)));
        assert_eq!(gpu.interval(), None);
        assert_eq!(gpu.adapter(), (adapter.name, adapter.driver_info));
        let memory = gpu.memory().unwrap();
        assert!(memory.rss > 0);
        assert_eq!(memory.device, device);
        assert!(gpu.ticks().is_ok());
        let before = Instant::now();
        let now = gpu.now();
        assert!((before..=Instant::now()).contains(&now));
    }

    // Wayland may attach a display only after the first presentation.
    #[test]
    fn warmup_keeps_the_first_reported_refresh_rate() {
        let mut run = Run::default();
        for rate in [None, None, Some(60.002), Some(75.0), None] {
            run.observe_refresh(rate);
        }
        assert_eq!(run.refresh_hz, Some(f64::from(60.002_f32)));
    }

    // A display that never reports its refresh rate has no substitute.
    #[test]
    fn warmup_leaves_an_unknown_rate_missing() {
        let mut run = Run::default();
        for _ in 0..3 {
            run.observe_refresh(None);
        }
        assert_eq!(run.refresh_hz, None);
        run.busy = Some((Instant::now(), 0, 0));
        run.observe_refresh(Some(60.0));
        assert_eq!(run.refresh_hz, None);
    }

    // A missing refresh rate survives the child protocol and malformed fields fail.
    #[test]
    fn machine_line() {
        for rate in [None, Some(60.002)] {
            let machine = Machine {
                gpu: "GPU".into(),
                driver: "driver".into(),
                refresh_hz: rate,
            };
            assert_eq!(Machine::parse(&machine.line()).unwrap(), machine);
        }
        for invalid in [
            r#"{"gpu":"GPU","driver":"driver"}"#,
            r#"{"gpu":false,"driver":"driver","refresh_hz":60}"#,
            r#"{"gpu":"GPU","driver":null,"refresh_hz":60}"#,
            r#"{"gpu":"GPU","driver":"driver","refresh_hz":"60"}"#,
            r#"{"gpu":"GPU","driver":"driver","refresh_hz":60,"extra":1}"#,
        ] {
            assert!(Machine::parse(invalid).is_err(), "{invalid}");
        }
    }

    // A complete report is returned after the child exits and the reader finishes.
    #[cfg(unix)]
    #[test]
    fn child_report() {
        let mut command = Command::new("printf");
        command
            .args(["%s\\n", PRESENTED, DEVICE_LINE])
            .arg(format!("{FIGURES_LINE}{}", Figures::default().line()));
        let start = Instant::now();
        let report = launch(command, [Duration::ZERO; 3]).unwrap();
        let error = launch(
            Command::new("/nonexistent/stress-child"),
            [Duration::MAX; 3],
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "seconds exceed the run deadline range");
        check_report(report, start);
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "late return for a complete report"
        );
    }

    // Even with no output from the child, the parent returns by its deadline.
    #[cfg(unix)]
    #[test]
    fn silent_child_times_out() {
        let mut child = Command::new("sleep");
        child.arg("60");
        let start = Instant::now();
        let error =
            collect(spawn(child).unwrap(), start, start + Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// Polls `done` every 10 ms until it holds or `limit` passes, and returns whether it held.
    #[cfg(unix)]
    fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + limit;
        while !done() {
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Waits up to 30 s for every process of the group to be gone, and returns whether they are.
    #[cfg(unix)]
    fn group_ends(group: &str) -> bool {
        wait_until(Duration::from_secs(30), || {
            !Command::new("kill")
                .args(["-0", "--", group])
                .status()
                .unwrap()
                .success()
        })
    }

    /// Reads the child's first line, or stops its group and fails when none comes within `wait`
    /// or the read itself fails.
    #[cfg(unix)]
    fn first_child_line(running: &mut Running, wait: Duration) -> io::Result<String> {
        let none = |kind| io::Error::new(kind, "no first line from the child");
        let error = match running.lines.recv_timeout(wait) {
            Ok(Ok(line)) => return Ok(line),
            Ok(Err(error)) => error,
            Err(mpsc::RecvTimeoutError::Timeout) => none(io::ErrorKind::TimedOut),
            Err(mpsc::RecvTimeoutError::Disconnected) => none(io::ErrorKind::UnexpectedEof),
        };
        kill_group(&mut running.child);
        let _ = running.child.wait();
        Err(error)
    }

    // The deadline ends the whole child group, including the sleep that holds stdout open.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_timeout_ends_the_child_group() {
        let mut child = Command::new("sh");
        child.args(["-c", "sleep 300 & echo $!; wait"]);
        let mut running = spawn(child).unwrap();
        let pid: u32 = first_child_line(&mut running, Duration::from_secs(30))
            .expect("the child printed its pid within the hang guard")
            .trim()
            .parse()
            .unwrap();
        let start = Instant::now();
        let error = collect(running, start, start + Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);

        let process = std::path::PathBuf::from(format!("/proc/{pid}"));
        let gone = wait_until(Duration::from_secs(30), || !process.exists());
        assert!(gone, "grandchild {pid} survived the deadline");
    }

    // A condition that never holds makes wait_until return false once its limit has passed.
    #[cfg(unix)]
    #[test]
    fn wait_until_gives_up_at_its_limit() {
        let limit = Duration::from_millis(50);
        let start = Instant::now();
        assert!(!wait_until(limit, || false));
        assert!(start.elapsed() >= limit, "returned before the limit");
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "late return from wait_until"
        );
    }

    // A child that exits without printing ends the first-line read as an early EOF.
    #[cfg(unix)]
    #[test]
    fn a_child_that_exits_silently_ends_the_first_line_read() {
        let mut command = Command::new("sh");
        command.args(["-c", "exit 0"]);
        let mut running = spawn(command).unwrap();
        let error = first_child_line(&mut running, Duration::from_secs(30)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    // A child that prints no first line within the wait is killed with every process in its group.
    #[cfg(unix)]
    #[test]
    fn no_first_line_kills_the_whole_child_group() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 300 & wait"]);
        let mut running = spawn(command).unwrap();
        let group = format!("-{}", running.child.id());
        let start = Instant::now();
        let error = first_child_line(&mut running, Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "late return for a silent child"
        );
        assert!(
            group_ends(&group),
            "process group {group} survived the kill"
        );
    }

    // A first line the reader cannot decode still stops the child and its group.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_first_line_kills_the_whole_child_group() {
        let mut command = Command::new("sh");
        command.args(["-c", r"printf '\377\n'; sleep 300 & wait"]);
        let mut running = spawn(command).unwrap();
        let group = format!("-{}", running.child.id());
        let error = first_child_line(&mut running, Duration::from_secs(30)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            group_ends(&group),
            "process group {group} survived the kill"
        );
    }

    // A child that ends on its own is judged by how it ended, even when it starts late.
    #[cfg(unix)]
    #[test]
    fn child_status() {
        for (script, kind) in [
            ("exit 3", io::ErrorKind::Other),
            ("exit 0", io::ErrorKind::UnexpectedEof),
        ] {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let start = Instant::now()
                .checked_sub(Duration::from_secs(2))
                .expect("a clock older than the late start");
            let end = deadline(start, [Duration::ZERO; 3]).unwrap();
            let error = collect(spawn(command).unwrap(), start, end).unwrap_err();
            assert_eq!(error.kind(), kind, "{script}: {error}");
        }
    }

    // A child that closes stdout before it exits is judged by its exit status.
    #[cfg(unix)]
    #[test]
    fn a_child_alive_at_eof_is_judged_by_its_exit() {
        let mut command = Command::new("sh");
        command.args(["-c", "exec 1>&-; sleep 0.2; exit 3"]);
        let start = Instant::now();
        let end = deadline(start, [Duration::ZERO; 3]).unwrap();
        let error = collect(spawn(command).unwrap(), start, end).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(error.to_string(), "child exited with exit status: 3");
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "late return for a child alive at EOF"
        );
    }

    // The deadline covers an early EOF and a grandchild that keeps stdout open.
    #[cfg(unix)]
    #[test]
    fn unfinished_child_times_out() {
        for script in ["exec 1>&-; exec sleep 60", "sleep 20 & exit 0"] {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let start = Instant::now();
            let running = spawn(command).unwrap();
            let error = collect(running, start, start + Duration::from_secs(1)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{script}: {error}");
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "late return for {script}"
            );
        }
    }

    // The wide panels and the deep chain belong to one surface and change on every busy frame.
    #[test]
    fn stress_tree() {
        let mut tree = UiTree::new();
        let (app, changes) = build(&mut tree);
        assert_eq!(tree.subtree(app).len(), 2184);
        assert_eq!(changes.labels.len(), 200);
        let first = changes.labels[0].get(&tree);
        let border = changes.border.get(&tree);
        changes.update(&tree, 1);
        let text = first.text.get();
        let brush = border.background.get();
        changes.update(&tree, 2);
        assert_ne!(first.text.get(), text);
        assert_ne!(border.background.get(), brush);
    }

    // A redraw contributes no stages and skipped GPU intervals do not repeat older samples.
    #[test]
    fn busy_samples() {
        let mut samples = Samples::default();
        let mut stats = FrameStats {
            rendered: true,
            ..FrameStats::default()
        };
        let start = Instant::now();
        let ms = Duration::from_millis;
        samples.push(start, &stats, Some(ms(50)));
        stats.recorded = 1;
        stats.times.layout = ms(1);
        stats.times.record = ms(2);
        stats.times.render = ms(3);
        for i in 1..=100 {
            samples.push(start + ms(i * 10), &stats, (i % 2 == 0).then(|| ms(4)));
        }
        let mut figures = Figures::default();
        assert!(samples.record(&mut figures).is_err());
        samples.push(start + ms(1010), &stats, None);
        samples.record(&mut figures).unwrap();
        for (key, expected) in [
            ("frames", 100.0),
            ("frame_p99_ms", 10.0),
            ("layout_p95_ms", 1.0),
            ("record_p50_ms", 2.0),
            ("render_p99_ms", 3.0),
            ("gpu_samples", 50.0),
            ("gpu_p50_ms", 4.0),
        ] {
            assert_eq!(figures.get(key), Some(expected), "{key}");
        }
    }

    // A run without GPU intervals still records every CPU percentile.
    #[test]
    fn samples_without_gpu() {
        let mut samples = Samples {
            frame: vec![10.0; 100],
            layout: vec![1.0; 100],
            record: vec![2.0; 100],
            render: vec![3.0; 100],
            ..Samples::default()
        };
        let mut figures = Figures::default();
        samples.record(&mut figures).unwrap();
        assert_eq!(figures.get("frames"), Some(100.0));
        assert_eq!(figures.get("gpu_samples"), Some(0.0));
        for p in [50, 95, 99] {
            for (stage, expected) in [
                ("frame", 10.0),
                ("layout", 1.0),
                ("record", 2.0),
                ("render", 3.0),
            ] {
                let key = format!("{stage}_p{p}_ms");
                assert_eq!(figures.get(&key), Some(expected), "{key}");
            }
            assert_eq!(figures.get(&format!("gpu_p{p}_ms")), None);
        }
    }

    // A live snapshot includes this process's resident and proportional memory.
    #[cfg(target_os = "linux")]
    #[test]
    fn memory_reads_process_and_device() {
        let memory = Memory::read(|| Some(42)).unwrap();
        assert!(memory.rss > 0);
        assert!(memory.pss > 0);
        assert_eq!(memory.device, Some(42));
    }

    // The recorder returns PSS and clears a prior device reading if it is unavailable.
    #[test]
    fn memory_records_each_reading() {
        let mut out = Figures::default();
        for device in [Some(40), None] {
            let memory = Memory {
                rss: 100,
                anon: 60,
                file: 30,
                pss: 80,
                device,
            };
            assert_eq!(memory.record(&mut out, "warm"), 80);
            assert_eq!(out.get("rss_warm_bytes"), Some(100.0));
            assert_eq!(out.get("anon_warm_bytes"), Some(60.0));
            assert_eq!(out.get("file_warm_bytes"), Some(30.0));
            assert_eq!(out.get("pss_warm_bytes"), Some(80.0));
            assert_eq!(out.get("gpu_warm_bytes"), device.map(|value| value as f64));
        }
    }

    // Process CPU is measured per logical core. Memory growth starts after the warm-up.
    #[test]
    fn resource_rates() {
        assert_eq!(cpu(10, 310, Duration::from_secs(2)).unwrap(), 150.0);
        assert!(cpu(9, 8, Duration::from_secs(1)).is_err());
        assert!(cpu(0, 0, Duration::ZERO).is_err());
        assert_eq!(growth(200, 210).unwrap(), 5.0);
        assert_eq!(growth(200, 180).unwrap(), -10.0);
        assert!(growth(0, 1).is_err());
    }

    // The checked-in file has one budget per required measure and a reproducible schedule.
    #[test]
    fn checked_in_budgets() {
        let budgets = load_budgets().unwrap();
        assert_eq!(budgets.phases().map(|span| span.as_secs()), [5, 60, 5]);
        assert_eq!(budgets.limit("cpu_idle_percent"), Some((1.0, 1.0)));
        assert_eq!(budgets.limit("pss_growth_percent"), Some((5.0, 5.0)));
    }
}
