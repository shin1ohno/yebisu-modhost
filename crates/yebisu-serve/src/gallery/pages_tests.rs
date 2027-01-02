use yebisu_scene_wire::{GalleryKind, GalleryStep};

use super::*;

#[test]
fn a_full_page_fits_into_one_message() {
    let items = (0..200).map(|at| GalleryItem {
        key: format!("mods:owner/repository-{at}/folder"),
        kind: GalleryKind::Mod,
        name: "名".repeat(100),
        summary: "説明".repeat(900),
        ..GalleryItem::default()
    });
    let answer = GalleryAnswer::List {
        total: 2000,
        offset: 0,
        items: items.collect(),
        stopped: false,
        stale: String::new(),
    };
    let GalleryAnswer::List { items, .. } = fitting(7, answer) else {
        panic!("no list");
    };
    assert_eq!(items.len(), 200);
    assert!(items.iter().all(|item| item.summary.ends_with('…')));
}

#[test]
fn a_short_answer_stays_as_it_is() {
    let answer = GalleryAnswer::Details {
        item: GalleryItem::default(),
        text: "What it is.".to_owned(),
        needs: vec!["Nothing.".to_owned()],
        facts: Box::default(),
    };
    assert_eq!(fitting(1, answer.clone()), answer);
}

#[test]
fn an_approval_never_loses_its_statement() {
    let statement = "Everything you can do here.".to_owned();
    let answer = GalleryAnswer::Approval {
        item: GalleryItem::default(),
        statement: statement.clone(),
        needs: vec!["x".repeat(3000); 60],
        facts: Box::default(),
    };
    let GalleryAnswer::Approval {
        statement: told,
        needs,
        ..
    } = fitting(1, answer)
    else {
        panic!("no approval");
    };
    assert_eq!(told, statement);
    assert_eq!(needs.len(), 60);
}

/// Whoever reads a part of it cannot approve all of it.
#[test]
fn what_is_approved_is_shown_whole_or_not_at_all() {
    let approval = |count: usize| {
        let step = GalleryStep {
            difference: "+ one line of it\n".repeat(900),
            ..GalleryStep::default()
        };
        GalleryAnswer::Approval {
            item: GalleryItem::default(),
            statement: String::new(),
            needs: vec!["x".repeat(3000); 60],
            facts: Box::new(GalleryFacts {
                steps: vec![step; count],
                ..GalleryFacts::default()
            }),
        }
    };
    let GalleryAnswer::Approval { facts, .. } = fitting(1, approval(2)) else {
        panic!("no approval");
    };
    assert!(
        facts
            .steps
            .iter()
            .all(|step| step.difference.lines().count() == 900)
    );
    let GalleryAnswer::Failed { text } = fitting(1, approval(6)) else {
        panic!("it can be approved");
    };
    assert!(text.contains("cannot be approved"), "{text}");
}
