// The reactive runtime's hot paths, through the public API: reads and writes, a write that reaches
// many effects directly or through a memo, memo chains read after a change and without one, a memo
// whose value doesn't change, a diamond, a memo with many sources, a batch, a scope's whole
// life with dispose or dispose_if_reachable, and reading many properties once each, beside the
// same number of plain cells. The scaling groups, `fan_out_dispose`, `clear_wide_readers`,
// `clear_narrow_beside_wide`, `dispose_sibling_scopes` and `free_sources_front_first`, run 1,024,
// 4,096 and 16,384 and show whether a cost grows with the count it is paid on: work linear in the
// count takes about four times the instructions at each step.
//
// To compare a change, save a baseline on main and compare the branch against it on the same
// machine:
//
//   cargo bench -p artic-core --bench reactive -- --save-baseline main
//   cargo bench -p artic-core --bench reactive -- --baseline main
//
// Every write is followed by a flush, as the dispatcher does after each event, so a bench measures
// the whole cost of a change. Each bench checks that the measured work ran and that no node leaked.

#[path = "common/mod.rs"]
mod common;

use artic_core::property::{Affects, Inheritance, Property, PropertyKey};
use artic_core::reactive::{
    LiveCounts, Memo, Scope, Signal, batch, effect, flush_effects, live_counts,
};
use common::SCALES;
use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;

/// Checks that every reactive node made since `before` is gone.
fn assert_no_leak(before: LiveCounts) {
    assert_eq!(live_counts(), before, "the bench leaked reactive nodes");
}

/// Builds a graph with `build` in a root scope, measures it with `measure`, then disposes the
/// scope and checks that every node it made is gone.
fn in_scope<TGraph>(build: impl FnOnce() -> TGraph, measure: impl FnOnce(&TGraph)) {
    let before = live_counts();
    let scope = Scope::new_root();
    let graph = scope.run(build);
    measure(&graph);
    scope.dispose();
    assert_no_leak(before);
}

/// A counter that effects and memos bump each time they run.
fn counter() -> Rc<Cell<u64>> {
    Rc::new(Cell::new(0))
}

/// Adds one to `counter`.
fn bump(counter: &Cell<u64>) {
    counter.set(counter.get() + 1);
}

/// Writes `value` to `signal` and flushes, as the dispatcher does after an event.
fn write(signal: &Signal<u64>, value: u64) {
    signal.set(value);
    flush_effects();
}

// Reading a signal no one reads, and writing it: the cost every other bench builds on.
fn signal(c: &mut Criterion) {
    let mut group = c.benchmark_group("signal");
    in_scope(
        || Signal::new(0_u64),
        |signal| {
            group.bench_function("get", |b| b.iter(|| signal.get()));
            let mut value = 0;
            group.bench_function("set", |b| {
                b.iter(|| {
                    value += 1;
                    write(signal, value);
                });
            });
            assert_eq!(signal.get(), value);
        },
    );
    group.finish();
}

// A write to a signal that `count` effects read: the flush runs every effect, which reads the
// signal again and so tracks it again.
fn fan_out(c: &mut Criterion) {
    let mut group = c.benchmark_group("fan_out");
    for count in [1_u64, 10, 100] {
        let runs = counter();
        in_scope(
            || {
                let signal = Signal::new(0_u64);
                for _ in 0..count {
                    let runs = Rc::clone(&runs);
                    effect(move || {
                        black_box(signal.get());
                        bump(&runs);
                    });
                }
                signal
            },
            |signal| {
                let mut writes = 0;
                group.bench_function(BenchmarkId::from_parameter(count), |b| {
                    b.iter(|| {
                        writes += 1;
                        write(signal, writes);
                    });
                });
                assert_eq!(runs.get(), count * (1 + writes), "an effect missed a write");
            },
        );
    }
    group.finish();
}

// A write to a signal a memo reads, which `count` effects read: the flush reaches the effects
// through the memo, which computes once for all of them.
fn memo_fan_out(c: &mut Criterion) {
    let mut group = c.benchmark_group("memo_fan_out");
    for count in [1_u64, 10, 100] {
        let (computes, runs) = (counter(), counter());
        in_scope(
            || {
                let signal = Signal::new(0_u64);
                let memo_computes = Rc::clone(&computes);
                let memo = Memo::new(move || {
                    bump(&memo_computes);
                    signal.get() + 1
                });
                for _ in 0..count {
                    let runs = Rc::clone(&runs);
                    effect(move || {
                        black_box(memo.get());
                        bump(&runs);
                    });
                }
                signal
            },
            |signal| {
                let mut writes = 0;
                group.bench_function(BenchmarkId::from_parameter(count), |b| {
                    b.iter(|| {
                        writes += 1;
                        write(signal, writes);
                    });
                });
                assert_eq!(
                    (computes.get(), runs.get()),
                    (1 + writes, count * (1 + writes))
                );
            },
        );
    }
    group.finish();
}

