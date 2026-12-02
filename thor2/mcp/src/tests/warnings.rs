use super::*;

fn item_with_contains(path: &str, literal: &str) -> Item {
    let mut item = model::item::Item {
        id: "probe".to_string(),
        kind: model::item::Kind::Rule,
        text: "some rule about this file".to_string(),
        bindings: vec![model::item::Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the file stops saying it".to_string()),
        check: None,
    };
    item.check =
        Some(model::item::Check::Contains { path: path.to_string(), literal: literal.to_string() });
    item
}

/// The measured defect: a check matched a passing remark in a comment
/// while the behaviour it claimed to guard lived in another file, so the
/// rule looked enforced and reached nobody editing the real code.
#[test]
fn a_literal_only_in_a_comment_is_flagged() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "fn real() {}\n// mentions handleCreated in passing\n").unwrap();
    let notes = file_aware_warnings(&item_with_contains("a.rs", "handleCreated"), dir.path());
    assert!(notes.iter().any(|n| n.contains("only inside comments")), "{notes:?}");
}

/// The blind spot that had to be corrected by hand: reading a leading
/// hash as a comment marker turns a Markdown heading and a C `#define`
/// into commentary. That over-reported 28 hollow checks where 6 were
/// real.
#[test]
fn a_markdown_heading_and_a_define_are_content_not_commentary() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# How it works\nplain text\n").unwrap();
    std::fs::write(dir.path().join("pins.h"), "#define PANEL_R0 8\n").unwrap();

    let heading = file_aware_warnings(&item_with_contains("README.md", "# How it works"), dir.path());
    assert!(heading.is_empty(), "a heading is content: {heading:?}");
    let define = file_aware_warnings(&item_with_contains("pins.h", "#define PANEL_R0"), dir.path());
    assert!(define.is_empty(), "a preprocessor directive is code: {define:?}");
}

#[test]
fn a_literal_that_is_everywhere_is_flagged() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.js"), "setTimeout();\n".repeat(30)).unwrap();
    let notes = file_aware_warnings(&item_with_contains("a.js", "setTimeout"), dir.path());
    assert!(notes.iter().any(|n| n.contains("occurs 30 times")), "{notes:?}");
}

#[test]
fn a_file_that_is_not_there_produces_no_note_rather_than_a_guess() {
    let dir = tempfile::tempdir().unwrap();
    assert!(file_aware_warnings(&item_with_contains("gone.rs", "anything"), dir.path()).is_empty());
}

/// A rule with no check whose own falsifier names a real file: the check
/// nearly writes itself, and nobody thought to ask for one.
#[test]
fn a_falsifier_naming_a_real_file_suggests_a_check() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

    let mut item = item_with_contains("x", "y");
    item.check = None;
    item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
    let notes = suggested_check(&item, dir.path());
    assert!(notes.iter().any(|n| n.contains("src/gate.rs")), "{notes:?}");
}

#[test]
fn nothing_is_suggested_when_a_check_is_already_there() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

    let mut item = item_with_contains("src/gate.rs", "fn gate");
    item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
    assert!(suggested_check(&item, dir.path()).is_empty());
}

/// It never guesses: a falsifier naming a file that is not there says
/// nothing at all, because a suggested proof nobody can verify is worse
/// than no suggestion.
#[test]
fn a_falsifier_naming_a_missing_file_suggests_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut item = item_with_contains("x", "y");
    item.check = None;
    item.falsifier = Some("src/never-existed.rs changes".to_string());
    assert!(suggested_check(&item, dir.path()).is_empty());
}

// ------------------------------------------------------- small edits

/// The invariant that makes appending safe, and the reason a warning is
/// never prepended: `apply_captured` decides whether a drained write
/// LANDED by looking at this string's leading "stored "/"revised ". Put a
/// note in front of that and every warned write reads as not-applied, so
/// the queue replays writes that already succeeded.
#[tokio::test]
async fn a_warning_is_appended_and_never_disturbs_the_success_prefix() {
    let srv = server();
    let mut args = base_remember("warned-item");
    // Six characters: past the length the gate refuses outright, still
    // short enough to be the smell `check_warnings` reports. This is the
    // measured example - a check on "INSERT" that matched seven times,
    // including inside "INSERT OR REPLACE". Named in the text (A4).
    args.text = "never write INSERT into a file".to_string();
    args.tags = vec![];
    args.check_kind = Some("forbidden".to_string());
    args.check_literals = vec!["INSERT".to_string()];

    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "the success prefix must survive: {reply}");
    assert!(reply.contains("note:"), "the warning must actually reach the caller: {reply}");
    assert!(!reply.contains("REFUSED"), "a warning must never read as a refusal: {reply}");

    let events = srv.store.lock().unwrap().get_all_events().unwrap();
    assert_eq!(events.len(), 1, "a warned write is still a write: it must have landed");
}

