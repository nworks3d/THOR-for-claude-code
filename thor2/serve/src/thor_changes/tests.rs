#![cfg(test)]

use super::*;
use model::item::{Item, Kind};
use std::path::PathBuf;

struct Fx {
    dir: tempfile::TempDir,
    db: PathBuf,
    store: EventStore,
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let store = EventStore::new(&db).unwrap();
        Fx { dir, db, store }
    }

    /// A stored evaluation report of `project` whose agent part is `agent`.
    fn report(&mut self, id: &str, project: &str, agent: &str) {
        let machine = format!("{}1 to 2; renderer 1; it cannot be edited ===\nfacts", model::gate::MACHINE_SECTION_PREFIX);
        let item = Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: format!("{machine}\n\n{}\n{agent}\n", model::gate::AGENT_SECTION_BEGIN),
            bindings: vec![],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        // Written raw: THOR's own token is not for tests.
        let body = model::store::canonical_body(&item).unwrap();
        let actor = model::store::EVAL_MACHINE_ACTOR;
        self.store.append_event("s", "s", actor, thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
    }
}

const ASK: &str = "THOR-CHANGE: show the open evaluation id in the Stop hold | the hold named no id three times | the agent files under the right id";

#[test]
fn similar_changes_cluster_across_projects() {
    let mut fx = Fx::new();
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    fx.report(
        "eval-beta-2026-11-05",
        "beta",
        "THOR-CHANGE: show the open evaluation id in the Stop hold text | the hold named no id | filing goes right",
    );
    fx.report("eval-beta-2026-11-06", "beta", "THOR-CHANGE: retry the backup copy after a failed push | it failed twice | the copy is made");
    let gathered = gather(&fx.store, &fx.db).unwrap();
    assert_eq!(gathered.open.len(), 2, "{:?}", gathered.open);
    assert_eq!(gathered.open[0].entries.len(), 2, "the most often asked point comes first");
}

#[test]
fn count_and_projects_are_right() {
    let mut fx = Fx::new();
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    fx.report("eval-beta-2026-11-05", "beta", ASK);
    fx.report("eval-beta-2026-11-09", "beta", &format!("{ASK}\nTHOR-CHANGE: none\nTHOR-CHANGE: broken | line"));
    let gathered = gather(&fx.store, &fx.db).unwrap();
    let point = &gathered.open[0];
    assert_eq!(gathered.open.len(), 1);
    assert_eq!(point.reports().len(), 3);
    assert_eq!(point.projects().into_iter().collect::<Vec<_>>(), vec!["alpha", "beta"]);
    assert_eq!((point.first_date(), point.last_date()), ("2026-11-01", "2026-11-09"));
    assert!(point.id.starts_with("tc-"));
    let text = listing(&fx.store, &fx.db, None, false);
    assert!(text.contains("3 report(s) in 2 project(s): alpha, beta; 2026-11-01 to 2026-11-09"), "{text}");
    assert!(text.contains("eval-alpha-2026-11-01") && text.contains("--done tc-"), "{text}");
    let only_beta = listing(&fx.store, &fx.db, Some("beta"), false);
    assert!(only_beta.contains("tc-"));
    assert!(listing(&fx.store, &fx.db, Some("nobody"), false).contains("No THOR-CHANGE points are open"));
}

#[test]
fn done_hides_and_counts_returners() {
    let mut fx = Fx::new();
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    let id = gather(&fx.store, &fx.db).unwrap().open[0].id.clone();
    let at = 1_794_000_000;
    mark_done(&fx.store, &fx.db, &id, "added the id to the hold", at).unwrap();
    let day = crate::time::iso8601_from_unix(at);
    assert!(day.starts_with("2026-11-0"), "{day}");
    let gathered = gather(&fx.store, &fx.db).unwrap();
    assert!(gathered.open.is_empty() && gathered.returned == 0);
    assert!(listing(&fx.store, &fx.db, None, false).contains("No THOR-CHANGE points are open"));
    fx.report("eval-gamma-2026-11-20", "gamma", ASK);
    let gathered = gather(&fx.store, &fx.db).unwrap();
    assert!(gathered.open.is_empty(), "a returning line stays hidden");
    assert_eq!(gathered.returned, 1);
    let text = listing(&fx.store, &fx.db, None, false);
    assert!(text.contains("1 later line(s) matched done points"), "{text}");
    let all = listing(&fx.store, &fx.db, None, true);
    assert!(all.contains("DONE") && all.contains("added the id to the hold"), "{all}");
}

