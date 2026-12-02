use super::*;

/// THE LEAK THIS CLOSES (D1): the reserved names were refused by one
/// binary at a time, so any other caller of this module could write as
/// `eval-machine`. Now every public write function refuses a reserved
/// name passed as a plain string, before anything is read or appended -
/// `declare_scoped` called directly, as any bin would, included - and
/// THOR's own writer, holding a `SystemActor`, still gets through.
#[test]
fn a_reserved_actor_is_refused_at_the_store() {
    for name in RESERVED_ACTORS {
        let mut store = EventStore::in_memory().unwrap();
        let item = sample_with(&format!("fenced-{name}"), "a fixture written under a name only THOR may use");
        let err = declare_scoped(&mut store, "S1", "S1", *name, &item, None, None).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("the actor name {name} is reserved for THOR itself - write without --actor, or with your own name")
        );
        assert!(store.get_all_events().unwrap().is_empty(), "{name}: a refused write must append nothing");
    }

    let mut store = EventStore::in_memory().unwrap();
    let item = sample();
    declare(&mut store, "s", "l", "a", &item).unwrap();
    let before = store.get_all_events().unwrap().len();
    let mut updated = item.clone();
    updated.text = "the config now lives in config/app.toml, read once at startup".to_string();
    let reserved = "eval-machine";
    let other = sample_with("other-id", "an entirely different fixture sentence");
    let refusals: Vec<(&str, Result<Event, WriteError>)> = vec![
        ("declare", declare(&mut store, "s", "l", reserved, &other)),
        ("declare_in", declare_in(&mut store, "s", "l", reserved, &other, None)),
        ("revise", revise(&mut store, "s", "l", reserved, &item, &updated)),
        ("revise_because", revise_because(&mut store, "s", "l", reserved, &item, &updated, &item, None)),
        (
            "revise_because_scoped",
            revise_because_scoped(&mut store, "s", "l", reserved, &item, &updated, &item, None, None),
        ),
        (
            "revise_tried_scoped",
            revise_tried_scoped(&mut store, "s", "l", reserved, &item, &updated, &item, None, None, None, None, None),
        ),
        ("archive", archive(&mut store, "s", "l", reserved, &item.id, "its subject is gone", None)),
        (
            "restore_deliberate_anchor",
            restore_deliberate_anchor(&mut store, "s", "l", reserved, &item.id, Kind::Rule, "config/app.toml"),
        ),
        ("retract", retract(&mut store, "s", "l", reserved, &item.id, "a fixture retraction", None)),
        ("resolve", resolve(&mut store, "s", "l", reserved, &item.id, "x", &[], None)),
    ];
    for (door, result) in refusals {
        let err = result.expect_err(door);
        assert!(err.to_string().contains("is reserved for THOR itself"), "{door}: {err}");
    }
    assert_eq!(store.get_all_events().unwrap().len(), before, "no door may append under a reserved name");

    // THOR's own writer: the same name, carried as a token, is let through.
    revise(&mut store, "s", "l", SystemActor::new(reserved), &item, &updated).expect("a SystemActor writes");
    let head = history(&store, &item.id).unwrap().pop().unwrap();
    assert_eq!(head.actor, reserved);
}

/// THE LEAK THIS CLOSES (D2): a retract through the tool server would
/// tombstone a project's record, and a tombstone can never be revised, so
/// no registration could ever land again. Every event on a reserved id
/// by any other actor - an ordinary name, or THOR's own token under the
/// wrong name - is refused with the sentence that names the one fix.
#[test]
fn a_reserved_id_refuses_every_other_actor() {
    let mut store = EventStore::in_memory().unwrap();
    let record = project_record("demo");

    for actor in [WriteActor::Named("mcp"), WriteActor::System(SystemActor::new("teeth-eval"))] {
        let err = declare(&mut store, "s", "l", actor, &record).unwrap_err().to_string();
        assert!(err.contains("this record is THOR's own registration of a project's working copy"), "{err}");
        assert!(err.contains("--register-root --db"), "the fix names the store to register in: {err}");
    }
    assert!(store.get_all_events().unwrap().is_empty());

    declare_project_record(&mut store, &record, "C:/tmp/demo", "2026-09-28T10:00:00Z", installer()).unwrap();
    let before = store.get_all_events().unwrap().len();
    let mut changed = record.clone();
    changed.tags.push("checkout-root:C:/tmp/copy".to_string());
    let doors: Vec<(&str, Result<Event, WriteError>)> = vec![
        ("revise", revise(&mut store, "mcp", "mcp", "mcp", &record, &changed)),
        ("retract", retract(&mut store, "mcp", "mcp", "mcp", &record.id, "a project record nobody wants", None)),
        ("archive", archive(&mut store, "mcp", "mcp", "mcp", &record.id, "moved", None)),
        ("resolve", resolve(&mut store, "mcp", "mcp", "mcp", &record.id, "x", &[], None)),
        (
            "revise_project_root",
            revise_project_root(&mut store, &record.id, "C:/tmp/copy", "2026-09-28T11:00:00Z", SystemActor::new("retest")),
        ),
    ];
    for (door, result) in doors {
        let err = result.expect_err(door).to_string();
        assert!(err.contains("THOR's own registration"), "{door}: {err}");
    }
    assert_eq!(store.get_all_events().unwrap().len(), before, "no refused door may append");
    assert!(show(&store, &record.id).is_ok(), "the record stays live");
    assert_eq!(registered_root_raw(&store, "demo").unwrap().0, PathBuf::from("C:/tmp/demo"));

    let mut fallback = project_record("gamma");
    fallback.id = project_root_id("gamma");
    assert!(declare(&mut store, "s", "l", "mcp", &fallback).is_err(), "root-by-install is reserved too");

    let mut start = project_record("demo");
    start.id = "evaluation-start-demo-1".to_string();
    start.text = "A fixture evaluation start for demo.".to_string();
    start.tags = Vec::new();
    let err = declare(&mut store, "s", "l", "mcp", &start).unwrap_err().to_string();
    assert!(err.contains("does not begin with 'evaluation-start-'"), "{err}");
    declare(&mut store, "s", "l", SystemActor::new("eval-machine"), &start).expect("eval-machine writes its own start");

    assert_eq!(reserved_id_owner("project-demo-notes"), None);
    assert_eq!(reserved_id_owner("demo-opened-by-install"), None);
    assert_eq!(reserved_id_owner("project-demo-opened-by-install"), Some(INSTALLER_ACTOR));
}

