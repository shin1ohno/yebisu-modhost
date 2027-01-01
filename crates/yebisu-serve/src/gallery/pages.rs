//! Makes answers fit into one message. Texts get shorter; no row is dropped
//! without a word.

use yebisu_gallery::shorten;
use yebisu_scene_wire::{GalleryAnswer, GalleryFacts, GalleryItem, HostControl};

use super::failed;

/// Characters of each text, less with every try.
const STEPS: [usize; 6] = [4000, 600, 240, 120, 60, 24];

/// The same answer, or a shorter one that one message can hold.
pub fn fitting(id: u32, answer: GalleryAnswer) -> GalleryAnswer {
    for most in STEPS {
        let answer = shortened(answer.clone(), most);
        let control = HostControl::Gallery { id, answer };
        if control.to_bytes(1).is_ok()
            && let HostControl::Gallery { answer, .. } = control
        {
            return answer;
        }
    }
    failed(match answer {
        GalleryAnswer::Approval { .. } => {
            "What it would do is too long to be shown, so it cannot be approved."
        }
        _ => "The answer is too large.",
    })
}

fn item(item: &mut GalleryItem, most: usize) {
    item.summary = shorten(&item.summary, most.min(600));
    item.name = shorten(&item.name, most.clamp(40, 200));
    item.tried = shorten(&item.tried, most.clamp(40, 200));
}

fn rows(rows: &mut [String], most: usize) {
    for row in rows {
        *row = shorten(row, most);
    }
}

fn facts(facts: &mut GalleryFacts, most: usize, is_card: bool) {
    for all in [
        &mut facts.runs,
        &mut facts.hosts,
        &mut facts.others,
        &mut facts.notes,
        &mut facts.yours,
        &mut facts.left_out,
    ] {
        rows(all, most);
    }
    for step in &mut facts.steps {
        for text in [&mut step.title, &mut step.why, &mut step.outcome] {
            *text = shorten(text, most);
        }
        // What is not shown whole cannot be approved, so a command stays as it is, and
        // where the person is asked a difference too.
        if !is_card {
            step.difference = shorten(&step.difference, most);
        }
    }
    // A command that is cut must not look whole: it ends with an ellipsis.
    for tool in &mut facts.tools {
        tool.command = shorten(&tool.command, most);
    }
}

fn shortened(mut answer: GalleryAnswer, most: usize) -> GalleryAnswer {
    match &mut answer {
        GalleryAnswer::List { items, .. } => items.iter_mut().for_each(|one| item(one, most)),
        GalleryAnswer::Details {
            item: one,
            text,
            needs,
            facts: all,
        } => {
            item(one, most);
            *text = shorten(text, most);
            rows(needs, most);
            facts(all, most, false);
        }
        GalleryAnswer::Approval {
            item: one,
            needs,
            facts: all,
            ..
        } => {
            item(one, most);
            rows(needs, most);
            facts(all, most, true);
        }
        GalleryAnswer::Done {
            item: one,
            ways,
            notes,
        } => {
            item(one, most);
            rows(ways, most);
            rows(notes, most);
        }
        _ => {}
    }
    answer
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