/// A chain of `length` memos, each one more than the one before, the first one more than
/// `source`. `computes` counts the first memo's computations.
fn chain(source: Memo<u64>, length: u64, computes: &Rc<Cell<u64>>) -> Memo<u64> {
    let first_computes = Rc::clone(computes);
    let first = Memo::new(move || {
        bump(&first_computes);
        source.get() + 1
    });
    (1..length).fold(first, |previous, _| Memo::new(move || previous.get() + 1))
}

// A write at the start of a chain of `length` memos, then a read at its end, which recomputes the
// whole chain; and a read of the chain when nothing changed, which only checks it.
fn memo_chain(c: &mut Criterion) {
    let mut group = c.benchmark_group("memo_chain");
    for length in [10_u64, 100] {
        let computes = counter();
        in_scope(
            || {
                let source = Signal::new(0_u64);
                (
                    source,
                    chain(Memo::new(move || source.get()), length, &computes),
                )
            },
            |(source, last)| {
                let mut value = 0;
                group.bench_function(BenchmarkId::new("changed", length), |b| {
                    b.iter(|| {
                        value += 1;
                        write(source, value);
                        last.get()
                    });
                });
                assert_eq!(last.get(), value + length);
                let computed = computes.get();
                group.bench_function(BenchmarkId::new("unchanged", length), |b| {
                    b.iter(|| last.get())
                });
                assert_eq!(computes.get(), computed, "an unchanged chain recomputed");
            },
        );
    }
    group.finish();
}

// A write that a memo absorbs: its value stays the same, so the chain of `length` memos after it
// is checked but never recomputed.
fn cut_off(c: &mut Criterion) {
    let mut group = c.benchmark_group("cut_off");
    for length in [10_u64, 100] {
        let computes = counter();
        in_scope(
            || {
                let source = Signal::new(0_u64);
                let parity = Memo::new(move || source.get() % 2);
                (source, chain(parity, length, &computes))
            },
            |(source, last)| {
                let mut value = 0;
                group.bench_function(BenchmarkId::from_parameter(length), |b| {
                    b.iter(|| {
                        value += 2;
                        write(source, value);
                        last.get()
                    });
                });
                assert_eq!(
                    (last.get(), computes.get()),
                    (length, 1),
                    "the chain recomputed"
                );
            },
        );
    }
    group.finish();
}

// A write to a signal two memos read, both read by a third: the third, computed when first read,
// computes once per write.
fn diamond(c: &mut Criterion) {
    let computes = counter();
    in_scope(
        || {
            let source = Signal::new(0_u64);
            let left = Memo::new(move || source.get() + 1);
            let right = Memo::new(move || source.get() * 2);
            let join_computes = Rc::clone(&computes);
            let join = Memo::new(move || {
                bump(&join_computes);
                left.get() + right.get()
            });
            (source, join)
        },
        |(source, join)| {
            let mut value = 0;
            c.bench_function("diamond", |b| {
                b.iter(|| {
                    value += 1;
                    write(source, value);
                    join.get()
                });
            });
            assert_eq!(
                computes.get(),
                value,
                "the join computed other than once per write"
            );
            assert_eq!(join.get(), 3 * value + 1);
        },
    );
}

// A write to one of the `count` signals a memo sums, then a read of the memo, which reads and
// tracks every signal again.
fn tracked_reads(c: &mut Criterion) {
    let mut group = c.benchmark_group("tracked_reads");
    for count in [10_u64, 100] {
        in_scope(
            || {
                let signals: Vec<Signal<u64>> = (0..count).map(|_| Signal::new(1)).collect();
                let summed = signals.clone();
                (
                    signals,
                    Memo::new(move || summed.iter().map(Signal::get).sum::<u64>()),
                )
            },
            |(signals, sum)| {
                let mut value = 1;
                group.bench_function(BenchmarkId::from_parameter(count), |b| {
                    b.iter(|| {
                        value += 1;
                        write(&signals[0], value);
                        sum.get()
                    });
                });
                assert_eq!(sum.get(), value + count - 1);
            },
        );
    }
    group.finish();
}

