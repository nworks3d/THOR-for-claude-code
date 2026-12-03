use super::*;

// ---------------------------------------------- block, command-anchored

/// A live Rule bound to `command_anchor` via a `Command` target, carrying
/// a `Check::Absent` for `check_path` forbidding `literal` - the minimal
/// shape `command_bindings`/`first_command_violation` require. Unlike
/// `item_with_check`/`dir_item_with_check` above, `check_path` is
/// deliberately a DIFFERENT string from `command_anchor`, never one
/// reused twice: a command anchor ("git commit") is not a file path, and
/// this guard's own doc comment makes a point of currency being proved
/// against the check's own path, completely independent of the Command
/// binding's own value - reusing one string for both here would hide
/// that distinction instead of demonstrating it. `check_path` is
/// realistic on purpose: a policy document is what a real commit-message
/// rule's currency would actually hang off.
pub(super) fn command_item_with_check(id: &str, command_anchor: &str, check_path: &str, literal: &str) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep this command's own text clean"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: command_anchor.to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out not to matter")),
            check: Some(Check::Absent { path: check_path.to_string(), literal: literal.to_string() }),
        },
    }
}

/// A command prohibition that names no file at all: the self-contained
/// form, reaching exactly the command its binding names.
pub(super) fn command_item_with_forbidden_check(id: &str, command_anchor: &str, literals: &[&str]) -> LiveItem {
    let mut item = command_item_with_check(id, command_anchor, "unused", "unused");
    item.item.check =
        Some(Check::Forbidden { literals: literals.iter().map(|l| l.to_string()).collect() });
    item
}

/// THE CLASS THIS OPENS. A command prohibition - never run `gh repo edit
/// --visibility public`, never run `thor import` - is not about a file, and
/// the arm must not demand one anyway: `absent_literals` returned nothing
/// for `Forbidden`, so the only way in was an `Absent` check pointed at
/// some file picked to satisfy the currency proof. That is the formality
/// this project's own doctrine warns against, and it kept the entire class
/// out of enforcement.
///
/// A `Forbidden` check names no path, so its reach is its BINDING - the
/// same reasoning the file arm already applies to `Always`. Nothing here
/// needs to prove itself current, because such a rule goes stale only when
/// its owner changes their mind, which is what the falsifier is for.
#[test]
fn a_command_prohibition_needs_no_file_to_prove_itself_by() {
    let dir = tempfile::tempdir().unwrap();
    let items = vec![command_item_with_forbidden_check("no-public", "gh repo edit", &["--visibility public"])];

    let (reason, anchor) =
        find_command_violation(&items, "gh repo edit --visibility public", Some(dir.path()))
            .expect("a self-contained command prohibition must block with no file anywhere");
    assert!(reason.contains("no-public"), "{reason}");
    assert!(reason.contains("--visibility public"), "must quote what matched: {reason}");
    assert_eq!(anchor, "gh repo edit");

    // The same rule, a harmless invocation of the same command: no block.
    assert!(
        find_command_violation(&items, "gh repo edit --description x", Some(dir.path())).is_none(),
        "the anchor alone must never block; the literal has to be there"
    );

    // And a DIFFERENT command carrying the literal is not this rule's
    // business - the binding is what carries the reach.
    assert!(
        find_command_violation(&items, "echo --visibility public", Some(dir.path())).is_none(),
        "a Forbidden check on a Command binding reaches that command and nothing else"
    );
}

/// THE TWO DEFECTS THIS PINS, both found by probing the real gate rather
/// than by reading it. A rule carrying TWO command anchors only ever used
/// the first, so the spelling its owner actually types went unguarded. And
/// the same program run under sudo, by absolute path, or with a.exe
/// suffix read as a different command entirely - which fails in the one
/// direction that matters, since the dangerous form is usually the one
/// typed with a full path.
#[test]
fn a_command_prohibition_survives_sudo_a_full_path_and_an_exe_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let items = vec![command_item_with_forbidden_check("no-reset", "git reset", &["--hard"])];

    for command in [
        "git reset --hard origin/main",
        "sudo git reset --hard origin/main",
        "/usr/bin/git reset --hard origin/main",
        "GIT_DIR=/srv/x git reset --hard origin/main",
    ] {
        assert!(
            find_command_violation(&items, command, Some(dir.path())).is_some(),
            "the same act, differently typed, must still be refused: {command}"
        );
    }

    // A different subcommand of the same program is not this rule.
    assert!(find_command_violation(&items, "sudo git pull --ff-only", Some(dir.path())).is_none());

    // UPDATED ON PURPOSE (the door): the matcher now reads
    // shell quoting (`serve::shell`), so a QUOTED executable path with a
    // space in it is one word, the program is git, and the call is
    // refused like any other spelling of it.
    assert!(
        find_command_violation(&items, r#""C:\Program Files\Git\git.exe" reset --hard x"#, Some(dir.path()))
            .is_some(),
        "a quoted path with a space names one program"
    );
    // An UNQUOTED path with a space is still two words - the shell itself
    // splits it there - so the first word is not the program and the
    // anchor does not reach it.
    assert!(
        find_command_violation(&items, r"C:\Program Files\Git\git.exe reset --hard x", Some(dir.path()))
            .is_none(),
        "an unquoted path with a space is two words to the shell too"
    );
}

