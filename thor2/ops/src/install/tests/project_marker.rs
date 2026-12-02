use super::*;

#[test]
fn the_marker_writes_the_key_and_a_rerun_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(write_project_marker(dir.path(), "my-project").unwrap(), MarkerOutcome::Written);
    let marker = dir.path().join(serve::project::MARKER_FILE_NAME);
    assert_eq!(fs::read_to_string(&marker).unwrap().trim(), "my-project");
    assert_eq!(write_project_marker(dir.path(), "my-project").unwrap(), MarkerOutcome::AlreadyThere);
}

/// The defect this guards against: re-scoping a folder strands every fact
/// already filed under the old key. They stay in the store and simply stop
/// being served here, which is invisible from every surface.
#[test]
fn the_marker_refuses_to_rescope_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    write_project_marker(dir.path(), "first-key").unwrap();

    let err = write_project_marker(dir.path(), "second-key").expect_err("re-scoping must be refused");
    let msg = err.to_string();
    assert!(msg.contains("first-key"), "the refusal must name the key already there: {msg}");
    assert!(msg.contains("second-key"), "and the one that was asked for: {msg}");
    assert_eq!(
        fs::read_to_string(dir.path().join(serve::project::MARKER_FILE_NAME)).unwrap().trim(),
        "first-key",
        "a refused re-scope must leave the marker alone"
    );
}

#[test]
fn the_marker_refuses_a_blank_key() {
    let dir = tempfile::tempdir().unwrap();
    assert!(write_project_marker(dir.path(), "   ").is_err());
    assert!(!dir.path().join(serve::project::MARKER_FILE_NAME).exists());
}

/// A real checkout at `dir` with one commit, named `key` by its own
/// marker. Its hooks point at an empty folder right after `git init`, so
/// the machine's shared git hooks never act on a throwaway repository.
fn checkout(dir: &Path, key: &str) {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().expect("git on PATH");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    let hooks = dir.parent().unwrap().join("no-hooks");
    fs::create_dir_all(dir).unwrap();
    fs::create_dir_all(&hooks).unwrap();
    git(&["init", "--quiet"]);
    git(&["config", "core.hooksPath", &hooks.display().to_string()]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "fixture"]);
    fs::write(dir.join(serve::project::MARKER_FILE_NAME), format!("{key}\n")).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "initial"]);
}

/// THE DEFECT `record_project_opened` CLOSES: a successful code read
/// opened a code-search sidecar under the project's name but never told
/// the main store, so `mcp::refuse_a_new_collection` never saw that name
/// as open. Proven directly here (id, kind, project, tags, text, and the
/// registered working copy spliced onto the body); the gate-level
/// consequence (a `remember` under this project now passes the
/// collection check) is proven in `ops/tests/install_records_project_opened.rs`.
#[test]
fn a_successful_read_writes_the_record_with_the_exact_shape() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let repo = dir.path().join("demo-shop");
    checkout(&repo, "demo-shop");

    let outcome = record_project_opened(&db, &repo, "demo-shop", 7).unwrap();
    assert_eq!(outcome, RegisterOutcome::Created { root: root_string(&repo) });

    let store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
    let item = model::store::show(&store, "project-demo-shop-opened-by-install").unwrap();
    assert_eq!(item.kind, model::item::Kind::Report);
    assert_eq!(item.project.as_deref(), Some("demo-shop"));
    assert_eq!(item.tags, vec!["working-contract".to_string(), "project-record".to_string()]);
    assert!(item.bindings.is_empty(), "a Report may carry no binding");
    assert!(item.falsifier.is_none(), "no falsifier was asked for");
    let today = today_ymd();
    assert_eq!(
        item.text,
        format!(
            "Project demo-shop: install read its code on {today} (7 file(s)) so it can be \
                 searched with search_code and kept fresh after a commit, a merge or pull, a rebase and a branch switch. Notes filed under \
                 'demo-shop' belong to this repository."
        )
    );
    let events = store.get_events_by_entity("project-demo-shop-opened-by-install").unwrap();
    assert_eq!(events.len(), 1, "created carrying its root in one event");
    assert_eq!(events[0].actor, "installer");
    let body: serde_json::Value = serde_json::from_str(&events[0].body).unwrap();
    assert_eq!(body["root"], serde_json::Value::String(root_string(&repo)));
    assert!(body["root_at"].as_str().is_some_and(|t| t.starts_with(&today)));
    assert!(!root_string(&repo).contains('\\'), "a registered root uses forward slashes");
}

/// A second call for the same project from the same checkout must write
/// nothing more: no revision, no duplicate. Checked by event count, not
/// merely by the returned outcome, so a bug that revised the item instead
/// of skipping it would still be caught.
#[test]
fn a_second_call_for_the_same_project_writes_nothing_more() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let repo = dir.path().join("demo-shop");
    checkout(&repo, "demo-shop");

    record_project_opened(&db, &repo, "demo-shop", 7).unwrap();
    let store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
    let before = store.get_all_events().unwrap().len();

    let again = record_project_opened(&db, &repo, "demo-shop", 9999).unwrap();
    assert_eq!(again, RegisterOutcome::AlreadyHere { root: root_string(&repo) });

    let store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
    assert_eq!(store.get_all_events().unwrap().len(), before, "a second call appended an event");
    let item = model::store::show(&store, "project-demo-shop-opened-by-install").unwrap();
    assert!(item.text.contains("(7 file(s))"), "the original record must be untouched: {}", item.text);
}

/// The other half of idempotency: two DIFFERENT projects each get their
/// own record, because the id carries the project's own name.
#[test]
fn two_different_projects_each_get_their_own_record() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let shop = dir.path().join("demo-shop");
    checkout(&shop, "demo-shop");
    let other = dir.path().join("other-repo");
    checkout(&other, "other-repo");

    assert!(matches!(record_project_opened(&db, &shop, "demo-shop", 3), Ok(RegisterOutcome::Created { .. })));
    assert!(matches!(record_project_opened(&db, &other, "other-repo", 5), Ok(RegisterOutcome::Created { .. })));

    let store = thor_core::event_store::EventStore::open_existing(&db).unwrap();
    assert!(model::store::show(&store, "project-demo-shop-opened-by-install").is_ok());
    assert!(model::store::show(&store, "project-other-repo-opened-by-install").is_ok());
}

/// A record written before registration existed (no root) gains its
/// working copy through ONE revise by the installer, text untouched.
#[test]
fn a_record_without_a_root_gains_one_revise_by_the_installer() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let repo = dir.path().join("demo-shop");
    checkout(&repo, "demo-shop");
    {
        let mut store = EventStore::new(&db).unwrap();
        let old = project_record(project_opened_record_id("demo-shop"), "demo-shop", Some(4), "2026-08-01");
        model::store::declare(&mut store, "install", "install", installer(), &old).unwrap();
    }

    let outcome = record_project_opened(&db, &repo, "demo-shop", 9).unwrap();
    assert_eq!(outcome, RegisterOutcome::Registered { root: root_string(&repo) });
    let store = EventStore::open_existing(&db).unwrap();
    let history = model::store::history(&store, "project-demo-shop-opened-by-install").unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].kind, "fact_revised");
    assert_eq!(history[1].actor, "installer");
    assert!(history[1].item.as_ref().unwrap().text.contains("(4 file(s))"), "the text is kept");
    assert_eq!(
        model::store::registered_root_raw(&store, "demo-shop").map(|(p, _)| root_string(&p)),
        Some(root_string(&repo))
    );
}
