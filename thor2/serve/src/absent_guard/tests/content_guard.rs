use super::*;

pub(super) fn item_with_check(id: &str, check_path: &str, literal: &str) -> RankedItem {
    RankedItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep this file clean"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: check_path.to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Absent { path: check_path.to_string(), literal: literal.to_string() }),
        },
        via: None,
    }
}

/// The set-form counterpart to `item_with_check`: the same rule carrying a
/// `Check::AbsentAll` that forbids every one of `literals` together.
pub(super) fn item_with_absent_all_check(id: &str, check_path: &str, literals: &[&str]) -> RankedItem {
    let mut ranked = item_with_check(id, check_path, "");
    ranked.item.check = Some(Check::AbsentAll {
        path: check_path.to_string(),
        literals: literals.iter().map(|s| s.to_string()).collect(),
    });
    ranked
}

// --------------------------------------------------------------- block

/// An item reaches this pool either because a TARGET matched the file or
/// because a MOMENT matched, and moments are derived from the path, so a
/// filename carrying the word "prod" is enough. The check's path is a
/// currency proof only, so a moment-only match has to land inside the file
/// the check itself names; a target-matched item is unaffected, its binding
/// already said this file.
#[test]
fn a_moment_bound_rule_does_not_refuse_a_write_to_a_file_its_check_never_names() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    std::fs::write(dir.path().join("OTHER.md"), "# other\n").unwrap();

    // Absolute, exactly as the hook payload delivers a written path.
    let notes = dir.path().join("NOTES.md").to_string_lossy().to_string();
    let other = dir.path().join("OTHER.md").to_string_lossy().to_string();

    let mut moment_only = item_with_check("m1", "NOTES.md", "forbidden");
    moment_only.item.bindings = vec![Binding::Moment(intent::Action::ProdData)];
    let content = "this write carries the forbidden word";

    assert_eq!(
        find_violation(&[moment_only.clone()], &other, content, Some(dir.path())),
        None,
        "a rule whose check names NOTES.md must not refuse a write to OTHER.md"
    );
    assert!(
        find_violation(&[moment_only], &notes, content, Some(dir.path())).is_some(),
        "the file the check actually names must still be protected"
    );

    // Mixed bindings: an item can carry a Target binding AND reach this pool
    // through a Moment, because a Dir or Command target, or a Path target naming
    // a different file, cannot match the Path target a file touch builds. The
    // scope question is whether a Path binding actually names THIS file, not
    // whether the item carries a target.
    let anchored_elsewhere = item_with_check("t1", "NOTES.md", "forbidden");
    assert_eq!(
        find_violation(&[anchored_elsewhere], &other, content, Some(dir.path())),
        None,
        "a rule anchored at NOTES.md must not refuse a write to OTHER.md, however it got into the pool"
    );

    let mut moment_and_dir = item_with_check("t2", "NOTES.md", "forbidden");
    moment_and_dir.item.bindings = vec![
        Binding::Moment(intent::Action::ProdData),
        Binding::Target { kind: TargetKind::Dir, value: "config".to_string() },
    ];
    assert_eq!(
        find_violation(&[moment_and_dir], &other, content, Some(dir.path())),
        None,
        "carrying a Dir target does not scope a moment-reached rule to an unrelated file"
    );
}

/// A write containing the forbidden literal into the anchored file is blocked,
/// with a message that names the rule that fired and quotes where the text is.
#[test]
fn a_forbidden_literal_in_the_proposed_write_is_blocked_and_names_the_rule_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let ranked = vec![item_with_check("r1", "NOTES.md", "forbidden")];
    let content = "the quick brown fox jumps over the forbidden fence into the garden";

    let reason = find_violation(&ranked, "NOTES.md", content, Some(dir.path())).expect("must block");

    let marker_idx = reason.find("[THOR]").expect("must carry the THOR marker");
    let id_idx = reason.find("r1").expect("must name the rule id");
    let text_idx = reason.find("keep this file clean").expect("must carry the rule's own text as the reason");
    let quote_idx = reason.find("forbidden").expect("must quote the offending fragment");
    assert!(marker_idx < id_idx, "marker must come before the id: {reason}");
    assert!(id_idx < text_idx, "id must come before the rule's own text: {reason}");
    assert!(text_idx < quote_idx, "the rule's own text must come before the quoted fragment: {reason}");
    assert!(
        reason.contains("fence") || reason.contains("jumps"),
        "expected real surrounding context around the fragment, not just the bare literal: {reason}"
    );
}

