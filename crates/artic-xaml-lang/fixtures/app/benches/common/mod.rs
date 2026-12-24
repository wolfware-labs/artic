use artic::core::tree::UiTree;
use criterion::{BatchSize, Bencher};
use std::hint::black_box;

/// Times a loaded or compiled view with a fresh tree for each build.
pub(super) fn bench_build<T>(b: &mut Bencher<'_>, build: impl Fn(&mut UiTree) -> T) {
    b.iter_batched(
        UiTree::new,
        |mut tree| {
            black_box(build(&mut tree));
            tree
        },
        BatchSize::SmallInput,
    );
}
