// Hot reload's watcher threads end with the services they belong to. Watcher threads are counted
// process-wide, so this file runs as a process of its own. No watcher starts in a release build, so
// the file builds in debug builds alone.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

mod common;

use artic::xaml::{HotReload, namespaces, testing};
use common::reaches;
use std::path::Path;

// Restarting hot reload on another folder, here through `testing::start`, which starts it as
// `start` does, ends the replaced service's watcher thread, and stopping it ends the last one.
#[test]
fn restarting_and_stopping_end_the_watcher_threads() {
    let [first, second] = [(); 2].map(|()| tempfile::tempdir().expect("a temporary folder"));

    HotReload::start(namespaces(), Some(first.path()), |_, _| {});
    assert!(
        reaches(1, testing::watchers),
        "{} running",
        testing::watchers()
    );
    testing::start(namespaces(), Some(second.path()), |_, _| {});
    assert!(
        reaches(1, testing::watchers),
        "{} running",
        testing::watchers()
    );
    HotReload::start(namespaces(), None::<&Path>, |_, _| {});

    assert!(
        reaches(0, testing::watchers),
        "{} running",
        testing::watchers()
    );
}