/// The guard does not block whatever file the caller writes: the matching
/// pipeline of surface 2 (`live::candidates_for` + `rank::select`) puts a rule
/// anchored to NOTES.md in the pool for NOTES.md and leaves it out for OTHER.md.
#[test]
fn a_forbidden_literal_written_to_a_different_file_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let mut db = thor_core::event_store::EventStore::in_memory().unwrap();
    let mut item = item_with_check("r1", "NOTES.md", "forbidden").item;
    // A rule's tooth is named in its own text.
    item.text.push_str(" - never write forbidden into it");
    model::store::declare(&mut db, "s", "l", "a", &item).unwrap();

    let pool_for = |file: &str| {
        let mut input = crate::input::ServeInput::default();
        input.add_file(file);
        let candidates = crate::live::candidates_for(&db, &input).unwrap();
        crate::rank::select(&candidates, &input)
    };
    let content = "this text contains the forbidden word too";

    let other = pool_for("OTHER.md");
    assert!(other.is_empty(), "an unrelated file does not even match the binding: {other:?}");
    let notes = pool_for("NOTES.md");
    assert!(
        find_violation(&notes, "NOTES.md", content, Some(dir.path())).is_some(),
        "control: the anchored file's own pool refuses the same content"
    );
}

// ------------------------------- root- and project-scope-aware reach
//
// A rule scoped to project "The-AI-memory-bible", bound to
// `Target{Path, "README.md"}` with a forbidden-literal check, does not refuse
// an Edit of a cloned foreign repository's own README.md under a scratch
// directory outside the project: `reached_by_path` resolves the anchor against
// the project root instead of comparing a bare suffix. These three tests run
// that shape end to end through `find_violation`; the unit-level rules are in
// the `scoped_target_matches` tests.

/// A foreign clone's own README.md is not blocked, with the forbidden literal
/// genuinely present in the write: the reach is refused, not the content missed.
#[test]
fn find_violation_no_longer_blocks_a_foreign_clones_same_named_file_outside_the_project_root() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("README.md"), "# this project\n").unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("awesome-mcp-servers").join("README.md");

    let mut scoped = item_with_check("readme-rule", "README.md", "MCP server]");
    scoped.item.project = Some("The-AI-memory-bible".to_string());
    let content = "a line naming an [MCP server] right here";

    assert_eq!(
        find_violation(&[scoped], &foreign_file.to_string_lossy(), content, Some(root.path())),
        None,
        "a project-scoped, repo-relative anchor must never reach a file outside its own project root"
    );
}

/// The identical rule still refuses the real file, inside the root it is
/// scoped to: the root narrows the reach, it does not blind the rule to its
/// own project.
#[test]
fn find_violation_still_blocks_the_same_anchor_for_the_real_file_inside_the_root() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("README.md"), "# this project\n").unwrap();

    let mut scoped = item_with_check("readme-rule", "README.md", "MCP server]");
    scoped.item.project = Some("The-AI-memory-bible".to_string());
    let content = "a line naming an [MCP server] right here";
    let real_file = root.path().join("README.md");

    let reason = find_violation(&[scoped], &real_file.to_string_lossy(), content, Some(root.path()))
        .expect("the same rule must still refuse a write to its own project's own file");
    assert!(reason.contains("readme-rule"), "{reason}");
}

/// A global rule's relative anchor keeps its root-blind suffix reach outside
/// the root: there is no root to resolve it against, and a global rule about
/// "README.md" is meant everywhere. Same foreign-clone shape as the
/// project-scoped case above, `item.project` left unset.
#[test]
fn find_violation_still_blocks_a_global_rules_relative_anchor_outside_the_root() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("README.md"), "# this project\n").unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let foreign_file = foreign.path().join("awesome-mcp-servers").join("README.md");

    let global = item_with_check("readme-rule", "README.md", "MCP server]");
    let content = "a line naming an [MCP server] right here";

    let reason = find_violation(&[global], &foreign_file.to_string_lossy(), content, Some(root.path()))
        .expect("a global rule's relative anchor must keep reaching outside the project root");
    assert!(reason.contains("readme-rule"), "{reason}");
}

/// An item with prose describing a rule but no machine-runnable check never
/// blocks, however well its text matches what is written: only a real
/// `Check::Absent` can cause a block.
#[test]
fn an_item_with_prose_but_no_check_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let mut ranked_item = item_with_check("r1", "NOTES.md", "forbidden");
    ranked_item.item.check = None;

    let content = "this text contains the forbidden word";
    assert_eq!(find_violation(&[ranked_item], "NOTES.md", content, Some(dir.path())), None);
}

