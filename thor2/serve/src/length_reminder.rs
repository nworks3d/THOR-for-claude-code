//! THE LENGTH REMINDER ON EVERY PROMPT THE OWNER TYPES.
//!
//! FOUND IN REAL EVALUATIONS (reports of 2026-10-20, 10-21 and 10-28): the
//! reply guard's length rule holds a reply over the limit, and the assistant
//! then writes the whole answer a second time, so the owner reads it twice. A
//! Stop runs after the reply, so the guard cannot warn first. What can be done
//! is to say the limit to the assistant BEFORE it writes: one short line in the
//! context of the prompt.
//!
//! IT USED TO BE SAID ONCE, on a session's first prompt. Counted on the real
//! replies of 30 days (2026-11-29): 540 length holds in 7,648 replies, about 18
//! a day, and no difference between the replies right after that one line and
//! the later ones (8.1 against 6.7 percent held). One conversation ran to 2,580
//! replies; a line at its start reaches none of them. After a hold the next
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

/// The length limit, in characters, of the length rule in `rulebook_text`.
/// `None` when the rulebook has no such rule or it has no limit.
pub fn limit_of(rulebook_text: &str) -> Option<usize> {
    crate::respond::parse_opt_in_rules(rulebook_text)
        .into_iter()
        .find(|r| r.base.id == RULE_ID)
        .map(|r| r.base.min_chars)
        .filter(|limit| *limit > 0)
}

/// The line itself. It says what the guard really lets through: a list the
/// person asked for, nothing else (the old line also named "a summary or a
/// report", which the guard holds).
pub fn text(limit: usize) -> String {
    format!(
        "[THOR] Keep this answer under {limit} characters, the outcome first. Only a list or overview the person asked for \
         in this message may be longer. A longer answer is held and has to be written again."
    )
}

/// The reminder for a prompt the owner typed: `Some` while the rulebook beside
/// the store carries the length rule, `None` otherwise.
pub fn for_prompt(db: &Path) -> Option<String> {
    limit_of(&std::fs::read_to_string(crate::respond::default_rulebook_path(db)).ok()?).map(text)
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
        assert_eq!(limit_of(RULEBOOK), Some(1000));
        assert_eq!(limit_of(&RULEBOOK.replace("1000", "1500")), Some(1500));
        assert_eq!(limit_of(&RULEBOOK.replace("\"min_chars\":1000,", "")), None, "a rule with no limit says nothing");
        assert_eq!(limit_of(&RULEBOOK.replace("answer-is-too-long", "renamed")), None);
        assert_eq!(limit_of("not json"), None);
    }

    #[test]
    fn every_prompt_is_told_with_the_limit_in_one_short_line() {
        let (dir, db) = store_with(Some(RULEBOOK));
        let line = for_prompt(&db).expect("a prompt is told");
        assert!(line.contains("under 1000 characters"), "{line}");
        assert!(line.len() < 240, "one short line: {} bytes", line.len());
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
