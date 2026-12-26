// Creating a control template, building and freeing its subtree, and comparing it to a clone
// and to a different template. Check each subtree size before timing it.
//
// These cases are new. Once they land, save the baseline on main and compare on the branch:
//
//   cargo bench -p artic-registry --bench template -- --save-baseline main
//   cargo bench -p artic-registry --bench template -- --baseline main

use artic_core::tree::{Names, TreeKind, UiTree};
use artic_macros::UiType;
use artic_registry::{ControlTemplate, TemplateInstance, UiType};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

#[derive(Debug, UiType)]
struct Chip;

/// A template that builds a root and enough visual children to make `count` nodes.
fn template(count: usize) -> ControlTemplate {
    ControlTemplate::new::<Chip>(move |tree, _| {
        let root = tree.alloc(Box::new(Chip));
        for _ in 1..count {
            let child = tree.alloc(Box::new(Chip));
            tree.add_child(TreeKind::Visual, root, child);
        }
        TemplateInstance {
            root,
            names: Names::default(),
        }
    })
}

fn create(c: &mut Criterion) {
    assert!(std::ptr::eq(template(1).target(), Chip::TYPE_INFO));
    c.bench_function("control_template/new", |b| {
        b.iter(|| template(black_box(1)))
    });
}

fn instantiate(c: &mut Criterion) {
    let mut group = c.benchmark_group("control_template/instantiate");
    for count in [1, 64] {
        let mut tree = UiTree::new();
        let parent = tree.alloc(Box::new(Chip));
        let template = template(count);
        let build = |tree: &mut UiTree| template.instantiate(tree, parent).expect("infallible");
        let instance = build(&mut tree);
        assert_eq!(tree.len(), count + 1);
        tree.free(instance.root);
        assert_eq!(tree.len(), 1);
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter(|| {
                let instance = build(&mut tree);
                tree.free(black_box(instance.root));
            });
        });
    }
    group.finish();
}

fn equality(c: &mut Criterion) {
    let original = template(1);
    let clone = original.clone();
    let other = template(1);
    let compare = || {
        (
            original == *black_box(&clone),
            original == *black_box(&other),
        )
    };
    assert_eq!(compare(), (true, false));
    c.bench_function("control_template/eq", |b| b.iter(compare));
}

criterion_group!(benches, create, instantiate, equality);
criterion_main!(benches);
