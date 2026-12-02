use super::*;

// ------------------------------------------------------------- wal_line
//
// Why: measured directly: thor.db sat at 75 MB while
// thor.db-wal sat at 3.4 GB, after weeks of a repair storm nobody could
// see - store_line reads the store, never the WAL sidecar beside it.
// `File::set_len` builds the oversized fixture without actually writing
// the bytes (a sparse file), so these stay fast.

fn write_sized(path: &Path, bytes: u64) {
    let file = std::fs::File::create(path).unwrap();
    file.set_len(bytes).unwrap();
}

#[test]
fn a_small_wal_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    write_sized(&db, 1024);
    write_sized(&wal_sidecar_path(&db), 1024);
    assert_eq!(wal_line(&db), None, "an ordinary WAL that grows and shrinks by design must never nag");
}

#[test]
fn a_wal_bigger_than_the_store_but_under_the_64mb_floor_is_still_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    write_sized(&db, 100);
    write_sized(&wal_sidecar_path(&db), 10 * 1024 * 1024);
    assert_eq!(
        wal_line(&db),
        None,
        "a fresh small store must never nag, even when its WAL is already bigger than it"
    );
}

#[test]
fn a_wal_past_both_the_store_size_and_the_floor_reports_in_mb() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    write_sized(&db, 5 * 1024 * 1024);
    write_sized(&wal_sidecar_path(&db), 70 * 1024 * 1024);
    let line = wal_line(&db).expect("a WAL bigger than the store and past 64 MB must report");
    assert!(line.starts_with("wal:"), "{line}");
    assert!(line.contains("70.0 MB"), "{line}");
    assert!(line.contains("5.0 MB"), "{line}");
    assert!(line.contains("checkpoint"), "must say what a grown WAL means: {line}");
}

#[test]
fn a_missing_wal_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    write_sized(&db, 1024);
    assert_eq!(wal_line(&db), None, "no -wal file at all is not a finding");
}

/// Why: found by a black-box verification: `report`
/// must measure the `-wal` file before `store_line` had already
/// opened and closed the report's own connection to the store, and on a
/// single-session store - exactly what a new user has on their very
/// first `doctor` run - that connection closing is enough for SQLite to
/// reclaim or discard the `-wal` file. Measured directly: a 500 MB
/// `-wal` beside a copy of the store produced no wal line at all, and
/// the file was gone afterwards. This reproduces the same shape through
/// `report` itself (not `wal_line` directly, which never opened a
/// connection and so never showed the defect) to prove the fix holds at
/// the level where the bug actually lived.
#[test]
fn report_still_sees_a_grown_wal_after_its_own_connection_has_come_and_gone() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        EventStore::new(&db).unwrap();
    }
    write_sized(&wal_sidecar_path(&db), 500 * 1024 * 1024);
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(
        lines.iter().any(|l| l.starts_with("wal:")),
        "a 500 MB WAL must still be reported even though report() itself opens and closes a \
             connection to the store before this line is produced: {lines:#?}"
    );
}

/// The companion case: pre-measuring the WAL up front must not turn an
/// ordinary, harmless WAL into a false alarm - the size that gets stashed
/// before `store_line` runs still has to clear the same floor and ratio
/// checks as before.
#[test]
fn report_stays_silent_about_an_ordinary_small_wal() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    {
        EventStore::new(&db).unwrap();
    }
    write_sized(&wal_sidecar_path(&db), 1024);
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(!lines.iter().any(|l| l.starts_with("wal:")), "an ordinary small WAL must never nag: {lines:#?}");
}

// ------------------------------------------------- dead_moment_bindings_line
//
// THE SILENCE THIS SURFACES: `model::gate::declare`'s ground 25 refuses
// a NEW binding to `Action::Answer`/`Action::ClaimDone` (nothing in
// `serve` fires either - `intent::from_draft` is their only producer and
// has no caller outside its own tests), but that gate protects only new
// writes. A real store can still hold an item written before ground 25
// existed, and `legacy_declare` (this module's own escape hatch, see its
// doc comment) is how these fixtures get built without the gate
// refusing the very shape they exist to reproduce.

fn dead_moment_only(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "always open a reply with a plain-language summary".to_string(),
        bindings: vec![Binding::Moment(intent::Action::Answer)],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a reply opens with nothing of the sort and turns out fine anyway".to_string()),
        check: None,
    }
}

#[test]
fn dead_moment_bindings_line_is_none_on_a_store_with_nothing_dead() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    store::declare(&mut store, "s", "l", "a", &rule("live-one")).unwrap();

    let line = dead_moment_bindings_line(&db);
    assert!(line.contains("none"), "{line}");
}