/// A clean item stays clean: its one note is THOR's trial receipt (every
/// Rule/Orientation is tried), and nothing else - no warning,
/// no trailing whitespace, nothing for a reader to wonder about.
#[tokio::test]
async fn a_clean_write_gets_no_note_beyond_its_trial_receipt() {
    let srv = server();
    let mut args = base_remember("clean-item");
    args.severity = Some("house_style".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
    let notes: Vec<&str> = reply.lines().filter(|l| l.contains("note:")).collect();
    assert_eq!(notes.len(), 1, "one note, the trial receipt: {reply}");
    assert!(notes[0].trim_start().starts_with("note: teeth: note - "), "{reply}");
    assert!(!reply.ends_with(' ') && !reply.ends_with('\n'), "{reply:?}");
}

/// A revise that gives `moments` replaces the moments and keeps the targets, an empty list removes that kind, and the reply says
/// which bindings went and which stayed.
#[tokio::test]
async fn a_revise_that_gives_moments_says_which_bindings_it_removed_and_kept() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rebind-1", "ship-it"))).await;
    assert!(reply.starts_with("stored "), "{reply}");
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rebind-1".to_string(),
            moments: Some(vec!["commit".to_string()]),
            because: Some("the rule now fires at the commit moment instead of one command".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised "), "{reply}");
    assert!(reply.contains("bindings: kept [target Command ship-it, always], removed [none], added [moment commit]"), "{reply}");
    // An empty list removes every moment: the reply names what went and what stayed.
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rebind-1".to_string(),
            moments: Some(vec![]),
            because: Some("the rule goes back to the command it was bound to before".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("kept [target Command ship-it, always], removed [moment commit]"), "{reply}");
    // A revise that touches no binding says nothing about them.
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rebind-1".to_string(),
            append: Some("and more".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised ") && !reply.contains("bindings:"), "{reply}");
}

// ----------------------------------------- unreachable command anchors

fn anchor_note(reply: &str) -> Option<&str> {
    reply.lines().find(|l| l.contains("has never fired"))
}

/// R2: a global rule written at a command that is already
/// full in a registered project is stored, never refused, and the reply
/// names the project, the count and the three exits.
#[tokio::test]
async fn a_global_remember_on_a_place_full_in_a_project_says_so_and_still_stores() {
    let srv = server();
    let _alpha = registered_checkout(&srv, "alpha", &[]);
    for i in 0..model::item::MAX_ITEMS {
        let occupant = Item {
            id: format!("alpha-occ-{i}"),
            kind: Kind::Rule,
            text: format!("a distinct occupant number {i} about the fixture host"),
            bindings: vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "ssh fixture-host".to_string() }],
            severity: None,
            project: Some("alpha".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the fixture host is gone".to_string()),
            check: None,
        };
        let body = model::store::canonical_body(&occupant).unwrap();
        srv.store
            .lock()
            .unwrap()
            .append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, &occupant.id, None, &body)
            .unwrap();
    }
    let reply = srv
        .remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("new-global", "ssh fixture-host")))
        .await;
    assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
    let note = reply.lines().find(|l| l.contains("GLOBAL item")).unwrap_or_else(|| panic!("no note: {reply}"));
    assert!(note.contains("project 'alpha' (4 occupant(s))"), "{note}");
    assert!(note.contains("fold") && note.contains("move") && note.contains("retract"), "{note}");

    // Room for it somewhere else: no note.
    let mut other = remembered_on_command("other-global", "ssh other-host");
    other.text = "the other host is a different machine, keep its reports apart".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
    assert!(reply.starts_with("stored ") && !reply.contains("GLOBAL item"), "{reply}");
}