/// Every anchor an item declares is considered, not just the first.
#[test]
fn a_second_command_anchor_is_not_silently_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let mut item = command_item_with_forbidden_check("two-spellings", "alpha run", &["--wipe"]);
    item.item.bindings.push(Binding::Target { kind: TargetKind::Command, value: "beta run".to_string() });

    let one = vec![LiveItem { id: item.id.clone(), item: item.item.clone() }];
    let two = vec![LiveItem { id: item.id.clone(), item: item.item.clone() }];
    assert!(find_command_violation(&one, "alpha run --wipe", Some(dir.path())).is_some());
    assert!(
        find_command_violation(&two, "beta run --wipe", Some(dir.path())).is_some(),
        "the SECOND anchor must guard too, or it is protection that is not there"
    );
}

/// The separation that keeps the two arms honest: a command prohibition
/// must never leak into the FILE arm, where its binding means nothing.
#[test]
fn a_command_bound_forbidden_check_never_blocks_a_file_write() {
    let items = vec![command_item_with_forbidden_check("no-public", "gh repo edit", &["--visibility public"])];
    assert!(
        find_forbidden_violation(&items, "a document that mentions --visibility public").is_none(),
        "only an Always binding reaches every file write"
    );
}

/// The set-form counterpart to `command_item_with_check` above, mirroring
/// how `dir_item_with_absent_all_check` mirrors `dir_item_with_check`.
pub(super) fn command_item_with_absent_all_check(
    id: &str,
    command_anchor: &str,
    check_path: &str,
    literals: &[&str],
) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: keep this command's own text clean"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: command_anchor.to_string() }],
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
    }
}

/// Why: a rule anchored to a `Command` target never
/// blocks at all (the anchor shape this guard exists to add), or blocks
/// with a message that cannot be traced back to which rule fired or
/// which literal actually matched.
#[test]
fn a_forbidden_literal_in_a_matching_command_is_blocked_and_names_the_rule_and_quotes_the_literal_that_matched() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let items = vec![command_item_with_check("cmd1", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git commit -m \"a message with a forbidden word in it\"";

    let (reason, anchor) = find_command_violation(&items, command, Some(dir.path())).expect("must block");

    assert!(reason.starts_with("[THOR]"), "{reason}");
    assert!(reason.contains("cmd1"), "must name the rule id: {reason}");
    assert!(reason.contains("keep this command's own text clean"), "must carry the rule's own text: {reason}");
    assert!(reason.contains("forbidden"), "must quote the offending literal: {reason}");
    assert_eq!(anchor, "git commit", "must report the matched item's own anchor, for the caller's marker key");
}

/// Why: the guard blocks whatever command the
/// caller happens to be running, regardless of which command the rule is
/// actually anchored to - the command-guard counterpart to
/// `a_forbidden_literal_written_to_a_different_file_is_not_blocked`
/// above. The literal is present in this command too (as one of its
/// arguments), so this also proves matching gates the block, not merely
/// literal presence.
#[test]
fn the_same_literal_in_a_non_matching_command_is_not_blocked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let items = vec![command_item_with_check("cmd2", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git push origin main -- forbidden";

    assert_eq!(find_command_violation(&items, command, Some(dir.path())), None);
}

/// Why: an item with prose describing a rule but no
/// machine-runnable check ever blocks a command, however well its own
/// anchor matches what is actually running - only a real `Check::Absent`/
/// `Check::AbsentAll` may ever cause a block, mirroring
/// `an_item_with_prose_but_no_check_never_blocks` above for this arm.
#[test]
fn a_command_rule_with_prose_but_no_check_never_blocks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let mut item = command_item_with_check("cmd3", "git commit", "COMMIT-POLICY.md", "forbidden");
    item.item.check = None;
    let command = "git commit -m \"a forbidden word right here\"";

    assert_eq!(find_command_violation(&[item], command, Some(dir.path())), None);
}

/// Why: a rule whose check's own anchored file has
/// since been deleted or renamed still blocks a matching command, on the
/// strength of a currency claim that is no longer provable - mirrors
/// `a_rule_whose_anchored_path_no_longer_exists_never_blocks` above, then
/// proves the "and is recorded" half on top of it, mirroring
/// `a_dir_anchored_rule_whose_directory_no_longer_exists_never_blocks_and_is_recorded_as_stale`.
#[test]
fn a_command_rule_whose_check_cannot_run_never_blocks_and_is_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // COMMIT-POLICY.md is deliberately never created.
    let items = vec![command_item_with_check("cmd4", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git commit -m \"a forbidden word right here\"";

    assert_eq!(find_command_violation(&items, command, Some(dir.path())), None, "must still allow");

    let findings = stale_in_command(&items, command, Some(dir.path()));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].id, "cmd4");
    assert_eq!(findings[0].outcome, StaleOutcome::Failed);
    assert_eq!(findings[0].file, command, "the recorded 'file' field carries the command string for this arm");
    assert!(findings[0].check.contains("must not contain"), "{}", findings[0].check);
}