#[test]
fn dead_moment_bindings_line_names_an_item_bound_only_to_a_dead_moment() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    legacy_declare(&mut store, &dead_moment_only("stuck-on-answer"));

    let line = dead_moment_bindings_line(&db);
    assert!(line.contains("1 live item"), "{line}");
    assert!(line.contains("stuck-on-answer"), "{line}");
    assert!(line.contains("revise"), "must say what to do about it: {line}");
}

/// THE "ONLY" IN THE SPEC. A dead moment sitting ALONGSIDE a binding
/// that really can fire is not this line's business - the item is not
/// silent, it just has one useless way in among others.
#[test]
fn dead_moment_bindings_line_ignores_an_item_with_a_live_binding_alongside_the_dead_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let mut mixed = dead_moment_only("mixed-bindings");
    mixed.bindings = vec![Binding::Moment(intent::Action::Answer), Binding::Always];
    legacy_declare(&mut store, &mixed);

    let line = dead_moment_bindings_line(&db);
    assert!(line.contains("none"), "a mixed binding still has a way to fire: {line}");
}

#[test]
fn dead_moment_bindings_line_caps_names_at_ten_and_says_how_many_more() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    // Zero-padded so id order (lexicographic - `live_items` is id-ordered,
    // never insertion order) is also numeric order: "dead-10" would
    // otherwise sort before "dead-2" and break the cap assertion below.
    for i in 0..12 {
        legacy_declare(&mut store, &dead_moment_only(&format!("dead-{i:02}")));
    }

    let line = dead_moment_bindings_line(&db);
    assert!(line.contains("12 live item"), "{line}");
    for i in 0..10 {
        assert!(line.contains(&format!("dead-{i:02}")), "the whole batch is named: {line}");
    }
    assert!(!line.contains("dead-10"), "and it stops at the cap: {line}");
    assert!(!line.contains("dead-11"), "{line}");
    assert!(line.contains("2 more"), "silence about the rest would read as done: {line}");
}

/// The two other ways a stored item never fires, counted instead of hidden
/// behind "none": no binding at all (an Orientation stored before ground 1
/// covered it), and a costly rule bound only to a project name.
#[test]
fn dead_moment_bindings_line_counts_unbound_and_project_only_items_instead_of_saying_none() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    let mut unbound = rule("orientation-with-no-binding");
    unbound.kind = Kind::Orientation;
    unbound.bindings = vec![];
    legacy_declare(&mut store, &unbound);
    let mut weighted = rule("costly-but-project-only");
    weighted.severity = Some(model::item::Severity::Costly);
    weighted.bindings = vec![Binding::Target { kind: TargetKind::Project, value: "acme".to_string() }];
    legacy_declare(&mut store, &weighted);
    let mut light = rule("light-and-project-only");
    light.bindings = weighted.bindings.clone();
    legacy_declare(&mut store, &light);

    let line = dead_moment_bindings_line(&db);
    assert!(!line.contains("none"), "{line}");
    assert!(line.contains("no binding: 1 live item"), "{line}");
    assert!(line.contains("orientation-with-no-binding"), "{line}");
    assert!(line.contains("project-only: 1 live item"), "{line}");
    assert!(line.contains("costly-but-project-only"), "{line}");
    assert!(!line.contains("light-and-project-only"), "a light note is allowed to fire on the typed word: {line}");
}

/// A real token already in a note is counted, named by id and shape and
/// never by value, with the plain statement that history cannot be cleaned.
/// Silent when there is none.
#[test]
fn secrets_in_notes_line_names_the_note_and_the_shape_and_is_silent_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    legacy_declare(&mut store, &rule("clean-note"));
    assert_eq!(secrets_in_notes_line(&db), None);

    let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
    let mut leaky = rule("leaky-note");
    leaky.text = format!("log in with {token}");
    legacy_declare(&mut store, &leaky);
    let line = secrets_in_notes_line(&db).expect("one note carries a token");
    assert!(line.contains("1 live note"), "{line}");
    assert!(line.contains("leaky-note") && line.contains("GitHub token"), "{line}");
    assert!(line.contains("cannot be cleaned") && line.contains("ROTATE"), "{line}");
    assert!(!line.contains(&token), "{line}");
}

// ------------------------------------------------ command_anchors_never_fired_line