// A batch that writes each of 100 signals one effect reads: the effect runs once per batch.
fn batched(c: &mut Criterion) {
    let runs = counter();
    in_scope(
        || {
            let signals: Vec<Signal<u64>> = (0..100).map(|_| Signal::new(0)).collect();
            let read = signals.clone();
            let effect_runs = Rc::clone(&runs);
            effect(move || {
                black_box(read.iter().map(Signal::get).sum::<u64>());
                bump(&effect_runs);
            });
            signals
        },
        |signals| {
            let mut batches = 0;
            c.bench_function("batch/100", |b| {
                b.iter(|| {
                    batches += 1;
                    batch(|| signals.iter().for_each(|signal| signal.set(batches)));
                });
            });
            assert_eq!(
                runs.get(),
                1 + batches,
                "the effect ran other than once per batch"
            );
        },
    );
}

// A child scope's whole life: 10 signals, a memo over them, and an effect that reads the memo and
// makes a signal of its own on each run, made, written once (so the effect runs twice), and
// disposed.
fn scope_lifetime(c: &mut Criterion, name: &str, dispose: impl Fn(&Scope)) {
    let before = live_counts();
    let parent = Scope::new_root();
    let runs = counter();
    let mut scopes = 0;
    let parent_only = live_counts();
    c.bench_function(name, |b| {
        b.iter(|| {
            scopes += 1;
            let scope = parent.child();
            let first = scope.run(|| {
                let signals: Vec<Signal<u64>> = (0..10).map(Signal::new).collect();
                let first = signals[0];
                let sum = Memo::new(move || signals.iter().map(Signal::get).sum::<u64>());
                let effect_runs = Rc::clone(&runs);
                effect(move || {
                    black_box(Signal::new(sum.get()));
                    bump(&effect_runs);
                });
                first
            });
            write(&first, 1);
            dispose(&scope);
        });
    });
    assert_no_leak(parent_only);
    parent.dispose();
    assert_eq!(
        runs.get(),
        2 * scopes,
        "the effect didn't run again after the write"
    );
    assert_no_leak(before);
}

fn scope(c: &mut Criterion) {
    scope_lifetime(c, "scope/create_dispose", Scope::dispose);
}

fn scope_if_reachable(c: &mut Criterion) {
    scope_lifetime(
        c,
        "scope/create_dispose_if_reachable",
        Scope::dispose_if_reachable,
    );
}

static WIDTH: PropertyKey<u32> = PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);

/// The sum of `0..count`, which reading `count` values made from their indices adds up to.
fn index_sum(count: u32) -> u64 {
    u64::from(count) * u64::from(count - 1) / 2
}

// Many properties read once each, untracked, as a layout pass reads every element's: once they no
// longer fit in the cache, a read costs what it takes to reach the value. The floor reads the same
// number of plain cells.
fn property_reads(c: &mut Criterion) {
    let mut group = c.benchmark_group("property/read_many");
    for count in [1_000_u32, 100_000] {
        in_scope(
            || {
                (0..count)
                    .map(|index| Property::new(&WIDTH, index))
                    .collect::<Vec<_>>()
            },
            |properties| {
                let sum = |properties: &[Property<u32>]| {
                    properties
                        .iter()
                        .map(|property| u64::from(property.get()))
                        .sum::<u64>()
                };
                assert_eq!(
                    sum(properties),
                    index_sum(count),
                    "a property read other than its value"
                );
                group.bench_function(BenchmarkId::from_parameter(count), |b| {
                    b.iter(|| sum(black_box(properties)))
                });
            },
        );
    }
    group.finish();
    let mut group = c.benchmark_group("property/read_many_floor");
    for count in [1_000_u32, 100_000] {
        let cells: Vec<Cell<u32>> = (0..count).map(Cell::new).collect();
        let sum = |cells: &[Cell<u32>]| cells.iter().map(|cell| u64::from(cell.get())).sum::<u64>();
        assert_eq!(
            sum(&cells),
            index_sum(count),
            "a cell read other than its value"
        );
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| sum(black_box(&cells)))
        });
    }
    group.finish();
}

/// `signals` signals that `count` effects each read in full, each effect in a root scope of its
/// own: a scope that lists many children searches that list when one of them is disposed, which
/// would add its own cost to what the bench measures.
struct Readers {
    root: Scope,
    signals: Vec<Signal<u64>>,
    scopes: Vec<Scope>,
}

