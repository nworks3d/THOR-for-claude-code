use super::*;
use model::item::{Check, Kind as ItemKind, Severity as ItemSeverity};

mod args_and_edits;
mod checks_remember;
mod checks_revise;
mod clear_by_empty_value;
mod clear_flags;
mod collections;
mod failed_calls;
mod history;
mod lookup;
mod mark;
mod owner_go;
mod pins;
mod replica;
mod reserved_tags;
mod revise_tags;
mod server;
mod shelve;
mod trial_and_filing;
mod unpin_gate;
mod warnings;
mod write_gate;

/// A Claude Code session id, the shape `serve::attest` requires of a
/// session whose refusals count as field evidence.
pub(super) const FIXTURE_SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

/// Runs one tool call the way the transport does and also returns whether the call was flagged
/// as failed (`isError` on the wire).
pub(super) async fn called<T>(call: impl std::future::Future<Output = T>) -> (T, bool) {
    CALL_FAILED
        .scope(std::cell::Cell::new(false), async {
            let out = call.await;
            (out, CALL_FAILED.with(|failed| failed.get()))
        })
        .await
}

pub(super) fn server() -> ThorMcpServer {
    ThorMcpServer::new(EventStore::in_memory().unwrap())
}

/// A server whose store already holds these collections, seeded through the
/// OWNER'S path rather than the agent's door.
///
/// Since `refuse_a_new_collection`, filing into a collection nobody has
/// named is refused at the agent door on purpose, so a fixture that needs a
/// scope can no longer conjure one by writing into it - which is the whole
/// point of that door and would otherwise be quietly untested.
pub(super) fn server_knowing(scopes: &[&str]) -> ThorMcpServer {
    let mut store = EventStore::in_memory().unwrap();
    for scope in scopes {
        let seed = model::item::Item {
            id: format!("seed-{scope}"),
            kind: Kind::Report,
            text: format!("the owner named the collection '{scope}'"),
            bindings: Vec::new(),
            severity: None,
            project: Some(scope.to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
    }
    ThorMcpServer::new(store)
}

/// The check the roadmap fixtures carry: a forbidden marker on an Always
/// rule, named in the text (A4) and biting through THOR's own trial (a
/// write carrying it is refused, an empty one is not) - so these tests
/// about check PLUMBING keep a real, stored check with no working copy.
pub(super) fn roadmap_check() -> Check {
    Check::Forbidden { literals: vec!["zz-roadmap-marker".to_string()] }
}

pub(super) fn roadmap_rule(id: &str) -> RememberArgs {
    let mut args = base_remember(id);
    // A check that refuses and a reason tag saying nothing can catch the
    // mistake are never introduced together (the gate refuses it).
    args.tags = vec!["roadmap".to_string()];
    args.text = "the roadmap lives in ROADMAP.md at the repo root; never write zz-roadmap-marker".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_literals = vec!["zz-roadmap-marker".to_string()];
    args
}

/// A git checkout of project `key` holding `files`, registered as that
/// project's working copy the way the installer writes it (raw: a test
/// holds no `SystemActor`). Its own empty hooks path (builder rule 11).
pub(super) fn registered_checkout(srv: &ThorMcpServer, key: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(key);
    std::fs::create_dir_all(&root).unwrap();
    let hooks = dir.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for args in [vec!["init", "-q"], vec!["config", "core.hooksPath", hooks.to_str().unwrap()]] {
        let out = std::process::Command::new("git").arg("-C").arg(&root).args(&args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    std::fs::write(root.join(".thor-project"), format!("{key}\n")).unwrap();
    for (rel, content) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let top = serve::project::checkout_top(&root);
    let record = Item {
        id: model::store::project_opened_id(key),
        kind: Kind::Report,
        text: format!("Project {key}: a fixture record."),
        bindings: vec![],
        severity: None,
        project: Some(key.to_string()),
        tags: vec!["project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&record).unwrap();
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-09-28T10:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(&top.to_string_lossy()).unwrap()
    );
    srv.store
        .lock()
        .unwrap()
        .append_event("install", "install", "installer", thor_core::event_store::EventKind::FactCreated, &record.id, None, &body)
        .unwrap();
    assert!(serve::project::registered_checkout(&srv.store.lock().unwrap(), Some(key)).is_ok(), "fixture: registered");
    dir
}

/// An item written straight into the log, the way an older build wrote
/// it - for a test about what the log already holds (a check that went
/// false), which the trial would refuse to write today.
pub(super) fn seed_raw(srv: &ThorMcpServer, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    srv.store
        .lock()
        .unwrap()
        .append_event("legacy", &item.id, "migration", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body)
        .unwrap();
}

pub(super) fn base_remember(id: &str) -> RememberArgs {
    RememberArgs {
        // These fixtures pin rules that also name a place; the owner's pin rule asks a reason for that.
        because: Some("fixture: this note must hold in every conversation".to_string()),
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: id.to_string(),
        kind: "rule".to_string(),
        text: "never force-push to main".to_string(),
        severity: Some("irreversible".to_string()),
        project: None,
        // Gate ground 11 asks every heavy rule whether it can refuse. This
        // one is bound Always, so there is no literal to forbid: banning
        // "--force" everywhere would refuse the sentence that documents the
        // rule. The tag is the honest answer, not a way around the gate.
        // Carries BOTH teeth answers on purpose: the tests below rebind this
        // fixture to a command target, and a heavy command-anchored item needs
        // the sharper answer (ground 11, continued) while the unbound form needs
        // the generic one. Saying both keeps one fixture usable for either shape.
        tags: vec![
            format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX),
            format!(
                "{}a test fixture where 'the same command' is also the legitimate one",
                model::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
            ),
        ],
        expires: None,
        key: None,
        falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
        check_kind: None,
        check_path: None,
        check_literal: None,
        check_literals: vec![],
        check_exempt: vec![],
        moments: vec![],
        targets: vec![],
        always: true,
    }
}

// ----------------------------------------------------- refusal is loud

pub(super) async fn stored(srv: &ThorMcpServer, id: &str, text: &str) {
    let mut args = base_remember(id);
    args.text = text.to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored "), "{reply}");
}

pub(super) async fn body(srv: &ThorMcpServer, id: &str) -> String {
    let raw = srv.get(Parameters(GetArgs { id: id.to_string(), fired: None })).await;
    serde_json::from_str::<Item>(&raw).unwrap_or_else(|e| panic!("get must return JSON: {raw}: {e:?}")).text
}

pub(super) fn remembered_on_command(id: &str, anchor: &str) -> RememberArgs {
    let mut args = base_remember(id);
    args.text = "keep the reply short when this runs".to_string();
    args.severity = Some("house_style".to_string());
    args.tags = vec![];
    args.targets = vec![TargetArg { kind: "command".to_string(), value: anchor.to_string() }];
    args
}

pub(super) fn bare_revise(id: &str) -> ReviseArgs {
    ReviseArgs {
        because: None,
        new_collection_named_by_owner: None,
        append: None,
        replace_from: None,
        replace_to: None,
        id: id.to_string(),
        text: None,
        severity: None,
        project: None,
        tags: None,
        expires: None,
        key: None,
        falsifier: None,
        check_kind: None,
        check_path: None,
        check_literal: None,
        check_literals: vec![],
        check_exempt: vec![],
        moments: None,
        targets: None,
        always: None,
        clear_severity: false,
        clear_project: false,
        clear_expires: false,
        clear_key: false,
        clear_falsifier: false,
        clear_check: false,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
    }
}

pub(super) fn revision(seq: i64, kind: &str, served_at: Option<&str>) -> model::store::Revision {
    model::store::Revision {
        seq,
        kind: kind.to_string(),
        rev_hash: "abcdef0123456789".to_string(),
        actor: "hook".to_string(),
        item: None,
        because: None,
        a4_old_stock: None,
        refused_call: None,
        served_at: served_at.map(String::from),
    }
}

/// A pin request for a project rule with no place binding.
pub(super) fn plain_pin(id: &str, text: &str, because: Option<&str>) -> RememberArgs {
    let mut args = base_remember(id);
    args.text = text.to_string();
    args.severity = None;
    args.tags = vec![];
    args.always = true;
    args.project = Some("some-project".to_string());
    args.targets = vec![];
    args.because = because.map(str::to_string);
    args
}

pub(super) fn blank_report(id: &str) -> RememberArgs {
    RememberArgs {
        because: None,
        new_collection_named_by_owner: None,
        legitimate_calls: vec![],
        may_change: vec![],
        accept_refusing: vec![],
        id: id.to_string(),
        kind: "report".to_string(),
        text: "placeholder".to_string(),
        severity: None,
        // A scope by default, for the same reason model's own gate fixture
        // carries one: ground 21 refuses archive material that names no
        // scope, so without this every test here would be exercising that
        // ground instead of the one it is named after. The tests that mean
        // to have no scope clear it explicitly.
        project: Some("test-project".to_string()),
        tags: vec![],
        expires: Some("2027-01-01".to_string()),
        key: None,
        falsifier: None,
        check_kind: None,
        check_path: None,
        check_literal: None,
        check_literals: vec![],
        check_exempt: vec![],
        moments: vec![],
        targets: vec![],
        always: false,
    }
}

// ----------------------------------------------------------------- mark

pub(super) fn replica(inbox: &std::path::Path) -> ThorMcpServer {
    ThorMcpServer::new(EventStore::in_memory().unwrap()).with_capture_inbox(inbox.to_path_buf())
}

pub(super) const STALE_BECAUSE: &str = "proven out of date: the thing it describes was removed and nothing replaces it";

/// A file-backed server (so a hook record can be read back), the memory
/// knowing 'some-project', its root a throwaway folder.
pub(super) fn unpin_fixture() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&db_path).unwrap();
        let seed = model::item::Item {
            id: "seed-some-project".to_string(),
            kind: Kind::Report,
            text: "the owner named the collection 'some-project'".to_string(),
            bindings: Vec::new(),
            severity: None,
            project: Some("some-project".to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
    }
    let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_root(dir.path().to_path_buf());
    (dir, db_path, srv)
}

/// A serving dated `at`, so the writes after it are dated the same.
pub(super) fn dated_serving(srv: &ThorMcpServer, at: &str) {
    let body = format!("{{\"served_at\":\"{at}\"}}");
    srv.store.lock().unwrap().append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "some-other-note", None, &body).unwrap();
}

/// A pinned note with a target binding left over, written on `date`.
pub(super) async fn pinned_note(srv: &ThorMcpServer, id: &str, date: &str) {
    dated_serving(srv, date);
    let mut args = base_remember(id);
    // Two notes of one memory must not read as copies of each other.
    args.text = match id {
        "gate-new" => "Quote the invoice number in every payment reminder you draft.".to_string(),
        "gate-old" => "Printer firmware updates wait until the weekend, never mid-job.".to_string(),
        "gate-old2" => "Tomato seedlings go outside only after the last frost.".to_string(),
        "ask-a" => "Release notes list the user-visible changes, newest first.".to_string(),
        "ask-b" => "Backups of the photo library run over the wired network only.".to_string(),
        "fold-a" => "Sunday dinners start at six, with the long table set for eight.".to_string(),
        "fold-b" => "The ferry to the island leaves at nine and returns before dusk.".to_string(),
        "fold-c" => "Winter tyres go on in November and come off again at Easter.".to_string(),
        "fold-bb" => "The mountain hut books out three months ahead in summer.".to_string(),
        "mistake" => "Compost goes behind the shed, never next to the vegetable beds.".to_string(),
        "keep-pin" => "Receipts for the accountant are scanned on the first of each month.".to_string(),
        _ => "never force-push to main".to_string(),
    };
    args.severity = None;
    args.tags = vec![];
    args.always = true;
    args.project = Some("some-project".to_string());
    args.targets = vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");
}

pub(super) fn still_pinned(srv: &ThorMcpServer, id: &str) -> bool {
    model::store::show(&srv.store.lock().unwrap(), id).unwrap().bindings.contains(&Binding::Always)
}

pub(super) async fn try_retract(srv: &ThorMcpServer, id: &str, reason: &str) -> String {
    srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: id.to_string(), reason: reason.to_string() })).await
}

// ------------------------------------------------ a rule that needs the owner's go

pub(super) fn is_retracted(srv: &ThorMcpServer, id: &str) -> bool {
    model::store::show(&srv.store.lock().unwrap(), id).is_err()
}
