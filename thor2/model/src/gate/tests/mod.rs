use super::*;
use crate::item::{Kind, Severity};

mod aside;
mod build_check;
mod check_shape;
mod declare_shape;
mod exemption;
mod global_scope;
mod kind_rules;
mod machine_section;
mod moments_and_cleared;
mod opposition;
mod refusal_kinds;
mod requires_checks;
mod retract_and_open_points;
mod secrets;
mod targets;
mod text_and_falsifier;
mod two_tracks;
mod warnings;
mod weakening;

/// `item` with every check literal its text does not name appended to
/// the text in quotes - for the tests of a check's SHAPE, which are not
/// about A4 (a literal must be named in the rule's own words).
pub(super) fn naming(item: &Item) -> Item {
    let mut out = item.clone();
    let unnamed = unnamed_literals(&out);
    if !unnamed.is_empty() {
        out.text = format!("{} ({})", out.text, unnamed.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(" "));
    }
    out
}

pub(super) fn base(kind: Kind) -> Item {
    Item {
        id: "id-1".to_string(),
        kind,
        text: "do the thing".to_string(),
        // An Orientation must carry a binding like a Rule (ground 1), so the
        // default one is pinned; the tests of a Rule set their own.
        bindings: if kind == Kind::Orientation { vec![Binding::Always] } else { vec![] },
        severity: None,
        // A project by default, for the same reason the falsifier below is
        // valid by default: ground 19 refuses a GLOBAL item that names a
        // source file, and most grounds' tests below need to name one
        // (`src/courier.rs` is the running example for anchors). Without a
        // project here they would all be exercising ground 19 instead of
        // the ground they are named after. Ground 19's own tests clear
        // this explicitly.
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        // A valid falsifier by default so every OTHER ground's tests
        // below keep exercising the ground they name, not ground 10 -
        // ground 10's own tests override this explicitly (to None or to
        // blank) to prove that check on its own.
        falsifier: Some("the thing turns out to have already been done".to_string()),
        check: None,
    }
}

pub(super) fn bound(kind: Kind) -> Item {
    let mut item = base(kind);
    if kind.can_fire() {
        item.bindings = vec![Binding::Always];
    }
    item
}

// -------------------------------------------------------- ground 19
//
// Why: measured on the owner's store. A
// fact carrying no project is served in every project, and 421 of them
// were. Among those: "In THOR 1.0 emit lib.rs enkel additionalContext",
// "ensure_working_contract (thor/src/cli.rs) zaait...", "main.rs
// herschrijft verbatim-UNC-paden", "serve/src/lookup.rs MIN_SIMILARITY is
// 0.50". Each was written inside THOR's own checkout and then handed to
// sessions in unrelated projects as general truth. A project filter can
// never scope out a global item, which is exactly why nothing warned.
//
// The acceptance tests below matter as much as the refusals: the same
// measurement found 46 global items naming settings.json, CLAUDE.md,
// check-private-data.sh, docker-compose.yml or Chart.js, and every one of
// those was correctly global.

pub(super) fn global(kind: Kind, text: &str) -> Item {
    let mut item = base(kind);
    item.project = None;
    item.bindings = vec![Binding::Always];
    item.text = text.to_string();
    item
}

// --------------------------------------------- ground 29: check_opposition

pub(super) fn contains(path: &str, literal: &str) -> Check {
    Check::Contains { path: path.to_string(), literal: literal.to_string() }
}

pub(super) fn absent(path: &str, literal: &str) -> Check {
    Check::Absent { path: path.to_string(), literal: literal.to_string() }
}

pub(super) fn absent_all(path: &str, literals: &[&str]) -> Check {
    Check::AbsentAll { path: path.to_string(), literals: literals.iter().map(|s| s.to_string()).collect() }
}
