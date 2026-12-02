use super::*;

/// The property that keeps this change from moving anything that was
/// already tuned: a short item is still exactly one vector, byte for byte
/// what it was before parts existed.
#[test]
fn a_short_item_is_still_one_part() {
    let text = "MIN_SIMILARITY is 0.50, raised from 0.45 on 2026-08-05.";
    assert_eq!(split_for_embedding(text), vec![text.to_string()]);
}

/// Why: the embedder truncates at
/// 1000 characters, so everything past that in a long item never reached
/// the model. Every part must therefore stay under that bound.
#[test]
fn no_part_is_long_enough_to_be_truncated_by_the_embedder() {
    let para = "Een alinea over hydratatie en bloem. ".repeat(40);
    let text = format!("{para}\n\n{para}\n\n{para}");
    let parts = split_for_embedding(&text);
    assert!(parts.len() > 1, "a long item must be split at all");
    for p in &parts {
        assert!(p.chars().count() <= PART_CHARS, "a part of {} chars would be cut", p.chars().count());
    }
}

/// Why: when the only
/// boundary inside the bound sits at position 0, the cut consumed nothing
/// and the loop spun forever. A build that never returns is worse than one
/// that splits a word, so a cut is never allowed to be zero.
#[test]
fn a_boundary_at_the_very_start_cannot_stall_the_split() {
    let text = format!(" {}", "x".repeat(PART_CHARS * 3));
    let parts = split_for_embedding(&text);
    assert!(!parts.is_empty());
    for p in &parts {
        assert!(p.chars().count() <= PART_CHARS);
    }
}

/// Nothing may be dropped on the floor: every word of the item has to end
/// up in some part, or the search would go quiet about content that is
/// really there - the exact failure this whole change exists to fix.
#[test]
fn splitting_keeps_every_word() {
    let text = format!("{}\n\n{}\n\n{}", "eerste ".repeat(200), "tweede ".repeat(200), "derde ".repeat(200));
    let parts = split_for_embedding(&text);
    let joined: String = parts.join(" ");
    for woord in ["eerste", "tweede", "derde"] {
        assert!(joined.contains(woord), "{woord} disappeared while splitting");
    }
    let orig = text.split_whitespace().count();
    let after = joined.split_whitespace().count();
    assert_eq!(orig, after, "splitting must not lose or duplicate a word");
}