/// Only the installer's own events say where a working copy is. An event
/// by any other actor that carries a `"root"` key - a raw write from
/// before the fence, planted straight into the log - is ignored, before
/// and after a real registration; a record retracted before this build
/// is read from `project_root_id` instead.
#[test]
fn registered_root_raw_ignores_non_installer_events() {
    let mut store = EventStore::in_memory().unwrap();
    let record = project_record("demo");
    declare(&mut store, "install", "install", installer(), &record).unwrap();
    assert_eq!(registered_root_raw(&store, "demo"), None, "a record with no root registers nothing");

    let forged = body_with_root(&canonical_body(&record).unwrap(), "C:/tmp/copy", "2026-09-28T10:00:00Z").unwrap();
    store.append_mutate_checked("mcp", "mcp", "mcp", EventKind::FactRevised, &record.id, None, &forged).unwrap();
    assert_eq!(registered_root_raw(&store, "demo"), None, "a root written by another actor never counts");

    revise_project_root(&mut store, &record.id, "C:/tmp/demo", "2026-09-28T10:05:00Z", installer()).unwrap();
    let (root, seq) = registered_root_raw(&store, "demo").unwrap();
    assert_eq!(root, PathBuf::from("C:/tmp/demo"));

    store.append_mutate_checked("mcp", "mcp", "mcp", EventKind::FactRevised, &record.id, None, &forged).unwrap();
    assert_eq!(
        registered_root_raw(&store, "demo"),
        Some((PathBuf::from("C:/tmp/demo"), seq)),
        "a later forgery moves nothing"
    );
    let regs = root_registrations(&store, "demo");
    assert_eq!(regs.len(), 1);
    assert_eq!(regs[0].at.as_deref(), Some("2026-09-28T10:05:00Z"));

    // Retracted before this build (a raw tombstone, as the tool server could once write).
    let mut old = EventStore::in_memory().unwrap();
    let beta = project_record("beta");
    declare(&mut old, "install", "install", installer(), &beta).unwrap();
    revise_project_root(&mut old, &beta.id, "C:/tmp/beta-old", "2026-09-01T00:00:00Z", installer()).unwrap();
    let tomb = serde_json::json!({ "retracted": beta.id, "reason": "a fixture retraction" }).to_string();
    old.append_mutate_checked("mcp", "mcp", "mcp", EventKind::FactRetracted, &beta.id, None, &tomb).unwrap();
    assert_eq!(registered_root_raw(&old, "beta"), None, "a tombstoned record's own events no longer count");
    let mut fallback = project_record("beta");
    fallback.id = project_root_id("beta");
    declare_project_record(&mut old, &fallback, "C:/tmp/beta", "2026-09-28T10:00:00Z", installer()).unwrap();
    assert_eq!(registered_root_raw(&old, "beta").unwrap().0, PathBuf::from("C:/tmp/beta"));
}

#[test]
fn a_system_actor_carries_only_a_reserved_name() {
    assert!(RESERVED_ACTORS.contains(&TEETH_PROBE_ACTOR));
    assert!(RESERVED_ACTORS.contains(&ASSISTANT_DELIVERY_ACTOR));
    assert_eq!(SystemActor::new(INSTALLER_ACTOR).name(), "installer");
    assert!(std::panic::catch_unwind(|| SystemActor::new("mcp")).is_err(), "an ordinary name is no system actor");
}

#[test]
fn the_register_command_always_names_the_store() {
    let cmd = register_command_for(Some(Path::new("C:/data/thor.db")));
    assert!(cmd.starts_with("install"), "{cmd}");
    assert!(cmd.ends_with("--register-root --db \"C:/data/thor.db\""), "{cmd}");
    assert!(register_command_for(None).contains("--db \""), "even without a path it asks for one");
}

/// The folder of the store module, which holds the write port and its tests.
const STORE_FOLDER: &str = "model/src/store/";

/// The modules allowed to build a `SystemActor` - THOR's own writers:
/// the installer, the teeth trial, the evaluation's session and filing,
/// and the attester - plus the `model/src/store/` folder, which defines it
/// and tests it.
const SYSTEM_ACTOR_MODULES: &[&str] = &[
    "ops/src/install.rs",
    "serve/src/teeth.rs",
    "serve/src/teeth/",
    "serve/src/eval_session.rs",
    "serve/src/eval_filing.rs",
    "serve/src/attest/",
];

/// Whether `rel` is one of `modules`: a file, or a folder written with a trailing slash.
fn in_modules(rel: &str, modules: &[&str]) -> bool {
    modules.iter().any(|m| rel == *m || (m.ends_with('/') && rel.starts_with(m)))
}

/// Every file under `root` that builds a `SystemActor` (or renames the
/// type, which is how a grep would be walked around) outside the allowed
/// modules - test code included: a test has no business holding THOR's
/// own token either, it writes a fixture event raw instead.
fn system_actor_offenders(root: &Path) -> Vec<String> {
    member_files(root)
        .into_iter()
        .filter(|(rel, _)| !in_modules(rel, SYSTEM_ACTOR_MODULES) && !rel.starts_with(STORE_FOLDER))
        .filter(|(_, text)| text.contains("SystemActor::new(") || text.contains("SystemActor as "))
        .map(|(rel, _)| rel)
        .collect()
}

