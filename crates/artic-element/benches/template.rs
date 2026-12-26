// Apply, replace and look up parts in control templates. The idle pass has 1,000 plain nodes.
// Compare lookup/64 against apply/64 to isolate the hook's part lookups. After these cases land,
// save the baseline on main and compare on the branch:
//
//   cargo bench -p artic-element --bench template -- --save-baseline main
//   cargo bench -p artic-element --bench template -- --baseline main

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::property::Affects;
use artic_core::tree::{Names, TreeKind, UiTree};
use artic_element::{
    ControlTemplate, ElementImpl, ElementTypes, TemplateCx, TemplateInstance, TemplateLimits,
    TemplateState, Templated, apply_templates,
};
use artic_macros::element;
use common::Board;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::rc::Rc;

/// A control that can look up each of its named parts in its hook.
#[element]
#[derive(Debug)]
struct Panel {
    #[element(state)]
    #[ui(flatten)]
    template: TemplateState,
    lookup: Rc<[String]>,
    found: usize,
}

impl ElementImpl for Panel {
    fn on_apply_template(&mut self, cx: &mut TemplateCx<'_>) {
        self.found = self
            .lookup
            .iter()
            .filter_map(|name| cx.part::<Board>(name))
            .count();
    }
}

/// Builds one named board per part, with the first as the root.
fn template(parts: Rc<[String]>) -> ControlTemplate {
    ControlTemplate::new::<Panel>(move |tree, _| {
        let root = tree.alloc_typed(Board::default()).id();
        let mut names = vec![(parts[0].clone(), root)];
        for name in &parts[1..] {
            let node = tree.alloc_typed(Board::default()).id();
            tree.add_child(TreeKind::Visual, root, node);
            names.push((name.clone(), node));
        }
        TemplateInstance {
            root,
            names: Names::new(names),
        }
    })
}

fn apply(c: &mut Criterion) {
    let types = ElementTypes::from_link_time();
    for (case, count, lookup) in [
        ("apply", 1, false),
        ("apply", 64, false),
        ("lookup", 64, true),
    ] {
        let parts: Rc<[String]> = (0..count).map(|i| format!("PART_{i}")).collect();
        let template = template(parts.clone());
        let lookups = if lookup { parts } else { Rc::default() };
        let build = |tree: &mut UiTree| {
            let panel = Panel {
                lookup: lookups.clone(),
                ..Panel::default()
            };
            panel.template().set(Some(template.clone()));
            let control = tree.alloc_typed(panel);
            apply_templates(tree, &types, control.id(), TemplateLimits::default());
            control
        };
        let mut tree = UiTree::new();
        let control = build(&mut tree);
        assert_eq!(tree.len(), count + 1);
        assert_eq!(control.get(&tree).found, lookups.len());
        tree.free(control.id());
        assert!(tree.is_empty());

        c.bench_function(&format!("template/{case}/{count}"), |b| {
            b.iter(|| {
                let control = build(&mut tree);
                black_box(control.get(&tree).found);
                tree.free(control.id());
            });
        });
    }
}

fn replace(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let types = ElementTypes::from_link_time();
    let panel = tree.alloc_typed(Panel::default());
    let parts: Rc<[String]> = Rc::from(["PART_Body".to_owned()]);
    let mut templates = [template(parts.clone()), template(parts)];
    let mut swap = |tree: &mut UiTree| {
        templates.swap(0, 1);
        panel.get(tree).template().set(Some(templates[0].clone()));
        apply_templates(tree, &types, panel.id(), TemplateLimits::default());
    };
    swap(&mut tree);
    let first = tree.children(TreeKind::Visual, panel.id()).next().unwrap();
    swap(&mut tree);
    assert!(!tree.contains(first));
    assert_eq!(tree.children(TreeKind::Visual, panel.id()).count(), 1);
    assert_eq!(tree.len(), 2);

    c.bench_function("template/replace", |b| b.iter(|| swap(&mut tree)));
}

fn idle(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let types = ElementTypes::from_link_time();
    let root = tree.alloc_typed(Board::default()).id();
    for _ in 1..1000 {
        let child = tree.alloc_typed(Board::default()).id();
        tree.add_child(TreeKind::Visual, root, child);
    }
    assert_eq!(tree.len(), 1000);
    assert!(
        tree.take_dirty(Affects::TEMPLATE, TreeKind::Visual, root)
            .is_empty()
    );
    apply_templates(&mut tree, &types, root, TemplateLimits::default());
    assert_eq!(tree.len(), 1000);

    c.bench_function("template/pass_idle", |b| {
        b.iter(|| {
            apply_templates(
                &mut tree,
                &types,
                black_box(root),
                TemplateLimits::default(),
            )
        });
    });
}

criterion_group!(benches, apply, replace, idle);
criterion_main!(benches);