/// The other half of the currency requirement: with no root at all to
/// resolve against, currency can never be proven for anything, so
/// nothing can ever block - mirrors
/// `no_resolvable_root_means_currency_can_never_be_proven_so_nothing_blocks`
/// above.
#[test]
fn no_resolvable_root_means_the_command_guard_never_blocks_either() {
    let items = vec![command_item_with_check("cmd5", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git commit -m \"a forbidden word right here\"";
    assert_eq!(find_command_violation(&items, command, None), None);
}

/// Why:: a check of the
/// `Contains`/`PathExists` form is silently treated like an `Absent`
/// check and blocks anyway - mirrors
/// `a_check_of_another_form_never_blocks_even_if_it_would_otherwise_match`
/// above for this arm.
#[test]
fn a_check_of_another_form_never_blocks_a_command_even_if_it_would_otherwise_match() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let mut item = command_item_with_check("cmd6", "git commit", "COMMIT-POLICY.md", "forbidden");
    item.item.check =
        Some(Check::Contains { path: "COMMIT-POLICY.md".to_string(), literal: "forbidden".to_string() });
    let command = "git commit -m \"a forbidden word right here\"";

    assert_eq!(find_command_violation(&[item], command, Some(dir.path())), None);
}

/// Defense in depth, mirroring
/// `a_kind_that_can_never_fire_never_blocks_even_with_a_matching_dir_binding_and_check`:
/// a kind that can never fire must never block here either, even with an
/// otherwise-matching `Command` binding and check - constructed directly,
/// as if the write gate had never run, because this function's own
/// candidate pool does not go through `rank::select`'s own `eligible`
/// filter to get this for free.
#[test]
fn a_kind_that_can_never_fire_never_blocks_even_with_a_matching_command_binding_and_check() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let mut item = command_item_with_check("cmd7", "git commit", "COMMIT-POLICY.md", "forbidden");
    item.item.kind = Kind::Lookup;
    item.item.key = Some("cmd7".to_string());
    let command = "git commit -m \"a forbidden word right here\"";

    assert_eq!(find_command_violation(&[item], command, Some(dir.path())), None);
}