#[test]
fn system_actor_is_built_only_in_the_named_modules() {
    let root = workspace_root();
    assert!(member_files(&root).len() > 50, "the workspace sources must be found under {}", root.display());
    assert_eq!(system_actor_offenders(&root), Vec::<String>::new());

    // Red: the same scan over a fixture tree that builds one where it may not.
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("serve/src/bin")).unwrap();
    std::fs::write(tmp.path().join("serve/src/bin/repair.rs"), "fn f() { let a = SystemActor::new(\"installer\"); }\n")
        .unwrap();
    std::fs::create_dir_all(tmp.path().join("ops/src")).unwrap();
    std::fs::write(tmp.path().join("ops/src/install.rs"), "fn f() { let a = SystemActor::new(\"installer\"); }\n").unwrap();
    std::fs::create_dir_all(tmp.path().join("mcp/src")).unwrap();
    std::fs::write(tmp.path().join("mcp/src/lib.rs"), "use model::store::SystemActor as Token;\n").unwrap();
    assert_eq!(
        system_actor_offenders(tmp.path()),
        vec!["mcp/src/lib.rs".to_string(), "serve/src/bin/repair.rs".to_string()]
    );
}

/// Every production call site of core's raw append functions outside
/// this module, their definitions in `core/src/event_store.rs`, and the
/// hook's own recorders (`serve/src/deliver.rs`). A new call site fails
/// `every_raw_append_call_site_is_listed` until someone has looked at it
/// and added it here, with the reason it may write around the fence.
const REVIEWED_RAW_APPENDS: &[(&str, usize)] = &[
    // Restoring a backup replays its events into an empty store.
    ("core/src/backup.rs", 1),
    // The mark writers: each goes through `fence` before it appends.
    ("serve/src/mark.rs", 2),
    // (`probe-teeth`'s one event in serve/src/bin/serve.rs went with the
    // subcommand: `retest --apply` writes through the fenced
    // `revise_tried_scoped`.)
];

fn raw_append_sites(root: &Path) -> std::collections::BTreeMap<String, usize> {
    let needles = [".append_event(", ".append_resolve(", ".append_resolve_stamped(", ".append_mutate_checked(", ".append_created_unique("];
    let excluded = ["core/src/event_store.rs", "serve/src/deliver.rs"];
    let mut out = std::collections::BTreeMap::new();
    for (rel, text) in member_files(root) {
        if rel.contains("/tests/") || excluded.contains(&rel.as_str()) || rel.starts_with(STORE_FOLDER) {
            continue;
        }
        let production = without_test_modules(&text);
        let count: usize = needles.iter().map(|n| production.matches(n).count()).sum();
        if count > 0 {
            out.insert(rel, count);
        }
    }
    out
}

#[test]
fn every_raw_append_call_site_is_listed() {
    let found = raw_append_sites(&workspace_root());
    let reviewed: std::collections::BTreeMap<String, usize> =
        REVIEWED_RAW_APPENDS.iter().map(|(f, n)| (f.to_string(), *n)).collect();
    assert_eq!(
        found, reviewed,
        "a raw append call site outside model::store changed - review it (it writes around the actor fence) \
         and update REVIEWED_RAW_APPENDS"
    );

    // Red: one planted production call site is found; the same call inside
    // a test module, or in a tests/ file, is not.
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("serve/src")).unwrap();
    std::fs::create_dir_all(tmp.path().join("serve/tests")).unwrap();
    std::fs::write(
        tmp.path().join("serve/src/side_door.rs"),
        "fn f(s: &mut S) {\n    s\n        .append_event(\"s\", \"l\", \"eval-machine\", K, \"x\", None, \"{}\");\n}\n\
         \n#[cfg(test)]\nmod tests {\n    fn t(s: &mut S) {\n        s.append_event();\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(tmp.path().join("serve/tests/fixture.rs"), "fn t(s: &mut S) { s.append_event(); }\n").unwrap();
    std::fs::create_dir_all(tmp.path().join("serve/src/trial")).unwrap();
    std::fs::write(
        tmp.path().join("serve/src/trial/tests.rs"),
        "//! Units.\n\n#![cfg(test)]\n\nfn t(s: &mut S) { s.append_event(); }\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("serve/src/trial/late.rs"),
        "fn f(s: &mut S) { s.append_event(); }\n#![cfg(test)]\n",
    )
    .unwrap();
    let planted = raw_append_sites(tmp.path());
    assert_eq!(
        planted.into_iter().collect::<Vec<_>>(),
        vec![("serve/src/side_door.rs".to_string(), 1), ("serve/src/trial/late.rs".to_string(), 1)],
        "a file that opens with #![cfg(test)] is test code; the attribute further down changes nothing"
    );
}

/// Whether changing `item` with `change` changes its fingerprint.
fn fingerprint_moves(change: impl Fn(&mut Item)) -> bool {
    let base = force_push_rule("fp");
    let mut other = base.clone();
    change(&mut other);
    assert_ne!(base, other, "the change must change the item");
    fingerprint(&base) != fingerprint(&other)
}

#[test]
fn the_fingerprint_changes_with_the_kind() {
    assert!(fingerprint_moves(|i| i.kind = Kind::Orientation));
}

#[test]
fn the_fingerprint_changes_with_the_text() {
    assert!(fingerprint_moves(|i| i.text = "Never run `git push --force` on the main branch.".to_string()));
}

#[test]
fn the_fingerprint_changes_with_the_bindings() {
    assert!(fingerprint_moves(|i| i.bindings.push(Binding::Moment(Action::Push))));
    assert!(fingerprint_moves(|i| {
        i.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git pull".to_string() }]
    }));
}

#[test]
fn the_fingerprint_changes_with_the_check() {
    assert!(fingerprint_moves(|i| i.check = Some(Check::Forbidden { literals: vec!["--mirror".to_string()] })));
    assert!(fingerprint_moves(|i| i.check = None));
}