/// A rule anchored to a file that has since been deleted or renamed never
/// blocks: its currency claim is no longer provable.
#[test]
fn a_rule_whose_anchored_path_no_longer_exists_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    // NOTES.md is deliberately never created.
    let ranked = vec![item_with_check("r1", "NOTES.md", "forbidden")];
    let content = "this text contains the forbidden word";
    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None);
}

/// The other half of the currency requirement: with no root at all to
/// resolve against (the caller could not determine a cwd), currency can
/// never be proven for anything, so nothing can ever block.
#[test]
fn no_resolvable_root_means_currency_can_never_be_proven_so_nothing_blocks() {
    let ranked = vec![item_with_check("r1", "NOTES.md", "forbidden")];
    let content = "this text contains the forbidden word";
    assert_eq!(find_violation(&ranked, "NOTES.md", content, None), None);
}

/// A check of the `Contains` or `PathExists` form is not treated like an
/// `Absent` check: although the literal is present in the proposed content,
/// only the `Absent`/`AbsentAll` forms can cause a block.
#[test]
fn a_check_of_another_form_never_blocks_even_if_it_would_otherwise_match() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let mut ranked_item = item_with_check("r1", "NOTES.md", "forbidden");
    ranked_item.item.check =
        Some(Check::Contains { path: "NOTES.md".to_string(), literal: "forbidden".to_string() });

    let content = "this text contains the forbidden word";
    assert_eq!(find_violation(&[ranked_item], "NOTES.md", content, Some(dir.path())), None);
}

/// Multi-byte safety: the quoted context must never panic by slicing a
/// UTF-8 string on a non-char boundary, and the offending character
/// itself (an em dash - this is the realistic scenario this guard was
/// built for) must still appear in the final message.
#[test]
fn quoting_context_around_a_multi_byte_character_never_panics_on_a_char_boundary() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let ranked = vec![item_with_check("r1", "NOTES.md", "\u{2014}")];
    let content = format!("some notes here {} more notes right after it", '\u{2014}');

    let reason = find_violation(&ranked, "NOTES.md", &content, Some(dir.path())).unwrap();
    assert!(reason.contains('\u{2014}'), "{reason}");
}

// ------------------------------------------------- block, AbsentAll (set form)
//
// The set-form counterpart to the plain-`Absent` block tests above, over
// `item_with_absent_all_check`: a set-carrying rule blocks as soon as ANY
// one of its literals is present, and the reported reason quotes the
// literal that actually matched - never the first one in the list
// regardless of whether that one is the one present. Each test below
// pins one position (first, middle, last) so a naive implementation that
// only ever checked `literals[0]` (or only the last literal - the
// copy-paste mistake `model::check::run`'s own `a_file_containing_the_
// first_literal_fails_for_absent_all` test guards against on the model
// side) would be caught here on the guard side too.

/// A set-carrying rule blocks when the first literal of the list is the one
/// present, and reports that literal.
#[test]
fn a_set_carrying_rule_blocks_on_the_first_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r10", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-one right here";

    let reason = find_violation(&ranked, "STYLE.md", content, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// The middle position: catches an implementation that only ever checks
/// the first or the last literal and skips whatever sits between them.
#[test]
fn a_set_carrying_rule_blocks_on_a_middle_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r11", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-two right here";

    let reason = find_violation(&ranked, "STYLE.md", content, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// A violation in the last position of the list is caught too: the guard
/// loops over every literal, not only the first.
#[test]
fn a_set_carrying_rule_blocks_on_the_last_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r12", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries forbidden-three right here";

    let reason = find_violation(&ranked, "STYLE.md", content, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-three"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
}

/// A set-carrying rule does not block when none of its literals is present:
/// the mirror image of the three tests above.
#[test]
fn a_set_carrying_rule_whose_literals_are_all_absent_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r13", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries none of the forbidden words";

    assert_eq!(find_violation(&ranked, "STYLE.md", content, Some(dir.path())), None);
}

/// The same path and rule do block once a literal is present, so the
/// no-block test above is not vacuous.
#[test]
fn a_set_carrying_rule_blocks_the_same_path_once_one_literal_is_present() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r14", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];

    let clean = "this text carries none of the forbidden words";
    assert_eq!(find_violation(&ranked, "STYLE.md", clean, Some(dir.path())), None);
    let dirty = "this text carries forbidden-two after all";
    assert!(find_violation(&ranked, "STYLE.md", dirty, Some(dir.path())).is_some());
}

// ----------------------------------------------------------- payload

