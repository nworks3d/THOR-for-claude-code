use super::*;

/// THE LEAK THIS CLOSES: the reserved names were refused by one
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

/// THE LEAK THIS CLOSES: a retract through the tool server would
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
    "serve/src/eval_session/start.rs",
    "serve/src/eval_session/tests.rs",
    "serve/src/eval_filing/fixture.rs",
    "serve/src/eval_filing/records.rs",
    "serve/src/eval_filing/validate.rs",
    "serve/src/attest/",
];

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
    let files = member_files(&root);
    for member in WORKSPACE_MEMBERS {
        let prefix = format!("{member}/");
        assert!(files.iter().any(|(rel, _)| rel.starts_with(&prefix)), "no sources of {member} found under {}", root.display());
    }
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
/// this module, their definitions in `core/src/event_store/`, and the
/// hook's own recorders (`serve/src/deliver.rs`). A new call site fails
/// `every_raw_append_call_site_is_listed` until someone has looked at it
/// and added it here, with the reason it may write around the fence.
const REVIEWED_RAW_APPENDS: &[(&str, usize)] = &[
    // Restoring a backup replays its events into an empty store.
    ("core/src/backup/restore.rs", 1),
    // The mark writers: each goes through `fence` before it appends.
    ("serve/src/mark.rs", 2),
    // `retest --apply` (serve/src/teeth/retest.rs) writes through the fenced
    // `revise_tried_scoped`, so it needs no entry.
];

fn raw_append_sites(root: &Path) -> std::collections::BTreeMap<String, usize> {
    let needles = [".append_event(", ".append_resolve(", ".append_resolve_stamped(", ".append_mutate_checked(", ".append_created_unique("];
    let excluded = ["serve/src/deliver.rs"];
    let mut out = std::collections::BTreeMap::new();
    for (rel, text) in member_files(root) {
        if rel.contains("/tests/") || excluded.contains(&rel.as_str()) || rel.starts_with("core/src/event_store/") || rel.starts_with(STORE_FOLDER) {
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