#[test]
fn the_fingerprint_changes_with_the_project() {
    assert!(fingerprint_moves(|i| i.project = Some("other".to_string())));
    assert!(fingerprint_moves(|i| i.project = None));
}

#[test]
fn the_fingerprint_changes_with_the_severity() {
    assert!(fingerprint_moves(|i| i.severity = Some(Severity::Irreversible)));
}

#[test]
fn the_fingerprint_ignores_the_tags() {
    assert!(!fingerprint_moves(|i| i.tags = vec![TEETH_PROVEN_TAG.to_string(), "no-literal:a fixture reason".to_string()]));
}

#[test]
fn the_fingerprint_ignores_the_falsifier() {
    assert!(!fingerprint_moves(|i| i.falsifier = Some("Another falsifier entirely.".to_string())));
}

#[test]
fn the_fingerprint_ignores_the_expiry() {
    assert!(!fingerprint_moves(|i| i.expires = Some("2030-01-01".to_string())));
}

#[test]
fn the_fingerprint_ignores_the_key() {
    assert!(!fingerprint_moves(|i| i.key = Some("force-push".to_string())));
}

#[test]
fn the_fingerprint_reads_the_project_the_way_a_write_stores_it() {
    let mut global = force_push_rule("fp");
    global.project = None;
    let mut spelled = global.clone();
    spelled.project = Some("global".to_string());
    assert_eq!(fingerprint(&global), fingerprint(&spelled), "'global' is stored as no project at all");
}

#[test]
fn a_trial_record_rides_in_the_event_body_and_reads_back_unchanged() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("splice");
    let trial = sealed(&item, RecordedVerdict::RuleWired);
    let event = declare_tried(&mut store, &item, &trial);
    let canonical = canonical_body(&item).unwrap();
    let record = serde_json::to_string(&trial).unwrap();
    assert_eq!(event.body, format!("{},\"teeth_trial\":{record}}}", &canonical[..canonical.len() - 1]));
    assert!(record.starts_with("{\"v\":1,\"fingerprint\":\""), "the record keeps its field order: {record}");
    assert_eq!(parse_body(&event.body).unwrap(), item, "the item reads exactly as before");
    assert_eq!(show(&store, "splice").unwrap(), item);
    assert_eq!(trial_of(&event), Ok(Some(trial)));

    // Green: an event written without a record carries none.
    let plain = declare(&mut store, "s", "l", "a", &plain_note("no-record")).unwrap();
    assert_eq!(trial_of(&plain), Ok(None));
    assert!(!plain.body.contains("teeth_trial"));
}

#[test]
fn the_trial_record_follows_because_in_the_body() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("ordered");
    declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut updated = item.clone();
    updated.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "-f".to_string()] });
    updated.text = "Never run `git push --force` or `git push -f` on main.".to_string();
    let trial = sealed(&updated, RecordedVerdict::RuleWired);
    let event = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &item,
        &updated,
        &item,
        Some("the short flag does the same"),
        None,
        Some(&trial),
        None,
        None,
    )
    .unwrap();
    let because = event.body.find(",\"because\":").expect("because is on the body");
    let record = event.body.find(",\"teeth_trial\":").expect("the record is on the body");
    assert!(because < record, "because first, then the record: {}", event.body);
    assert!(event.body.ends_with(&format!(",\"teeth_trial\":{}}}", serde_json::to_string(&trial).unwrap())));
    assert_eq!(history(&store, "ordered").unwrap()[1].because.as_deref(), Some("the short flag does the same"));
    assert_eq!(trial_of(&event), Ok(Some(trial)));
    assert_eq!(show(&store, "ordered").unwrap(), updated);
}

/// An older binary reads a body through the very same `parse_body`: a
/// plain `Item` deserialize with no `deny_unknown_fields`, so the extra
/// key is skipped. Proven on the exact bytes a write produces.
#[test]
fn an_old_binary_parse_body_reads_a_body_carrying_teeth_trial_unchanged() {
    let item = force_push_rule("old-reader");
    let body = body_with_trial(&canonical_body(&item).unwrap(), &sealed(&item, RecordedVerdict::RuleWired)).unwrap();
    assert_eq!(parse_body(&body).unwrap(), item);
    let because = body_with_because(&item, "a reason").unwrap();
    let both = body_with_trial(&because, &sealed(&item, RecordedVerdict::Note)).unwrap();
    assert_eq!(parse_body(&both).unwrap(), item);
    assert_eq!(because_reason(&both).as_deref(), Some("a reason"));
}

#[test]
fn a_record_this_build_cannot_read_is_unreadable_never_absent() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("unreadable");
    let canonical = canonical_body(&item).unwrap();
    let open = &canonical[..canonical.len() - 1];
    let newer = store
        .append_event("s", "l", "a", EventKind::FactCreated, "v2", None, &format!("{open},\"teeth_trial\":{{\"v\":2}}}}"))
        .unwrap();
    let err = trial_of(&newer).unwrap_err();
    assert!(err.contains("is version 2, and this THOR reads version 1 only"), "{err}");
    let broken = store
        .append_event(
            "s",
            "l",
            "a",
            EventKind::FactCreated,
            "broken",
            None,
            &format!("{open},\"teeth_trial\":{{\"v\":1,\"fingerprint\":\"x\"}}}}"),
        )
        .unwrap();
    assert!(trial_of(&broken).unwrap_err().contains("does not read"));
    let prose = store.append_event("s", "l", "a", EventKind::FactCreated, "prose", None, "a 1.0 prose body").unwrap();
    assert_eq!(trial_of(&prose), Ok(None));
    assert_eq!(
        current_verdict(&store, "v2"),
        undecided(&format!(
            "its trial record at log seq {} is version 2, and this THOR reads version 1 only",
            newer.seq
        ))
    );
}