/// A payload missing the field this guard needs (or carrying the wrong type
/// there, or naming a tool this guard has no notion of) allows the call through
/// in silence: no content, no panic.
#[test]
fn an_unparseable_or_missing_payload_allows_silently() {
    let write_missing = serde_json::json!({ "file_path": "a.md" });
    assert_eq!(proposed_content("Write", Some(&write_missing)), None);

    let edit_missing = serde_json::json!({ "file_path": "a.md", "old_string": "x" });
    assert_eq!(proposed_content("Edit", Some(&edit_missing)), None);

    let wrong_type = serde_json::json!({ "content": 42 });
    assert_eq!(proposed_content("Write", Some(&wrong_type)), None);

    assert_eq!(proposed_content("Write", None), None);

    let unrelated_tool = serde_json::json!({ "command": "ls" });
    assert_eq!(proposed_content("Bash", Some(&unrelated_tool)), None);
}

#[test]
fn write_reads_content_and_edit_reads_new_string() {
    let write_input = serde_json::json!({ "file_path": "a.md", "content": "hello" });
    assert_eq!(proposed_content("Write", Some(&write_input)).as_deref(), Some("hello"));

    let edit_input = serde_json::json!({ "file_path": "a.md", "old_string": "x", "new_string": "y" });
    assert_eq!(proposed_content("Edit", Some(&edit_input)).as_deref(), Some("y"));
}

// ------------------------------------------------ content_after_write

/// The "must remain" arm is fed the whole file after the edit, not the
/// replacement fragment: a small edit to a guarded file can still contain the
/// guarded literal, so a two-word comment correction is not refused.
#[test]
fn an_edit_resolves_to_the_whole_file_not_to_its_replacement_fragment() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "fn keep_me() {}\n// a typo here\n").unwrap();
    let input = serde_json::json!({ "old_string": "a typo", "new_string": "the typo" });

    let after = content_after_write("Edit", Some(&input), Some(dir.path()), "a.rs").unwrap();
    assert!(after.contains("keep_me"), "the untouched half of the file must still be there: {after:?}");
    assert!(after.contains("the typo"), "the replacement must have been applied: {after:?}");
    assert!(!after.contains("a typo"));
}

#[test]
fn an_edit_that_really_removes_the_literal_still_shows_it_gone() {
    // The other direction, so the fix cannot be "always allow".
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "fn keep_me() {}\n").unwrap();
    let input = serde_json::json!({ "old_string": "fn keep_me() {}", "new_string": "fn gone() {}" });

    let after = content_after_write("Edit", Some(&input), Some(dir.path()), "a.rs").unwrap();
    assert!(!after.contains("keep_me"));
}

#[test]
fn replace_all_is_honoured_and_a_single_edit_replaces_only_the_first() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "x x x\n").unwrap();

    let one = serde_json::json!({ "old_string": "x", "new_string": "y" });
    assert_eq!(content_after_write("Edit", Some(&one), Some(dir.path()), "a.rs").unwrap(), "y x x\n");

    let all = serde_json::json!({ "old_string": "x", "new_string": "y", "replace_all": true });
    assert_eq!(content_after_write("Edit", Some(&all), Some(dir.path()), "a.rs").unwrap(), "y y y\n");
}

#[test]
fn a_write_carries_the_whole_file_already() {
    let dir = tempfile::tempdir().unwrap();
    let input = serde_json::json!({ "content": "everything" });
    assert_eq!(
        content_after_write("Write", Some(&input), Some(dir.path()), "a.rs").as_deref(),
        Some("everything")
    );
}

/// Every failure is silence, so the caller declines to decide rather
/// than deciding wrongly - the same stance the rest of this module
/// takes. A guard that cannot see what would remain must never claim
/// something is about to disappear.
#[test]
fn anything_it_cannot_resolve_is_none_never_a_guess() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "hello\n").unwrap();
    let ok = serde_json::json!({ "old_string": "hello", "new_string": "bye" });

    // No root to resolve the path against.
    assert_eq!(content_after_write("Edit", Some(&ok), None, "a.rs"), None);
    // A file that is not there.
    assert_eq!(content_after_write("Edit", Some(&ok), Some(dir.path()), "missing.rs"), None);
    // An old_string the file does not contain: the edit would not apply.
    let wont_apply = serde_json::json!({ "old_string": "nowhere", "new_string": "x" });
    assert_eq!(content_after_write("Edit", Some(&wont_apply), Some(dir.path()), "a.rs"), None);
    // A tool this has no notion of, and a payload missing its fields.
    assert_eq!(content_after_write("Bash", Some(&ok), Some(dir.path()), "a.rs"), None);
    let half = serde_json::json!({ "old_string": "hello" });
    assert_eq!(content_after_write("Edit", Some(&half), Some(dir.path()), "a.rs"), None);
    assert_eq!(content_after_write("Edit", None, Some(dir.path()), "a.rs"), None);
}