impl Readers {
    /// Makes the signals and the effects, each of which bumps `runs` when it runs.
    fn new(signals: usize, count: usize, runs: &Rc<Cell<u64>>) -> Self {
        let root = Scope::new_root();
        let signals: Vec<Signal<u64>> = root.run(|| (0..signals).map(|_| Signal::new(0)).collect());
        let scopes = (0..count)
            .map(|_| {
                let scope = Scope::new_root();
                let (read, runs) = (signals.clone(), Rc::clone(runs));
                scope.run(|| {
                    effect(move || {
                        black_box(read.iter().map(Signal::get).sum::<u64>());
                        bump(&runs);
                    });
                });
                scope
            })
            .collect();
        Self {
            root,
            signals,
            scopes,
        }
    }

    /// Disposes the readers one at a time, in the order they were made, then the signals.
    fn dispose(&self) {
        self.scopes.iter().for_each(Scope::dispose);
        self.root.dispose();
    }

    /// Checks, outside any timing, that disposing the readers leaves nothing that a write reaches
    /// and nothing alive, and that each of the `count` effects ran once when made.
    fn check(signals: usize, count: usize) {
        let (runs, before) = (counter(), live_counts());
        let readers = Readers::new(signals, count, &runs);
        assert_eq!(runs.get(), count as u64, "an effect didn't run when made");
        readers.scopes.iter().for_each(Scope::dispose);
        readers.signals.iter().for_each(|signal| write(signal, 1));
        assert_eq!(runs.get(), count as u64, "a disposed effect ran again");
        readers.root.dispose();
        assert_no_leak(before);
    }
}