#[test]
fn g6_2_a_record_counts_only_while_its_fingerprint_equals_the_heads() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cv");
    declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
    assert_eq!(current_verdict(&store, "cv"), CurrentVerdict::RuleWired);

    // A text change written the way a bin writes it: no trial.
    let mut changed = item.clone();
    changed.text = "Never run `git push --force` on the main branch.".to_string();
    revise(&mut store, "s", "l", "a", &item, &changed).unwrap();
    assert_eq!(current_verdict(&store, "cv"), undecided("its text changed after its last trial"));

    // Back to exactly what was tried: the last trial matches again.
    revise(&mut store, "s", "l", "a", &changed, &item).unwrap();
    assert_eq!(current_verdict(&store, "cv"), CurrentVerdict::RuleWired);
}

#[test]
fn g6_2_a_reason_tag_never_changes_the_verdict() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("tagged");
    declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
    let mut tagged = item.clone();
    tagged.tags = vec![TEETH_PROVEN_TAG.to_string(), "gotcha".to_string()];
    // The store refuses the label outright (K16)...
    let err = revise(&mut store, "s", "l", "a", &item, &tagged).unwrap_err();
    assert!(err.to_string().contains("which only THOR's own trial writes"), "{err}");
    // ...and a label an older binary wrote changes nothing either.
    legacy_revise(&mut store, &tagged);
    assert_eq!(current_verdict(&store, "tagged"), CurrentVerdict::RuleWired, "a proven label is only a label");

    let note = plain_note("tagged-note");
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    let mut reasoned = note.clone();
    reasoned.tags = vec![format!("{NO_LITERAL_REASON_PREFIX}a commit subject leaves no fixed text"), TEETH_WIRED_TAG.to_string()];
    legacy_revise(&mut store, &reasoned);
    assert_eq!(current_verdict(&store, "tagged-note"), CurrentVerdict::Note);

    // Red: the same tags on an item never tried settle nothing.
    let mut store = EventStore::in_memory().unwrap();
    let mut never = force_push_rule("never-tried");
    never.tags = vec![TEETH_PROVEN_TAG.to_string()];
    legacy(&mut store, &never);
    assert_eq!(
        current_verdict(&store, "never-tried"),
        undecided("it has never been tried - there is no trial record on its log")
    );
}

#[test]
fn the_verdict_names_every_field_that_changed_since_the_trial() {
    type Change = Box<dyn Fn(&mut Item)>;
    let cases: Vec<(&str, Change, &str)> = vec![
        ("k", Box::new(|i: &mut Item| i.kind = Kind::Orientation), "its kind changed after its last trial"),
        (
            "b",
            Box::new(|i: &mut Item| i.bindings.push(Binding::Moment(Action::Push))),
            "its anchors changed after its last trial",
        ),
        ("p", Box::new(|i: &mut Item| i.project = Some("other".to_string())), "its project changed after its last trial"),
        (
            "cs",
            Box::new(|i: &mut Item| {
                i.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "main".to_string()] });
                i.severity = Some(Severity::Costly);
            }),
            "its check and severity changed after its last trial",
        ),
    ];
    for (id, change, why) in cases {
        let mut store = EventStore::in_memory().unwrap();
        let item = force_push_rule(id);
        declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
        let mut changed = item.clone();
        change(&mut changed);
        // Raw, as an older binary could have written it: the write gate's
        // own view of the change is not what is under test here.
        let body = canonical_body(&changed).unwrap();
        store.append_mutate_checked("s", "l", "a", EventKind::FactRevised, id, None, &body).unwrap();
        assert_eq!(current_verdict(&store, id), undecided(why), "{id}");
    }
}

#[test]
fn the_last_trial_decides_never_an_older_matching_one() {
    let mut store = EventStore::in_memory().unwrap();
    let first = force_push_rule("last");
    declare_tried(&mut store, &first, &sealed(&first, RecordedVerdict::RuleWired));
    let mut second = first.clone();
    second.text = "Never run `git push --force` on main or release.".to_string();
    let trial = sealed(&second, RecordedVerdict::RuleWired);
    revise_tried_scoped(&mut store, "s", "l", "a", &first, &second, &first, None, None, Some(&trial), None, None).unwrap();
    assert_eq!(current_verdict(&store, "last"), CurrentVerdict::RuleWired);
    // Back to the first text without a trial: the first record matches it,
    // but the LAST trial was of the second text.
    revise(&mut store, "s", "l", "a", &second, &first).unwrap();
    assert_eq!(current_verdict(&store, "last"), undecided("its text changed after its last trial"));
}

#[test]
fn a_proven_verdict_needs_evidence() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("proven");
    let mut fields = trial_fields(&item, RecordedVerdict::RuleProven);
    fields.evidence = vec![TrialEvidence::FieldRefusal { seq: 7 }];
    declare_tried(&mut store, &item, &TrialRecord::seal(fields));
    assert_eq!(current_verdict(&store, "proven"), CurrentVerdict::RuleProven);

    let mut store = EventStore::in_memory().unwrap();
    let bare = force_push_rule("proven-bare");
    declare_tried(&mut store, &bare, &sealed(&bare, RecordedVerdict::RuleProven));
    assert_eq!(current_verdict(&store, "proven-bare"), CurrentVerdict::RuleWired, "no evidence, no proof");
}