/// A rule whose currency HOLDS (and therefore blocks) must never also
/// show up in the staleness sidecar - mirrors
/// `a_holding_content_check_that_blocks_is_not_recorded_as_stale` above.
#[test]
fn a_holding_command_check_that_blocks_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("COMMIT-POLICY.md"), "# commit policy\n").unwrap();
    let items = vec![command_item_with_check("cmd9", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git commit -m \"a forbidden word right here\"";

    assert!(find_command_violation(&items, command, Some(dir.path())).is_some(), "sanity: must block");
    assert!(stale_in_command(&items, command, Some(dir.path())).is_empty());
}

/// Why: a rule whose `Command` anchor does not even
/// match the command actually being run still ends up in the staleness
/// sidecar - mirrors
/// `a_dir_anchored_rule_that_does_not_contain_the_file_is_not_recorded_as_stale`:
/// matching must be checked BEFORE currency, so an unrelated command
/// never even reaches the (also-failing) currency check.
#[test]
fn a_command_rule_that_does_not_match_the_command_is_not_recorded_as_stale() {
    let dir = tempfile::tempdir().unwrap();
    // COMMIT-POLICY.md deliberately never created either, so its
    // currency proof would fail too - but matching must be checked
    // FIRST, so an unrelated command must never even reach that check.
    let items = vec![command_item_with_check("cmd15", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let command = "git push origin main";

    assert!(stale_in_command(&items, command, Some(dir.path())).is_empty());
}

// ------------------------------------------- command-anchor matching
//
// Direct, pure-function-level tests of `command_anchor_names` - the
// precision the CONTENT guard's other two arms get for free from
// filesystem containment/full-path equality, but a command has neither,
// so this comparison earns its own focused tests, mirroring how
// `rank/tests/ranking.rs`'s own `target_matches_is_the_only_definition_used_here` tests
// `target_matches` directly, alongside `select`'s own higher-level tests.
// The reach is now per segment (`serve::shell`), so each "prefix" below is
// a prefix of one simple command of the call; `serve/src/shell/tests/compound.rs`
// holds the compound shapes.

/// The realistic case, at realistic length: a heredoc-wrapped commit
/// message (the exact shape this workspace's own commit instructions
/// use) still matches a plain "git commit" anchor, because matching is a
/// PREFIX of the command's own words, never an exact whole-string
/// comparison.
#[test]
fn an_anchor_matches_a_long_heredoc_wrapped_commit_command() {
    let command = "git commit -m \"$(cat <<'EOF'\nSubject line with a forbidden word\n\nEOF\n)\"";
    assert!(command_anchor_names("git commit", command));
}

#[test]
fn an_anchor_matches_every_flag_variant_of_its_own_subcommand() {
    assert!(command_anchor_names("git commit", "git commit -m \"fine\""));
    assert!(command_anchor_names("git commit", "git commit --amend"));
    assert!(command_anchor_names("git commit", "git commit"));
}

/// Why: - the task's own worked concern: an anchor of
/// "git commit" also fires on a DIFFERENT git subcommand, so a rule about
/// committing fires on every git command.
#[test]
fn an_anchor_does_not_match_a_different_git_subcommand() {
    assert!(!command_anchor_names("git commit", "git push origin main"));
    assert!(!command_anchor_names("git commit", "git status"));
}

/// Why: a plain substring test
/// (`command.contains(anchor)`) would wrongly treat "git commit-graph
/// verify" as a match for the anchor "git commit" - `commit-graph` is one
/// whole word, never the word `commit` followed by more text.
#[test]
fn an_anchor_does_not_match_a_lookalike_subcommand_sharing_a_text_prefix() {
    assert!(!command_anchor_names("git commit", "git commit-graph verify"));
}

/// Why: - the guard's own worst false-positive shape
/// (see this module's own top-of-file doc comment, "THE COMMAND guard",
/// and this crate's task report for the full reasoning): a command that
/// merely MENTIONS a subcommand (inside an echo, a comment, a search
/// pattern) must never match, only a command that actually RUNS it -
/// matching is a PREFIX of the command's own words, never "the anchor's
/// words appear anywhere in the command".
#[test]
fn an_anchor_does_not_match_when_its_words_appear_later_in_the_command_not_as_a_prefix() {
    assert!(!command_anchor_names("git commit", "echo remember to git commit later"));
}

#[test]
fn command_anchor_matching_is_case_insensitive() {
    assert!(command_anchor_names("git commit", "GIT COMMIT -m \"fine\""));
    assert!(command_anchor_names("GIT COMMIT", "git commit -m \"fine\""));
}

#[test]
fn an_empty_anchor_never_matches_any_command() {
    assert!(!command_anchor_names("", "git commit -m \"fine\""));
    assert!(!command_anchor_names("", ""));
}

/// THE DOOR: the anchor reaches ANY segment of the call,
/// not only the head of the line - and the staleness sidecar reads the
/// same reach.
#[test]
fn an_anchor_reaches_a_segment_after_a_cd_a_pipe_or_a_wrapper() {
    assert!(command_anchor_names("git commit", "cd repo && git commit -m \"fine\""));
    assert!(command_anchor_names("git commit", "git add -A; git commit -m \"fine\""));
    assert!(command_anchor_names("git commit", "bash -lc 'git commit -m fine'"));
    assert!(!command_anchor_names("git commit", "cd repo && git status"));

    let dir = tempfile::tempdir().unwrap();
    let items = vec![command_item_with_check("cmd16", "git commit", "COMMIT-POLICY.md", "forbidden")];
    let findings = stale_in_command(&items, "cd repo && git commit -m x", Some(dir.path()));
    assert_eq!(findings.len(), 1, "a compound call reaching the anchor is looked at for staleness too");
    assert!(stale_in_command(&items, "cd repo && git push", Some(dir.path())).is_empty());
}

#[test]
fn a_command_shorter_than_the_anchor_never_matches() {
    assert!(!command_anchor_names("git commit", "git"));
    assert!(!command_anchor_names("git commit", ""));
}

// ---------------------------- block, AbsentAll (set form), command-anchored

/// Why: a set-carrying command-anchored rule never
/// blocks at all, or blocks but reports the wrong literal when the FIRST
/// one in the list is the one actually present.
#[test]
fn a_command_anchored_set_carrying_rule_blocks_on_the_first_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let items = vec![command_item_with_absent_all_check(
        "cmd10",
        "git commit",
        "STYLE.md",
        &["forbidden-one", "forbidden-two", "forbidden-three"],
    )];
    let command = "git commit -m \"carries forbidden-one right here\"";

    let (reason, _anchor) = find_command_violation(&items, command, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// The middle position: catches an implementation that only ever checks
/// the first or the last literal.
#[test]
fn a_command_anchored_set_carrying_rule_blocks_on_a_middle_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let items = vec![command_item_with_absent_all_check(
        "cmd11",
        "git commit",
        "STYLE.md",
        &["forbidden-one", "forbidden-two", "forbidden-three"],
    )];
    let command = "git commit -m \"carries forbidden-two right here\"";

    let (reason, _anchor) = find_command_violation(&items, command, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-two"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-three"), "{reason}");
}

/// Why: a naive implementation that only ever checks
/// the FIRST literal would miss a violation sitting in the last position.
#[test]
fn a_command_anchored_set_carrying_rule_blocks_on_the_last_literal_and_quotes_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let items = vec![command_item_with_absent_all_check(
        "cmd12",
        "git commit",
        "STYLE.md",
        &["forbidden-one", "forbidden-two", "forbidden-three"],
    )];
    let command = "git commit -m \"carries forbidden-three right here\"";

    let (reason, _anchor) = find_command_violation(&items, command, Some(dir.path())).expect("must block");
    assert!(reason.contains("forbidden-three"), "{reason}");
    assert!(!reason.contains("forbidden-one"), "{reason}");
    assert!(!reason.contains("forbidden-two"), "{reason}");
}

/// Why: a set-carrying command-anchored rule blocks
/// even though NONE of its literals is actually present.
#[test]
fn a_command_anchored_set_carrying_rule_whose_literals_are_all_absent_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("STYLE.md"), b"# style\n").unwrap();
    let items = vec![command_item_with_absent_all_check(
        "cmd13",
        "git commit",
        "STYLE.md",
        &["forbidden-one", "forbidden-two"],
    )];
    let command = "git commit -m \"carries none of the forbidden words\"";

    assert_eq!(find_command_violation(&items, command, Some(dir.path())), None);
}

// ----------------------------------------------------- command payload

/// Why: a tool call that never carried a "command"
/// field at all (a Write, an Edit, any other ordinary tool) is treated as
/// an empty command, or panics, instead of simply leaving the command
/// guard with nothing to do - mirrors
/// `an_unparseable_or_missing_payload_allows_silently` above for the
/// content guard's own payload reading.
#[test]
fn a_tool_call_that_is_not_a_command_is_unaffected() {
    let write_input = serde_json::json!({ "file_path": "a.md", "content": "no command here" });
    assert_eq!(proposed_command(Some(&write_input)), None);

    assert_eq!(proposed_command(None), None);

    let wrong_type = serde_json::json!({ "command": 42 });
    assert_eq!(proposed_command(Some(&wrong_type)), None);
}

#[test]
fn a_bash_style_payload_carries_its_command_through() {
    let bash_input = serde_json::json!({ "command": "git commit -m \"fine\"", "description": "commit" });
    assert_eq!(proposed_command(Some(&bash_input)), Some("git commit -m \"fine\""));
}