/// A rule bound only to the given command anchors (and `Always` too when
/// `also_always`), written straight to the log.
fn bound_to_commands(store: &mut EventStore, id: &str, anchors: &[&str], also_always: bool) {
    let mut item = rule(id);
    item.bindings = anchors
        .iter()
        .map(|a| Binding::Target { kind: TargetKind::Command, value: (*a).to_string() })
        .collect();
    if also_always {
        item.bindings.push(Binding::Always);
    }
    legacy_declare(store, &item);
}

#[test]
fn command_anchors_never_fired_line_names_each_class_and_leaves_the_reachable_ones_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    // A real program in the folder doctor treats as THOR's own bin.
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = if cfg!(windows) { "fixtureprog.exe" } else { "fixtureprog" };
    let file = bin.join(program);
    std::fs::write(&file, b"x").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The dead ones.
    bound_to_commands(&mut store, "dead-bare-tool", &["remember"], false);
    bound_to_commands(&mut store, "dead-prose", &["geankerd feit"], false);
    bound_to_commands(&mut store, "dead-flag", &["--force"], false);
    bound_to_commands(&mut store, "dead-but-pinned", &["shelve"], true);
    // The reachable ones.
    bound_to_commands(&mut store, "ok-whole-tool-name", &["mcp__thor__remember"], false);
    bound_to_commands(&mut store, "ok-tool", &["Agent"], false);
    bound_to_commands(&mut store, "ok-cmdlet", &["Get-Command"], false);
    bound_to_commands(&mut store, "ok-program", &["fixtureprog run"], false);
    bound_to_commands(&mut store, "ok-one-live-anchor", &["remember", "fixtureprog"], false);
    // One that fired before: a real call reached it.
    bound_to_commands(&mut store, "ok-fired", &["sentence that ran"], false);
    bound_to_commands(&mut store, "ok-prompted", &["keyword the owner types"], false);
    serve::deliver::record_delivery_with_trigger(
        &mut store,
        "0de7dc52-1b97-4b66-948f-61e4438043b2",
        "0de7dc52-1b97-4b66-948f-61e4438043b2",
        "hook",
        "2026-09-28T00:00:00Z",
        &["ok-prompted".to_string()],
        Some("(prompt) keyword the owner types"),
    );
    serve::deliver::record_delivery_with_trigger(
        &mut store,
        "0de7dc52-1b97-4b66-948f-61e4438043b2",
        "0de7dc52-1b97-4b66-948f-61e4438043b2",
        "hook",
        "2026-09-28T00:00:00Z",
        &["ok-fired".to_string()],
        Some("sentence that ran today"),
    );

    let line = command_anchors_never_fired_line(&db, true);
    assert!(line.starts_with("command anchors never fired: 4 of 11 live item(s)"), "{line}");
    assert!(line.contains("3 of these have no other binding"), "the pinned one still fires: {line}");
    for id in ["dead-bare-tool", "dead-prose", "dead-flag", "dead-but-pinned"] {
        assert!(line.contains(&format!("command anchor never fired: {id}")), "{id} is named: {line}");
    }
    for id in ["ok-whole-tool-name", "ok-tool", "ok-cmdlet", "ok-program", "ok-one-live-anchor", "ok-fired", "ok-prompted"] {
        assert!(!line.contains(&format!("anchor: {id}")), "{id} can be reached: {line}");
    }
    assert!(line.contains("bare tool name") && line.contains("mcp__thor__remember"), "{line}");
    assert!(line.contains("never reached, not a program here"), "{line}");
    assert!(line.contains("starts with a flag"), "{line}");
    assert!(line.contains("(the item has another binding)"), "{line}");
}

#[test]
fn command_anchors_never_fired_line_is_none_when_every_anchor_can_fire_and_caps_its_names() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    bound_to_commands(&mut store, "fine", &["Agent"], false);
    let line = command_anchors_never_fired_line(&db, false);
    assert!(line.starts_with("command anchors never fired: none"), "{line}");

    for i in 0..22 {
        bound_to_commands(&mut store, &format!("dead-{i:02}"), &[&format!("nonsense word {i}")], false);
    }
    let capped = command_anchors_never_fired_line(&db, false);
    assert!(capped.contains("22 of 23 live item(s)"), "{capped}");
    assert_eq!(capped.matches("command anchor never fired: dead-").count(), 20, "{capped}");
    assert!(capped.contains("and 2 more, not named here (use --full)"), "{capped}");
    let all = command_anchors_never_fired_line(&db, true);
    assert_eq!(all.matches("command anchor never fired: dead-").count(), 22, "{all}");
}