#[test]
fn k23_an_a4_failure_keeps_the_verdict_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = force_push_rule("a4");
    item.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "zqxj-never-typed".to_string()] });
    let trial = sealed(&item, RecordedVerdict::RuleWired);
    assert_eq!(trial.fields().a4, vec!["zqxj-never-typed".to_string()]);
    // The gate refuses to write it...
    let err = declare_in_scoped(&mut store, "s", "l", "a", &item, None, None, Some(&trial), None).unwrap_err();
    assert!(err.to_string().contains("not named anywhere in the rule's own text"), "{err}");
    // ...and a record like it on the log (an older write) reads undecided.
    legacy_tried(&mut store, &item, &trial);
    assert_eq!(
        current_verdict(&store, "a4"),
        undecided(
            "A4: 'zqxj-never-typed' is not named in the text - revise the text to name it, or clear the check with a \
             because"
        )
    );
    // Green: the same rule whose text names both.
    let mut named = item.clone();
    named.id = "a4-named".to_string();
    named.text = "Never run `git push --force` on main, and never zqxj-never-typed.".to_string();
    declare_tried(&mut store, &named, &sealed(&named, RecordedVerdict::RuleWired));
    assert_eq!(current_verdict(&store, "a4-named"), CurrentVerdict::RuleWired);
}

#[test]
fn a_record_that_contradicts_its_item_is_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    let checked = force_push_rule("note-with-check");
    declare_tried(&mut store, &checked, &sealed(&checked, RecordedVerdict::Note));
    assert_eq!(
        current_verdict(&store, "note-with-check"),
        undecided("its last trial made it a note, yet it carries a check - a note carries none")
    );
    let bare = plain_note("rule-without-check");
    declare_tried(&mut store, &bare, &sealed(&bare, RecordedVerdict::RuleWired));
    assert_eq!(
        current_verdict(&store, "rule-without-check"),
        undecided("its last trial put it on the rule track, yet it carries no check")
    );
    let mut store = EventStore::in_memory().unwrap();
    let note = plain_note("a-real-note");
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    assert_eq!(current_verdict(&store, "a-real-note"), CurrentVerdict::Note);
}

#[test]
fn no_item_a_retracted_or_diverged_one_and_a_report_are_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(current_verdict(&store, "nothing"), undecided("there is no item 'nothing'"));

    let gone = force_push_rule("gone");
    declare_tried(&mut store, &gone, &sealed(&gone, RecordedVerdict::RuleWired));
    let mut kept = force_push_rule("gone-kept");
    kept.text = "Do not push to main with `--force` ever.".to_string();
    declare_tried(&mut store, &kept, &sealed(&kept, RecordedVerdict::RuleWired));
    retract(&mut store, "s", "l", "a", "gone", "a fixture retraction of the git push rule, kept in 'gone-kept'", None).unwrap();
    assert_eq!(current_verdict(&store, "gone"), undecided("it was retracted"));

    let split = force_push_rule("split");
    declare_tried(&mut store, &split, &sealed(&split, RecordedVerdict::RuleWired));
    let body = canonical_body(&split).unwrap();
    store.append_event("s", "l", "a", EventKind::FactRevised, "split", None, &body).unwrap();
    assert_eq!(current_verdict(&store, "split"), undecided("its log has 2 heads - resolve it first"));

    let mut report = plain_note("a-report");
    report.kind = Kind::Report;
    report.bindings = Vec::new();
    report.tags = vec!["a-report".to_string()];
    declare(&mut store, "s", "l", "a", &report).unwrap();
    assert_eq!(
        current_verdict(&store, "a-report"),
        undecided("a report is never tried - only a rule or an orientation carries a verdict")
    );
}

#[test]
fn r6_2_a_revise_citing_a_head_that_moved_is_refused_and_appends_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cas");
    let first = declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut moved = item.clone();
    moved.text = "Never run `git push --force` on main or release.".to_string();
    revise(&mut store, "s", "l", "a", &item, &moved).unwrap();
    let count = store.get_all_events().unwrap().len();

    let mut tried = moved.clone();
    tried.text = "Never run `git push --force` on any shared branch.".to_string();
    let trial = sealed(&tried, RecordedVerdict::RuleWired);
    let err = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &moved,
        &tried,
        &moved,
        None,
        None,
        Some(&trial),
        Some(&first.this_hash),
        None,
    )
    .unwrap_err();
    assert!(
        matches!(&err, WriteError::Store(e) if e.to_string().contains("parent_rev is not a current head")),
        "{err}"
    );
    assert_eq!(store.get_all_events().unwrap().len(), count, "a refused write appends nothing");
    assert_eq!(show(&store, "cas").unwrap(), moved);
}

#[test]
fn g6_5_a_revise_citing_the_current_head_lands() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cas-ok");
    let head = declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut tried = item.clone();
    tried.text = "Never run `git push --force` on any shared branch.".to_string();
    let trial = sealed(&tried, RecordedVerdict::RuleWired);
    let event = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &item,
        &tried,
        &item,
        None,
        None,
        Some(&trial),
        Some(&head.this_hash),
        None,
    )
    .unwrap();
    assert_eq!(event.parent_rev.as_deref(), Some(head.this_hash.as_str()));
    assert_eq!(show(&store, "cas-ok").unwrap(), tried);
    assert_eq!(current_verdict(&store, "cas-ok"), CurrentVerdict::RuleWired);
}

#[test]
fn the_note_tag_is_a_teeth_tag() {
    assert_eq!(TEETH_NOTE_TAG, "teeth:note");
    assert!(TEETH_NOTE_TAG.starts_with(TEETH_TAG_PREFIX));
}

// ------------------------------------ the record's two fences (X6)

/// The one module allowed to seal a new trial record: THOR's own trial.
const TRIAL_RECORD_BUILDERS: &[&str] = &["serve/src/teeth.rs", "serve/src/teeth/"];

/// `text` with its test modules blanked and its comment lines dropped: a
/// comment builds and reads nothing.
fn production_lines(text: &str) -> Vec<String> {
    without_test_modules(text)
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(str::to_string)
        .collect()
}