#[test]
fn undo_done_restores() {
    let mut fx = Fx::new();
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    let id = gather(&fx.store, &fx.db).unwrap().open[0].id.clone();
    mark_done(&fx.store, &fx.db, &id, "done", 1_794_000_000).unwrap();
    assert!(gather(&fx.store, &fx.db).unwrap().open.is_empty());
    undo_done(&fx.db, &id).unwrap();
    assert_eq!(gather(&fx.store, &fx.db).unwrap().open.len(), 1);
    assert!(undo_done(&fx.db, &id).is_err(), "nothing left to undo");
    assert!(mark_done(&fx.store, &fx.db, "tc-nothing", "x", 1).is_err());
}

#[test]
fn maintainer_recognised_by_working_copy() {
    let mut fx = Fx::new();
    let checkout = fx.dir.path().join("clone");
    std::fs::create_dir_all(checkout.join("thor2/core")).unwrap();
    std::fs::write(checkout.join(MARKER_FILE), "[package]\nname = \"thor-core\"\n").unwrap();
    let other = fx.dir.path().join("other");
    std::fs::create_dir_all(other.join("thor2/core")).unwrap();
    std::fs::write(other.join(MARKER_FILE), "[package]\nname = \"something-else\"\n").unwrap();
    register_raw(&mut fx.store, "thor-clone", &checkout.display().to_string());
    register_raw(&mut fx.store, "plain", &other.display().to_string());
    assert!(is_maintainer(&fx.store, &fx.db, "thor-clone"));
    assert!(!is_maintainer(&fx.store, &fx.db, "plain"));
    assert!(!is_maintainer(&fx.store, &fx.db, "unregistered"));
    set_maintainer_override(&fx.db, Some("plain")).unwrap();
    assert!(is_maintainer(&fx.store, &fx.db, "Plain"));
    set_maintainer_override(&fx.db, None).unwrap();
    assert!(!is_maintainer(&fx.store, &fx.db, "plain"));
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    let line = session_line(&fx.store, &fx.db, "thor-clone").expect("a line for a maintainer");
    assert!(line.starts_with("THOR-CHANGE points from other projects: 1 open (1 new since last listed). List: "), "{line}");
    assert!(session_line(&fx.store, &fx.db, "plain").is_none());
    listing(&fx.store, &fx.db, None, false);
    assert!(session_line(&fx.store, &fx.db, "thor-clone").unwrap().contains("(0 new since last listed)"));
    assert!(doctor_line(&fx.store, &fx.db, "thor-clone").unwrap().starts_with(DOCTOR_LABEL));
}

#[test]
fn damaged_done_book_is_read_as_empty() {
    let mut fx = Fx::new();
    fx.report("eval-alpha-2026-11-01", "alpha", ASK);
    std::fs::write(thor_core::sidecar::beside(&fx.db, DONE_FILE), "{ not json \0\0").unwrap();
    assert!(load_done(&fx.db).is_empty());
    assert_eq!(gather(&fx.store, &fx.db).unwrap().open.len(), 1);
    let id = gather(&fx.store, &fx.db).unwrap().open[0].id.clone();
    mark_done(&fx.store, &fx.db, &id, "after damage", 1_794_000_000).unwrap();
    assert_eq!(load_done(&fx.db).len(), 1, "the damaged file was set aside and the book started again");
}

/// A registration written the way the installer writes one, straight into the
/// log (THOR's own token is not for tests).
fn register_raw(store: &mut EventStore, key: &str, root: &str) {
    let item = Item {
        id: model::store::project_opened_id(key),
        kind: Kind::Report,
        text: format!("Project {key}: a fixture record."),
        bindings: Vec::new(),
        severity: None,
        project: Some(key.to_string()),
        tags: vec!["project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = model::store::canonical_body(&item).unwrap();
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-11-01T00:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(&root.replace('\\', "/")).unwrap()
    );
    let actor = model::store::INSTALLER_ACTOR;
    let kind = thor_core::event_store::EventKind::FactCreated;
    store.append_event(actor, actor, actor, kind, &item.id, None, &body).unwrap();
}
