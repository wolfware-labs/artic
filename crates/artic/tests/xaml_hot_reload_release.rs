// In a release build hot reload is off, even when an app calls `HotReload::start` itself on a real
// folder: no watcher thread starts. Watcher threads are counted process-wide, so this file runs as
// a process of its own, and its tests take `WATCHERS` first. Run it with `cargo test --release -p
// artic --test xaml_hot_reload_release`. A code type's `create` building compiled there is the
// fixture app's `tests/release.rs`.

#![cfg(all(feature = "xaml-hot-reload", not(debug_assertions)))]

mod common;

use artic::xaml::{HotReload, namespaces, testing};
use common::reaches;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// Held by each test, since each reads the process-wide count of watcher threads.
static WATCHERS: Mutex<()> = Mutex::new(());

// A direct `start` on a folder that holds a view starts no watcher thread.
#[test]
fn start_watches_nothing_in_a_release_build() {
    let _watchers = WATCHERS.lock().unwrap_or_else(PoisonError::into_inner);
    let views = tempfile::tempdir().expect("a temporary folder");
    let card = views.path().join("card.xaml");
    std::fs::write(
        &card,
        r#"<Border xmlns="https://artic.rs/ui" Padding="8"/>"#,
    )
    .expect("a view file");

    HotReload::start(namespaces(), Some(views.path()), |_, _| {
        panic!("nothing loads")
    });
    thread::sleep(Duration::from_millis(300));

    assert_eq!(testing::watchers(), 0);
}

// `testing::start`, which the benches use in the `bench` profile, watches in a release build too,
// and stopping hot reload ends its watcher thread.
#[test]
fn testing_start_watches_in_a_release_build() {
    let _watchers = WATCHERS.lock().unwrap_or_else(PoisonError::into_inner);
    let views = tempfile::tempdir().expect("a temporary folder");

    testing::start(namespaces(), Some(views.path()), |_, _| {});
    let started = reaches(1, testing::watchers);
    HotReload::start(namespaces(), None::<&Path>, |_, _| {});

    assert!(started, "{} running", testing::watchers());
    assert!(
        reaches(0, testing::watchers),
        "{} running",
        testing::watchers()
    );
}
