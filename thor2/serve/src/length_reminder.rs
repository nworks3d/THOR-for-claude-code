//! THE LENGTH REMINDER ON EVERY PROMPT THE OWNER TYPES.
//!
//! The reply guard's length rule holds a reply over the limit, and the assistant
//! then writes the whole answer a second time, so the owner reads it twice. A
//! Stop runs after the reply, so the guard cannot warn first. What can be done
//! is to say the limit to the assistant BEFORE it writes: one short line in the
//! context of the prompt.
//!
//! IT IS NOT SAID ONCE, on a session's first prompt: counted on real replies, there
//! is no difference between the replies right after that one line and the later
//! ones, and one conversation can run to thousands of replies, none of which a
//! line at its start reaches. After a hold the next
//! reply is in order 98 times in 100, so the limit works while it is fresh. The
//! line is therefore said at every prompt the owner types.
//!
//! Narrow on purpose. Only when the owner's own rulebook has the length rule
//! (`answer-is-too-long`, with a limit above zero), so an owner who removed or
//! changed it gets the limit he set, or nothing. Never for a helper agent, a
//! copy or a run that records nothing (the caller, `hook_once`, decides that).
//! The limit is read from the rulebook itself, never written into this file,
//! and nothing is kept beside the store.

use std::path::Path;

/// The rulebook entry this reminder is about.
pub const RULE_ID: &str = "answer-is-too-long";

/// The length limit, in characters, of the length rule in `rulebook_text`, and whether a longer
/// answer is held (a block-tier rule that holds). `None` when the rulebook has no such rule or it
/// has no limit.
pub fn rule_of(rulebook_text: &str) -> Option<(usize, bool)> {
    crate::respond::parse_opt_in_rules(rulebook_text)
        .into_iter()
        .find(|r| r.base.id == RULE_ID)
        .filter(|r| r.base.min_chars > 0)
        .map(|r| (r.base.min_chars, r.tier == crate::respond::Tier::Block && r.on_break == crate::respond::OnBreak::Hold))
}

/// The line itself. Only a rule that really holds says so: one that is said at the next prompt
/// (or never blocks) does not threaten a hold that will not come.
pub fn text(limit: usize, holds: bool) -> String {
    let mut line = format!(
        "[THOR] Outcome first, then stop: no run-up, no restating, nothing twice, nothing unasked. Keep this answer \
         under {limit} characters unless the question really needs more. A list or overview the person asked for in \
         this message may be longer."
    );
    if holds {
        line.push_str(" A longer answer is held and has to be written again.");
    }
    line
}

/// The reminder for a prompt the owner typed: `Some` while the rulebook beside
/// the store carries the length rule, `None` otherwise.
pub fn for_prompt(db: &Path) -> Option<String> {
    let (limit, holds) = rule_of(&std::fs::read_to_string(crate::respond::default_rulebook_path(db)).ok()?)?;
    Some(text(limit, holds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const RULEBOOK: &str = r#"[
      {"id":"other","any_of":["x"],"reminder":"r"},
      {"id":"answer-is-too-long","tier":"block","min_chars":1000,"reminder":"r"}
    ]"#;

    fn store_with(rulebook: Option<&str>) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        if let Some(rulebook) = rulebook {
            std::fs::write(crate::respond::default_rulebook_path(&db), rulebook).unwrap();
        }
        (dir, db)
    }

    #[test]
    fn the_limit_is_the_rulebooks_own() {
        assert_eq!(rule_of(RULEBOOK), Some((1000, true)));
        assert_eq!(rule_of(&RULEBOOK.replace("1000", "1500")), Some((1500, true)));
        assert_eq!(rule_of(&RULEBOOK.replace("\"min_chars\":1000,", "")), None, "a rule with no limit says nothing");
        assert_eq!(rule_of(&RULEBOOK.replace("answer-is-too-long", "renamed")), None);
        assert_eq!(rule_of("not json"), None);
    }

    /// THE TEXT FOLLOWS THE MODE: a rule that holds says the answer is held and written again; one
    /// said at the next prompt (or a warn-tier one) does not threaten a hold that will not come,
    /// and both leave room for a question that really needs more.
    #[test]
    fn the_reminder_follows_what_a_breach_does() {
        let next = RULEBOOK.replace("\"tier\":\"block\",", "\"tier\":\"block\",\"on_break\":\"next_prompt\",");
        assert_eq!(rule_of(&next), Some((1000, false)));
        assert_eq!(rule_of(&RULEBOOK.replace("\"block\"", "\"warn\"")), Some((1000, false)), "a warn-tier rule never holds");
        let (_dir, db) = store_with(Some(&next));
        let said = for_prompt(&db).unwrap();
        assert!(said.contains("no run-up, no restating, nothing twice, nothing unasked") && said.contains("unless the question really needs more"), "{said}");
        assert!(!said.contains("held") && !said.contains("again"), "{said}");
        let (_dir2, db2) = store_with(Some(RULEBOOK));
        let held = for_prompt(&db2).unwrap();
        assert!(held.contains("unless the question really needs more") && held.contains("A longer answer is held and has to be written again"), "{held}");
    }

    /// What "one short line" means for the reminder.
    const ONE_SHORT_LINE_BYTES: usize = 300;

    #[test]
    fn every_prompt_is_told_with_the_limit_in_one_short_line() {
        let (dir, db) = store_with(Some(RULEBOOK));
        let line = for_prompt(&db).expect("a prompt is told");
        assert!(line.contains("under 1000 characters"), "{line}");
        assert!(line.len() < ONE_SHORT_LINE_BYTES, "one short line: {} bytes", line.len());
        assert!(line.is_ascii());
        assert_eq!(for_prompt(&db), Some(line), "and the next prompt is told again");
        let beside: Vec<String> =
            std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(beside.len(), 1, "nothing is kept beside the store: {beside:?}");
    }

    #[test]
    fn nothing_is_said_without_the_rule() {
        let (_dir, db) = store_with(None);
        assert_eq!(for_prompt(&db), None, "no rulebook");
        let (_dir2, db2) = store_with(Some(r#"[{"id":"other","any_of":["x"],"reminder":"r"}]"#));
        assert_eq!(for_prompt(&db2), None, "no length rule");
    }
}
