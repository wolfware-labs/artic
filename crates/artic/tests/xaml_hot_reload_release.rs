// In a release build hot reload is off, even when an app calls `HotReload::start` itself on a real
// folder: no watcher thread starts, and a view under the folder builds compiled. Watcher threads
// are counted process-wide, so this file runs as a process of its own. Run it with `cargo test
// --release -p artic --test xaml_hot_reload_release`.

#![cfg(all(feature = "xaml-hot-reload", not(debug_assertions)))]

use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::xaml::{HotReload, namespaces, testing};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// A card's compiled view: an empty border.
fn compiled_card(tree: &mut UiTree) -> Handle<Border> {
  tree.alloc_typed(Border::default())
}

// A direct `start` on a folder that holds a view starts no watcher thread, and the view builds
// through its compiled `build`.
#[test]
fn start_watches_nothing_in_a_release_build() {
  let views = tempfile::tempdir().expect("a temporary folder");
  let card = views.path().join("card.xaml");
  std::fs::write(&card, r#"<Border xmlns="https://artic.rs/ui" Padding="8"/>"#).expect("a view file");
  let mut tree = UiTree::new();

  HotReload::start(namespaces(), Some(views.path()), |_, _| panic!("nothing loads"));
  let handle = artic::__private::create_view(&mut tree, card.to_str().expect("a UTF-8 path"), compiled_card);
  thread::sleep(Duration::from_millis(300));

  assert_eq!(testing::watchers(), 0);
  let padding = tree.get_as::<Border>(handle.id()).expect("a border").padding.get();
  assert_eq!(padding, Default::default(), "the view built compiled");
}

// `testing::start`, which the benches use in the `bench` profile, watches in a release build too,
// and stopping hot reload ends its watcher thread.
#[test]
fn testing_start_watches_in_a_release_build() {
  let views = tempfile::tempdir().expect("a temporary folder");

  testing::start(namespaces(), Some(views.path()), |_, _| {});
  let started = watchers_reach(1);
  HotReload::start(namespaces(), None::<&Path>, |_, _| {});

  assert!(started, "{} running", testing::watchers());
  assert!(watchers_reach(0), "{} running", testing::watchers());
}

/// Whether the running watcher threads reach `count` within two seconds.
fn watchers_reach(count: usize) -> bool {
  let deadline = Instant::now() + Duration::from_secs(2);
  while testing::watchers() != count {
    if Instant::now() >= deadline {
      return false;
    }
    thread::sleep(Duration::from_millis(10));
  }
  true
}