#[tokio::test]
async fn a_rule_bound_only_to_push_or_deploy_is_stored_with_a_note_about_helper_agents() {
    let srv = server();
    let mut args = base_remember("push-only");
    args.always = false;
    args.moments = vec!["push".to_string()];
    args.text = "check the remote and branch before a push lands".to_string();
    args.severity = Some("house_style".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
    assert!(reply.contains("usually reached only inside helper agents"), "{reply}");
    assert!(reply.contains("pin it or bind it to the tool the session calls"), "{reply}");

    // Pinned, or also bound to a moment the session runs: no note.
    let mut pinned = base_remember("push-pinned");
    pinned.moments = vec!["push".to_string()];
    pinned.text = "a different matter about pushes, kept always in view".to_string();
    pinned.severity = Some("house_style".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
    assert!(reply.starts_with("stored ") && !reply.contains("helper agents"), "{reply}");
}

#[tokio::test]
async fn a_bare_tool_name_anchor_is_stored_with_a_note_naming_the_whole_name() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("bare-1", "remember"))).await;
    assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
    let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
    assert!(note.contains("bare tool name") && note.contains("mcp__thor__remember"), "{note}");
    assert!(note.contains("Nothing was refused"), "{note}");
    assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), 1, "the write landed");
}

#[tokio::test]
async fn a_never_reached_non_program_anchor_is_stored_with_a_note() {
    let srv = server();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prose-1", "geankerd feit"))).await;
    assert!(reply.starts_with("stored "), "{reply}");
    let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
    assert!(note.contains("never reached, not a program here"), "{note}");
    assert!(note.contains("if it is a command") && note.contains("owner's prompt contains it"), "the fix and what the anchor does match are named: {note}");
}

#[tokio::test]
async fn anchors_that_can_be_reached_get_no_note() {
    let srv = server();
    for (i, anchor) in ["mcp__thor__remember", "Agent", "Get-Command"].iter().enumerate() {
        let mut args = remembered_on_command(&format!("fine-{i}"), anchor);
        args.text = format!("a different matter entirely, number {i}, about {anchor} calls");
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "{anchor} can be reached: {reply}");
    }
}

#[tokio::test]
async fn an_anchor_that_fired_before_gets_no_note() {
    let srv = server();
    {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            "0de7dc52-1b97-4b66-948f-61e4438043b2",
            "0de7dc52-1b97-4b66-948f-61e4438043b2",
            "hook",
            "2026-09-28T00:00:00Z",
            &["somewhere".to_string()],
            Some("geankerd feit now"),
        );
    }
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("fired-1", "geankerd feit"))).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(anchor_note(&reply).is_none(), "a real call reached it: {reply}");
}

#[tokio::test]
async fn an_anchor_the_owners_prompt_fired_before_gets_no_note() {
    let srv = server();
    {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            "0de7dc52-1b97-4b66-948f-61e4438043b2",
            "0de7dc52-1b97-4b66-948f-61e4438043b2",
            "hook",
            "2026-09-28T00:00:00Z",
            &["somewhere".to_string()],
            Some("(prompt) geankerd feit"),
        );
    }
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prompted-1", "Geankerd Feit"))).await;
    assert!(reply.starts_with("stored "), "{reply}");
    assert!(anchor_note(&reply).is_none(), "the owner's prompt fired it: {reply}");
}

#[tokio::test]
async fn a_revise_is_told_only_about_the_anchors_it_adds() {
    let srv = server();
    let first = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rev-1", "geankerd feit"))).await;
    assert!(anchor_note(&first).is_some(), "{first}");
    // A revise that leaves the anchors alone: no second note about the same anchor.
    let mut same = bare_revise("rev-1");
    same.text = Some("keep the reply very short when this runs".to_string());
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(same)).await;
    assert!(reply.starts_with("revised "), "{reply}");
    assert!(anchor_note(&reply).is_none(), "the anchor was already there: {reply}");
    // A revise that adds a new dead one is told about that one.
    let mut added = bare_revise("rev-1");
    added.targets = Some(vec![
        TargetArg { kind: "command".to_string(), value: "geankerd feit".to_string() },
        TargetArg { kind: "command".to_string(), value: "shelve".to_string() },
    ]);
    let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(added)).await;
    assert!(reply.starts_with("revised "), "{reply}");
    let note = anchor_note(&reply).unwrap_or_else(|| panic!("{reply}"));
    assert!(note.contains("'shelve'") && !note.contains("'geankerd feit'"), "{note}");
}

// --------------------------------------------------------- CHANGE 2 tests