/// Whether `line` builds a trial record, or opens a way to: a struct
/// literal, `seal`, a trait impl for the type (a `From`, a `Default`), or
/// a rename the needles would miss.
fn builds_a_trial_record(line: &str) -> bool {
    let t = line.trim_start();
    let declares = t.starts_with("pub struct TrialRecord") || t.starts_with("impl TrialRecord");
    (!declares && line.contains("TrialRecord {"))
        || line.contains("TrialRecord::seal(")
        || line.contains("for TrialRecord")
        || line.contains("TrialRecord as ")
        || line.contains("= TrialRecord")
}

/// Every production file under `root` that builds a trial record outside
/// the allowed module. Test modules and `tests/` files are allowed: a
/// fixture needs a record.
fn trial_record_builders(root: &Path) -> Vec<String> {
    member_files(root)
        .into_iter()
        .filter(|(rel, _)| !rel.contains("/tests/") && !in_modules(rel, TRIAL_RECORD_BUILDERS))
        .filter(|(_, text)| production_lines(text).iter().any(|line| builds_a_trial_record(line)))
        .map(|(rel, _)| rel)
        .collect()
}

/// The functions of every inherent `impl TrialRecord` block under `root`,
/// each as `<file>: <fn>`. A new function there could build a record for
/// anyone, so the list is fixed.
fn trial_record_impl_fns(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in member_files(root) {
        let lines = production_lines(&text);
        let mut inside = false;
        for line in &lines {
            if line.starts_with("impl TrialRecord") {
                inside = true;
                continue;
            }
            if inside && line == "}" {
                inside = false;
            }
            if inside {
                if let Some(rest) = line.trim_start().strip_prefix("pub fn ").or_else(|| line.trim_start().strip_prefix("fn ")) {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    out.push(format!("{rel}: {name}"));
                }
            }
        }
    }
    out
}

