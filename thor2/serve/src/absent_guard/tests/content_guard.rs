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

/// The set-form counterpart to `item_with_check` above: a live Rule
/// carrying a `Check::AbsentAll` forbidding every one of `literals`
/// together, anchored to `check_path` via a `Path` target - same shape
/// otherwise, so a test built from this differs from one built from
/// `item_with_check` only in the check it carries.
pub(super) fn item_with_absent_all_check(id: &str, check_path: &str, literals: &[&str]) -> RankedItem {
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
            check: Some(Check::AbsentAll {
                path: check_path.to_string(),
                literals: literals.iter().map(|s| s.to_string()).collect(),
            }),
        },
        via: None,
    }
}

// --------------------------------------------------------------- block

/// Why: An item reaches this pool either because
/// a TARGET matched the file, or because a MOMENT matched - and moments are
/// derived from the path, so a filename carrying the word "prod" is enough
/// (`prod_data` fired 47 times in one session on filenames alone,
/// The check's path was a currency proof only, so a rule whose
/// check named ONE file would refuse a write to any OTHER file that
/// happened to trigger the same moment.
///
/// A moment-only match now has to land inside the file the check itself
/// names. A target-matched item is unaffected: its binding already said
/// this file.
#[test]
fn a_moment_bound_rule_does_not_refuse_a_write_to_a_file_its_check_never_names() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes
").unwrap();
    std::fs::write(dir.path().join("OTHER.md"), "# other
").unwrap();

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

    // THE MIXED-BINDING HOLE, which the first version of this test
    // cemented as intended behaviour. An item can carry a Target binding
    // AND reach this pool through a Moment - because a Dir or Command
    // target, or a Path target naming a DIFFERENT file, cannot match the
    // Path target a file touch builds. Asking "does it carry a target"
    // therefore let exactly those shapes skip the scope check. The question
    // now asked is whether a Path binding actually names THIS file.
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

/// Why: a write containing the forbidden literal
/// into the anchored file goes through unblocked, or blocks with a
/// message that cannot be traced back to which rule fired or where the
/// text actually is.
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

/// Why: the guard blocks whatever file the caller
/// happens to be writing, regardless of which file the rule is actually
/// anchored to - proven here by running the SAME matching pipeline
/// (`live::candidates_for` + `rank::select`) surface 2 itself uses, for
/// a file the item is not bound to at all.
#[test]
fn a_forbidden_literal_written_to_a_different_file_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let mut db = thor_core::event_store::EventStore::in_memory().unwrap();
    let mut item = item_with_check("r1", "NOTES.md", "forbidden").item;
    // A rule's tooth is named in its own text (A4).
    item.text.push_str(" - never write forbidden into it");
    model::store::declare(&mut db, "s", "l", "a", &item).unwrap();

    let mut input = crate::input::ServeInput::default();
    input.add_file("OTHER.md");
    let candidates = crate::live::candidates_for(&db, &input);
    let ranked = crate::rank::select(&candidates, &input);
    assert!(ranked.is_empty(), "fixture sanity: an unrelated file must not even match the binding");

    let content = "this text contains the forbidden word too";
    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None);
}

// ------------------------------- root- and project-scope-aware reach
//
// Why: measured in a real session: a
// Rule scoped to project "The-AI-memory-bible", bound to
// `Target{Path, "README.md"}` with a forbidden-literal check, refused an
// Edit of a cloned FOREIGN repository's own README.md, sitting under a
// scratch directory entirely outside the project. `reached_by_path`
// compared by bare suffix with no notion of a root, so the anchor
// matched every path on the machine ending in "/readme.md". These three
// tests run the exact same shape end to end through `find_violation`,
// never just `scoped_target_matches` in isolation - see that function's
// own test module above for the unit-level rules.

/// The repro itself: the foreign clone's own README.md must no longer be
/// blocked, with the forbidden literal genuinely present in the write -
/// proving the reach is refused, not that the content happened to miss.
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

/// The other half of the same fix: the identical rule still refuses the
/// REAL file, inside the root it is actually scoped to - the fix narrows
/// reach, it does not blind the rule to its own project.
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

/// A GLOBAL rule's relative anchor keeps its old, root-blind suffix
/// reach outside the root - there is no root to resolve it against, and
/// a global rule about "README.md" is meant everywhere, not only inside
/// one checkout. Same foreign-clone shape as the project-scoped case
/// above, `item.project` simply left unset.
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

/// Why: an item with prose describing a rule but no
/// machine-runnable check ever blocks anything, however well its text
/// happens to match what is being written - only a real `Check::Absent`
/// may ever cause a block.
#[test]
fn an_item_with_prose_but_no_check_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("NOTES.md"), "# notes\n").unwrap();
    let mut ranked_item = item_with_check("r1", "NOTES.md", "forbidden");
    ranked_item.item.check = None;

    let content = "this text contains the forbidden word";
    assert_eq!(find_violation(&[ranked_item], "NOTES.md", content, Some(dir.path())), None);
}

/// Why: a rule anchored to a file that has since
/// been deleted or renamed still blocks, on the strength of a currency
/// claim that is no longer provable.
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

/// Why:: a check of the
/// `Contains` or `PathExists` form is silently treated like an `Absent`
/// check and blocks anyway - even though the literal genuinely is
/// present in the proposed content, only the `Absent`/`AbsentAll` forms
/// may ever cause a block; `Contains`/`PathExists` are ignored entirely.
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

/// Why: a set-carrying rule never blocks at all (the
/// set form is silently treated like the four ignored check kinds), or it
/// blocks but reports the wrong literal when the FIRST one in the list is
/// the one actually present.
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

/// Why: a naive implementation that only ever checks
/// the FIRST literal in the list (a copy-paste of the plain `Absent` arm
/// that forgot to loop over the rest) would miss a violation sitting in
/// the last position.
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

/// Why: a set-carrying rule blocks even though NONE
/// of its literals is actually present - the mirror image of the three
/// tests above, proving this never over-fires.
#[test]
fn a_set_carrying_rule_whose_literals_are_all_absent_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let ranked =
        vec![item_with_absent_all_check("r13", "STYLE.md", &["forbidden-one", "forbidden-two", "forbidden-three"])];
    let content = "this text carries none of the forbidden words";

    assert_eq!(find_violation(&ranked, "NOTES.md", content, Some(dir.path())), None);
}

// ----------------------------------------------------------- payload

/// Why: a payload missing the field this guard
/// needs (or carrying the wrong type there, or naming a tool this guard
/// has no notion of) is treated as empty content, or panics, instead of
/// simply allowing the call through in silence.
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

/// Why: the "must remain" arm was fed
/// the replacement fragment, so a small edit to a guarded file could
/// never contain the guarded literal and was always refused. Caught by
/// the guard refusing a two-word comment correction in the very file it
/// guards.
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