// Disposing `count` readers of one signal, one at a time: each disposal takes its effect out of
// the signal's list of readers.
fn fan_out_dispose(c: &mut Criterion) {
    let mut group = c.benchmark_group("fan_out_dispose");
    group.sample_size(10);
    for count in SCALES {
        Readers::check(1, count);
        let runs = counter();
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched_ref(
                || Readers::new(1, count, &runs),
                |readers| readers.dispose(),
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// How many signals each reader of `clear_wide_readers` reads: the most a reader checks a new read
/// against its own list for, so that building the readers is linear in their number.
const SHARED: usize = 8;

// Disposing `count` readers that all read the same `SHARED` signals, one at a time: each
// disposal takes the reader out of every one of those signals' lists, and the reader that
// fills its place there is the one whose sources are searched for the signal.
fn clear_wide_readers(c: &mut Criterion) {
    let mut group = c.benchmark_group("clear_wide_readers");
    group.sample_size(10);
    for count in SCALES {
        Readers::check(SHARED, count);
        let runs = counter();
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched_ref(
                || Readers::new(SHARED, count, &runs),
                |readers| readers.dispose(),
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// `count` signals, each read first by a narrow effect of its own and then by one wide effect that
/// reads them all, every effect in a root scope of its own.
struct NarrowBesideWide {
    root: Scope,
    signals: Vec<Signal<u64>>,
    narrow: Vec<Scope>,
    wide: Scope,
}

impl NarrowBesideWide {
    /// Makes the signals and the effects, each of which bumps `runs` when it runs.
    fn new(count: usize, runs: &Rc<Cell<u64>>) -> Self {
        let root = Scope::new_root();
        let signals: Vec<Signal<u64>> = root.run(|| (0..count).map(|_| Signal::new(0)).collect());
        let narrow = signals
            .iter()
            .map(|signal| {
                let (signal, runs) = (*signal, Rc::clone(runs));
                let scope = Scope::new_root();
                scope.run(|| {
                    effect(move || {
                        black_box(signal.get());
                        bump(&runs);
                    });
                });
                scope
            })
            .collect();
        let wide = Scope::new_root();
        let (read, wide_runs) = (signals.clone(), Rc::clone(runs));
        wide.run(|| {
            effect(move || {
                black_box(read.iter().map(Signal::get).sum::<u64>());
                bump(&wide_runs);
            });
        });
        Self {
            root,
            signals,
            narrow,
            wide,
        }
    }

    /// Disposes the narrow effects one at a time, in the order they were made, then the wide one
    /// and the signals.
    fn dispose(&self) {
        self.narrow.iter().for_each(Scope::dispose);
        self.wide.dispose();
        self.root.dispose();
    }

    /// Checks, outside any timing, that each of the `count` narrow effects and the wide one ran
    /// once when made, that once the narrow ones are disposed a write reaches the wide one alone,
    /// and that nothing is left alive.
    fn check(count: usize) {
        let (runs, before) = (counter(), live_counts());
        let readers = Self::new(count, &runs);
        assert_eq!(
            runs.get(),
            count as u64 + 1,
            "an effect didn't run when made"
        );
        readers.narrow.iter().for_each(Scope::dispose);
        write(&readers.signals[0], 1);
        assert_eq!(
            runs.get(),
            count as u64 + 2,
            "a write reached other than the wide effect"
        );
        readers.dispose();
        assert_no_leak(before);
    }
}

// Disposing, one at a time, `count` narrow readers that each read a signal of their own beside one
// wide reader of all `count` signals: each disposal takes the narrow reader out of its signal's
// list, and the wide reader that fills its place there must not be searched for the signal.
fn clear_narrow_beside_wide(c: &mut Criterion) {
    let mut group = c.benchmark_group("clear_narrow_beside_wide");
    group.sample_size(10);
    for count in SCALES {
        NarrowBesideWide::check(count);
        let runs = counter();
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched_ref(
                || NarrowBesideWide::new(count, &runs),
                |readers| readers.dispose(),
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// A parent scope and `count` child scopes, each holding a signal.
struct Siblings {
    parent: Scope,
    children: Vec<Scope>,
}

impl Siblings {
    fn new(count: usize) -> Self {
        let parent = Scope::new_root();
        let children = (0..count)
            .map(|_| {
                let child = parent.child();
                child.run(|| Signal::new(0_u64));
                child
            })
            .collect();
        Self { parent, children }
    }

    /// Disposes the children one at a time, in the order they were made, then the parent.
    fn dispose(&self) {
        self.children.iter().for_each(Scope::dispose);
        self.parent.dispose();
    }
}

// Disposing the `count` child scopes of one parent, one at a time: each disposal takes the child
// out of its parent's list of children.
fn dispose_sibling_scopes(c: &mut Criterion) {
    let mut group = c.benchmark_group("dispose_sibling_scopes");
    group.sample_size(10);
    for count in SCALES {
        let before = live_counts();
        let siblings = Siblings::new(count);
        assert_eq!(live_counts().scopes, before.scopes + count + 1);
        siblings.children.iter().for_each(Scope::dispose);
        assert_eq!(
            live_counts().scopes,
            before.scopes + 1,
            "a child outlived its disposal"
        );
        assert_eq!(live_counts().signals, before.signals);
        siblings.parent.dispose();
        assert_no_leak(before);
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched_ref(
                || Siblings::new(count),
                |siblings| siblings.dispose(),
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

// One effect that reads `count` signals, each made in a scope of its own, as the sources of a
// memo or an effect with many reads are. The signals go one at a time, first read first, so each
// disposal cuts the front of the effect's list of sources and every later source shifts.
fn free_sources_front_first(c: &mut Criterion) {
    let mut group = c.benchmark_group("free_sources_front_first");
    group.sample_size(10);
    for count in SCALES {
        let runs = counter();
        let setup = || {
            let root = Scope::new_root();
            let scopes: Vec<Scope> = (0..count).map(|_| Scope::new_root()).collect();
            let signals: Vec<Signal<u64>> = scopes
                .iter()
                .map(|scope| scope.run(|| Signal::new(1)))
                .collect();
            let reader_runs = Rc::clone(&runs);
            root.run(|| {
                effect(move || {
                    black_box(signals.iter().map(Signal::get).sum::<u64>());
                    bump(&reader_runs);
                });
            });
            (root, scopes)
        };
        let before = live_counts();
        let (root, scopes) = setup();
        assert_eq!(runs.get(), 1, "the effect didn't run when made");
        assert_eq!(live_counts().signals, before.signals + count);
        scopes.iter().for_each(Scope::dispose);
        flush_effects();
        assert_eq!(runs.get(), 1, "a freed source marked the effect");
        assert_eq!(live_counts().signals, before.signals);
        root.dispose();
        assert_no_leak(before);
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched_ref(
                setup,
                |(root, scopes)| {
                    scopes.iter().for_each(Scope::dispose);
                    root.dispose();
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

criterion_group!(
    reactive,
    signal,
    fan_out,
    memo_fan_out,
    memo_chain,
    cut_off,
    diamond,
    tracked_reads,
    batched,
    scope,
    scope_if_reachable,
    property_reads,
    fan_out_dispose,
    clear_wide_readers,
    clear_narrow_beside_wide,
    dispose_sibling_scopes,
    free_sources_front_first
);
criterion_main!(reactive);