#[test]
fn trial_record_is_built_only_in_teeth_rs() {
    let root = workspace_root();
    assert!(member_files(&root).len() > 50, "the workspace sources must be found under {}", root.display());
    assert_eq!(trial_record_builders(&root), Vec::<String>::new());
    assert_eq!(
        trial_record_impl_fns(&root),
        vec![
            "model/src/store/trial.rs: seal".to_string(),
            "model/src/store/trial.rs: fields".to_string(),
            "model/src/store/trial.rs: from_log".to_string(),
        ]
    );

    // Red: every way in, planted in a fixture tree; the allowed places
    // are not named.
    let tmp = tempfile::tempdir().unwrap();
    let plant = |rel: &str, text: &str| {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    plant("mcp/src/lib.rs", "fn f(fields: TrialFields) -> TrialRecord { TrialRecord { fields } }\n");
    plant("serve/src/bin/forge.rs", "fn f(x: TrialFields) { let r = model::store::TrialRecord::seal(x); }\n");
    // A trait impl with a where clause: only the `for TrialRecord` needle
    // sees its first line.
    plant(
        "ops/src/health.rs",
        "impl<T> From<T> for TrialRecord\nwhere\n    T: Into<TrialFields>,\n{\n    fn from(t: T) -> Self { todo!() }\n}\n",
    );
    plant("serve/src/rename.rs", "use model::store::TrialRecord as Box;\n");
    plant("serve/src/teeth.rs", "fn f(x: TrialFields) -> TrialRecord { TrialRecord::seal(x) }\n");
    plant("serve/tests/fixture.rs", "fn f(x: TrialFields) -> TrialRecord { TrialRecord::seal(x) }\n");
    plant(
        "serve/src/fixture_in_a_test_module.rs",
        "fn g() {}\n\n#[cfg(test)]\nmod tests {\n    fn f(x: TrialFields) { let _ = TrialRecord::seal(x); }\n}\n",
    );
    plant("serve/src/commented.rs", "// TrialRecord::seal(fields) is called in teeth.rs only\nfn g() {}\n");
    plant(
        "model/src/store.rs",
        "pub struct TrialRecord {\n    fields: TrialFields,\n}\n\nimpl TrialRecord {\n    pub fn seal(fields: TrialFields) -> Self {\n        Self { fields }\n    }\n\n    pub fn forge(fields: TrialFields) -> Self {\n        Self { fields }\n    }\n}\n",
    );
    assert_eq!(
        trial_record_builders(tmp.path()),
        vec![
            "mcp/src/lib.rs".to_string(),
            "ops/src/health.rs".to_string(),
            "serve/src/bin/forge.rs".to_string(),
            "serve/src/rename.rs".to_string(),
        ]
    );
    assert_eq!(
        trial_record_impl_fns(tmp.path()),
        vec!["model/src/store.rs: seal".to_string(), "model/src/store.rs: forge".to_string()]
    );
}

/// The functions of `model/src/store/trial.rs` allowed to touch the record's
/// key or read one back: its one writer and its one reader.
const TRIAL_RECORD_KEY_FNS: &[&str] = &["fn body_with_trial(", "fn trial_of(", "fn from_log("];

/// `lines` with the body of every function named in `fns` blanked, from
/// its signature to the closing brace at the signature's own indent.
fn without_fns(lines: Vec<String>, fns: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut closing: Option<String> = None;
    for line in lines {
        if let Some(end) = &closing {
            if &line == end {
                closing = None;
            }
            out.push(String::new());
            continue;
        }
        if fns.iter().any(|f| line.contains(f)) {
            let indent: String = line.chars().take_while(|c| *c == ' ').collect();
            closing = Some(format!("{indent}}}"));
            out.push(String::new());
            continue;
        }
        out.push(line);
    }
    out
}

/// Whether `line` reads a trial record back, or the key that holds one.
fn reads_a_trial_record(line: &str) -> bool {
    let names_the_type = line.contains("TrialRecord") || line.contains("TrialFields");
    let deserializes = ["from_str", "from_value", "from_slice", "from_reader", "deserialize"]
        .iter()
        .any(|d| line.contains(d));
    line.contains("teeth_trial") || line.contains("from_log(") || (names_the_type && deserializes)
}

/// Every production file under `root` that reads a trial record or its
/// key anywhere but `trial_of` (and the one writer of the key,
/// `body_with_trial`).
fn trial_record_readers(root: &Path) -> Vec<String> {
    member_files(root)
        .into_iter()
        .filter(|(rel, _)| !rel.contains("/tests/"))
        .filter_map(|(rel, text)| {
            let mut lines = production_lines(&text);
            if rel == "model/src/store/trial.rs" {
                lines = without_fns(lines, TRIAL_RECORD_KEY_FNS);
            }
            lines.iter().any(|line| reads_a_trial_record(line)).then_some(rel)
        })
        .collect()
}

#[test]
fn trial_record_is_deserialized_only_in_trial_of() {
    let root = workspace_root();
    assert!(member_files(&root).len() > 50, "the workspace sources must be found under {}", root.display());
    assert_eq!(trial_record_readers(&root), Vec::<String>::new());
    let store_rs = std::fs::read_to_string(root.join("model/src/store/trial.rs")).unwrap();
    let production = production_lines(&store_rs);
    for f in TRIAL_RECORD_KEY_FNS {
        assert_eq!(production.iter().filter(|l| l.contains(f)).count(), 1, "{f} is defined once in trial.rs");
    }

    // Red: every way in, planted in a fixture tree.
    let tmp = tempfile::tempdir().unwrap();
    let plant = |rel: &str, text: &str| {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    plant("serve/src/lib.rs", "fn f(s: &str) { let _ = serde_json::from_str::<TrialRecord>(s); }\n");
    plant("ops/src/health.rs", "fn f(v: &serde_json::Value) -> bool { v.get(\"teeth_trial\").is_some() }\n");
    plant("mcp/src/lib.rs", "fn f(v: serde_json::Value) { let r: TrialFields = serde_json::from_value(v).unwrap(); }\n");
    plant("serve/src/body.rs", "#[derive(Deserialize)]\nstruct Body {\n    teeth_trial: TrialFields,\n}\n");
    plant("serve/tests/fixture.rs", "fn f(s: &str) { let _ = serde_json::from_str::<TrialFields>(s); }\n");
    plant(
        "model/src/store/trial.rs",
        "fn body_with_trial(body: &str) -> String {\n    format!(\"{body},\\\"teeth_trial\\\":1\")\n}\n\n\
         pub fn trial_of(v: &serde_json::Value) -> Option<TrialRecord> {\n    let raw = v.get(\"teeth_trial\")?;\n    \
         Some(TrialRecord::from_log(TrialFields::deserialize(raw).ok()?))\n}\n\n\
         pub fn side_door(v: &serde_json::Value) -> bool {\n    v.get(\"teeth_trial\").is_some()\n}\n",
    );
    assert_eq!(
        trial_record_readers(tmp.path()),
        vec![
            "mcp/src/lib.rs".to_string(),
            "model/src/store/trial.rs".to_string(),
            "ops/src/health.rs".to_string(),
            "serve/src/body.rs".to_string(),
            "serve/src/lib.rs".to_string(),
        ]
    );
}

/// STRIP-ON-CHANGE: a revise with no trial record that changes one field
/// of the fingerprint drops every `teeth:` label from the new body - one
/// case per field - and one that changes only tags, falsifier, expires or
/// key keeps it.
#[test]
fn a_revise_without_a_record_that_changes_the_fingerprint_drops_every_teeth_label() {
    type Change = Box<dyn Fn(&mut Item)>;
    let changes: Vec<(&str, Change)> = vec![
        ("kind", Box::new(|i: &mut Item| i.kind = Kind::Orientation)),
        ("text", Box::new(|i: &mut Item| i.text = "Never run `git push --force` on main, ever.".to_string())),
        ("bindings", Box::new(|i: &mut Item| i.bindings.push(Binding::Always))),
        ("check", Box::new(|i: &mut Item| i.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "push".to_string()] }))),
        ("project", Box::new(|i: &mut Item| i.project = Some("other".to_string()))),
        ("severity", Box::new(|i: &mut Item| i.severity = Some(Severity::Costly))),
    ];
    for (field, change) in changes {
        let mut store = EventStore::in_memory().unwrap();
        let mut item = force_push_rule(&format!("strip-{field}"));
        item.tags = vec![TEETH_WIRED_TAG.to_string(), "gotcha".to_string()];
        let record = sealed(&item, RecordedVerdict::RuleWired);
        declare_tried(&mut store, &item, &record);
        let mut updated = item.clone();
        change(&mut updated);
        revise(&mut store, "s", "l", "a", &item, &updated).unwrap_or_else(|e| panic!("{field}: {e}"));
        assert_eq!(head_tags(&store, &item.id), vec!["gotcha".to_string()], "{field}: the stale label is gone");
        assert!(matches!(current_verdict(&store, &item.id), CurrentVerdict::Undecided { .. }), "{field}");
    }
    let keeps: Vec<(&str, Change)> = vec![
        ("tags", Box::new(|i: &mut Item| i.tags.push("more".to_string()))),
        ("falsifier", Box::new(|i: &mut Item| i.falsifier = Some("A force push to main turns out harmless, twice.".to_string()))),
        ("key", Box::new(|i: &mut Item| i.key = Some("k".to_string()))),
    ];
    for (field, change) in keeps {
        let mut store = EventStore::in_memory().unwrap();
        let mut item = force_push_rule(&format!("keep-{field}"));
        item.tags = vec![TEETH_WIRED_TAG.to_string()];
        declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
        let mut updated = item.clone();
        change(&mut updated);
        revise(&mut store, "s", "l", "a", &item, &updated).unwrap_or_else(|e| panic!("{field}: {e}"));
        assert!(head_tags(&store, &item.id).contains(&TEETH_WIRED_TAG.to_string()), "{field}: kept");
        assert_eq!(current_verdict(&store, &item.id), CurrentVerdict::RuleWired, "{field}");
    }
}
