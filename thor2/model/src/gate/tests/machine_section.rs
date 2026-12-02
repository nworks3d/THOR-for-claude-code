//! The two sections of a filed evaluation report: a revise keeps
//! the machine block byte for byte and may change only what follows it.

use super::*;
use crate::item::{Item, Kind};

fn filed(own: &str) -> Item {
    Item {
        id: "eval-fxp-2026-09-28".to_string(),
        kind: Kind::Report,
        text: format!(
            "{}\nEvery line of this machine section was computed by THOR from its event log.\nJUDGEMENT: 0 item(s) on the \
                 frozen list.\n\n{AGENT_SECTION_BEGIN}\n{own}",
            machine_section_begin(26, 30)
        ),
        bindings: vec![],
        severity: None,
        project: Some("fxp".to_string()),
        tags: vec![crate::store::EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

#[test]
fn the_block_and_the_agent_section_read_back() {
    let item = filed("TLDR: evaluation of fxp. Nothing to add.");
    let block = machine_block(&item.text).expect("a machine block");
    assert!(block.starts_with(&format!(
        "=== MACHINE SECTION: derived from the log, seq 26 to 30; renderer {MACHINE_RENDERER_REV}; it cannot be edited ===\n"
    )));
    assert!(block.ends_with(&format!("\n\n{AGENT_SECTION_BEGIN}\n")));
    assert_eq!(agent_section(&item.text), "TLDR: evaluation of fxp. Nothing to add.");
    assert_eq!(machine_section_range(&item.text), Some((26, 30)));
    assert_eq!(machine_renderer_of(&item.text), Some(MACHINE_RENDERER_REV));
    assert_eq!(machine_block("TLDR: an old report with no machine section."), None);
    assert!(MACHINE_SECTION_BEGIN.starts_with(MACHINE_SECTION_PREFIX));
    assert!(names_a_section_header(&item.text) && !names_a_section_header(agent_section(&item.text)));
}

/// A header written before the renderer revision existed names none, and a
/// reader must still find its log positions: the validator tells such a
/// block apart from a current one by the missing revision alone.
#[test]
fn a_header_without_a_renderer_revision_still_reads_and_names_none() {
    let old = "=== MACHINE SECTION: derived from the log, seq 26 to 30; it cannot be edited ===\nbody\n\n".to_string()
        + AGENT_SECTION_BEGIN
        + "\nmine";
    assert_eq!(machine_section_range(&old), Some((26, 30)));
    assert_eq!(machine_renderer_of(&old), None);
    let other = old.replace("30; it", "30; renderer 7; it");
    assert_eq!(machine_renderer_of(&other), Some(7));
    assert_eq!(machine_section_range(&other), Some((26, 30)));
}

/// R15.5: a revise that changes one word of the machine section - or
/// drops it, or puts a header below it - is refused, naming what may
/// change instead.
#[test]
fn revising_the_machine_block_is_refused() {
    let existing = filed("TLDR: evaluation of fxp. Nothing to add.");
    let mut typo = existing.clone();
    typo.text = existing.text.replacen("machine section", "machine sectiom", 1);
    assert_ne!(typo.text, existing.text, "fixture sanity");
    let mut dropped = existing.clone();
    dropped.text = "TLDR: evaluation of fxp. Nothing to add.".to_string();
    let mut header_below = existing.clone();
    header_below.text = format!("{}\n=== MACHINE SECTION: added by hand", existing.text);
    for (what, updated) in [("a typo in the block", &typo), ("the block dropped", &dropped), ("a header below it", &header_below)] {
        let err = revise(&existing, updated).expect_err(what);
        assert!(
            err.problem.starts_with(
                "the machine section of an evaluation report cannot be edited; revise only the TLDR and remarks below it"
            ),
            "{what}: {}",
            err.problem
        );
        assert!(err.fix.contains("change only what follows that line"), "{what}: {}", err.fix);
    }
    // Dropping the tag changes nothing about it: the block stays.
    let mut untagged = typo.clone();
    untagged.tags = vec!["notes".to_string()];
    assert!(revise(&existing, &untagged).is_err(), "the block is kept whatever the tags say");
    // A report filed cannot be given a machine header by hand.
    let mut legacy = existing.clone();
    legacy.text = "TLDR: an old report.".to_string();
    let mut forged = legacy.clone();
    forged.text = format!("TLDR: an old report.\n{MACHINE_SECTION_MARK}: all settled");
    assert!(revise(&legacy, &forged).is_err(), "a hand-typed header on an old report");
}

/// G15.2: a revise that only fixes a typo below the agent header - or
/// appends a remark - goes through; so does any correction of an old
/// report that has no machine section at all.
#[test]
fn revising_only_the_tldr_is_allowed() {
    let existing = filed("TLDR: evaluaton of fxp. Nothing to add.");
    let mut fixed = existing.clone();
    fixed.text = existing.text.replace("evaluaton", "evaluation");
    assert_eq!(machine_block(&fixed.text), machine_block(&existing.text));
    revise(&existing, &fixed).expect("a typo below the agent header");
    let mut appended = existing.clone();
    appended.text = format!("{}\nOne more remark.", existing.text);
    revise(&existing, &appended).expect("an appended remark");
    let mut legacy = existing.clone();
    legacy.text = "TLDR: an old report.".to_string();
    let mut legacy_fixed = legacy.clone();
    legacy_fixed.text = "TLDR: an older report.".to_string();
    revise(&legacy, &legacy_fixed).expect("an old report with no machine section stays correctable");
    // Moving the report to another project FILES it there: the store's
    // filing path writes a fresh section, so this ground stays out of it.
    let mut moved = existing.clone();
    moved.project = Some("other".to_string());
    moved.text = "TLDR: evaluation of other.".to_string();
    assert!(newly_filed_as_evaluation(&existing, &moved));
    revise(&existing, &moved).expect("a move is a new filing, judged by the store");
    // A leftover spelling of the SAME project is not another project:
    // moving the report between the two spellings is no new filing.
    let mut spelled = existing.clone();
    spelled.project = Some("FXP".to_string());
    assert_eq!(existing.project.as_deref(), Some("fxp"));
    assert!(!newly_filed_as_evaluation(&existing, &spelled), "one name written two ways");
    revise(&existing, &spelled).expect("a respelled scope keeps the machine section untouched");
}
