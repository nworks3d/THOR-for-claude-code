//! Units of THOR's machine pass at an evaluation start (`machine_pass`,
//! `begin`, `decide`, `resume` - the watertight teeth build): what
//! the machine decides itself, what it hands to the agent, what it leaves to
//! the owner through its own open points, and how its two writes are ordered
//! around a time box.

#![cfg(test)]

use super::*;
use model::item::{Binding, Severity, TargetKind};
use model::store::{CurrentVerdict, PendingWhy, TrialEvidence};
use std::fs;
use thor_core::event_store::Event;

mod machine_decisions;
mod time_box_and_disputes;
mod matcher_and_old_points;
mod busy_start_note;
mod said_window;
mod note_fit_and_worker;

use busy_start_note::*;

/// `decide_by` with its pass thread held by `gate`.
fn decide_by_gated(store: &mut EventStore, start: EvaluationStart, end: Instant, gate: Option<PassGate>) -> EvaluationStart {
    PASS_GATE.with(|g| *g.borrow_mut() = gate);
    decide_by(store, start, end)
}

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";

const S3: &str = "5e1f0c3a-0000-4000-8000-000000000003";

const S4: &str = "5e1f0c3a-0000-4000-8000-000000000004";

const S5: &str = "5e1f0c3a-0000-4000-8000-000000000005";

/// A box no fixture ever runs out of.
const WIDE: Duration = Duration::from_secs(120);

/// A store on disk and the folder its checkouts live in.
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

    /// A git checkout of project `key` under the fixture folder, holding
    /// `files`, committed when `commit`; its git hooks point at an empty
    /// folder, so no shared hook ever acts on it (builder rule 11).
    fn checkout(&self, key: &str, files: &[(&str, &str)], commit: bool) -> PathBuf {
        let root = self.dir.path().join(key);
        fs::create_dir_all(&root).unwrap();
        let hooks = self.dir.path().join("no-hooks");
        fs::create_dir_all(&hooks).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["config", "core.hooksPath", &hooks.to_string_lossy()]);
        git(&root, &["config", "user.email", "fixture@example.invalid"]);
        git(&root, &["config", "user.name", "fixture"]);
        fs::write(root.join(crate::project::MARKER_FILE_NAME), format!("{key}\n")).unwrap();
        for (name, content) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        if commit {
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-q", "-m", "fixture"]);
        }
        crate::project::checkout_top(&root)
    }

    /// Register `root` as `key`'s working copy, raw, the way the installer
    /// writes it (a test holds no installer token).
    fn register(&mut self, key: &str, root: &Path) {
        let item = Item {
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
        let body = model::store::canonical_body(&item).unwrap();
        let body = format!(
            "{},\"root\":{},\"root_at\":\"2026-09-28T10:00:00Z\"}}",
            &body[..body.len() - 1],
            serde_json::to_string(&root.to_string_lossy()).unwrap()
        );
        self.store.append_event("install", "install", "installer", EventKind::FactCreated, &item.id, None, &body).unwrap();
    }

    fn served(&mut self, session: &str, id: &str, trigger: &str) {
        crate::deliver::record_delivery_with_trigger(&mut self.store, session, session, "hook", "2026-09-28T00:00:00Z", &[id.to_string()], Some(trigger));
    }

    /// A write, raw, the way an older store holds it: no gate, no trial.
    fn legacy(&mut self, item: &Item) -> Event {
        let body = model::store::canonical_body(item).unwrap();
        self.store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap()
    }

    /// Close every other session's open evaluation of `project` as
    /// superseded, the way a start finds one whose session went quiet (step
    /// 24: one project runs one evaluation at a time). These cases are about
    /// what one start leaves the next, not about two running at once.
    fn quiet_others(&mut self, session: &str, project: &str) {
        let now = crate::time::now_unix();
        for other in model::store::open_evaluation_starts_of_project(&self.store, project, now) {
            if other.frozen.session == session {
                continue;
            }
            let superseded = model::store::FrozenSuperseded { by_session: session.to_string(), at_seq: 0, idle_minutes: None };
            model::store::record_evaluation_superseded(&mut self.store, eval_machine(), &other, &superseded).unwrap();
        }
    }

    /// One evaluation start of `project` by `session`, both writes, with a
    /// box nothing here runs out of.
    fn start(&mut self, session: &str, project: &str) -> EvaluationStart {
        self.quiet_others(session, project);
        let began = begin(&self.db, &mut self.store, session, project, "command").unwrap();
        assert!(began.fresh, "a fresh start for {session}");
        decide(&mut self.store, began.start, WIDE)
    }

    fn events_of(&self, id: &str) -> Vec<Event> {
        self.store.get_events_by_entity(id).unwrap()
    }

    /// The writes `teeth-eval` made on `id`.
    fn machine_writes(&self, id: &str) -> Vec<Event> {
        self.events_of(id).into_iter().filter(|e| e.actor == "teeth-eval").collect()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn cmd(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn path(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Path, value: value.to_string() }
}

fn rule(id: &str, text: &str, bindings: Vec<Binding>, check: Option<Check>, project: Option<&str>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: Some(Severity::Irreversible),
        project: project.map(str::to_string),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("It turns out to be harmless.".to_string()),
        check,
    }
}

fn forbidden(literals: &[&str]) -> Option<Check> {
    Some(Check::Forbidden { literals: literals.iter().map(|l| l.to_string()).collect() })
}

fn contains(p: &str, literal: &str) -> Option<Check> {
    Some(Check::Contains { path: p.to_string(), literal: literal.to_string() })
}

fn outcome_of(start: &EvaluationStart, id: &str) -> MachineOutcome {
    let machine = start.frozen.machine.as_ref().expect("the batch record holds the machine's decisions");
    machine.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("'{id}' is not in {:?}", machine.items)).outcome
}

fn item_of<'a>(start: &'a EvaluationStart, id: &str) -> &'a MachineItem {
    start.frozen.machine.as_ref().unwrap().items.iter().find(|i| i.id == id).unwrap()
}

fn report(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: format!("fixture evaluation report {id}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

/// File `project`'s evaluation report for `start`, the way the tool server
/// files one: a filing context - the call seen in flight, the start
/// record it files for.
fn file(fx: &mut Fx, start: &EvaluationStart, id: &str) -> Result<Event, model::store::WriteError> {
    file_text(fx, start, id, None)
}

/// `file` with the report's own text given.
fn file_text(fx: &mut Fx, start: &EvaluationStart, id: &str, text: Option<&str>) -> Result<Event, model::store::WriteError> {
    let mut item = report(id, &start.frozen.project);
    if let Some(text) = text {
        item.text = text.to_string();
    }
    let ctx = model::store::FilingContext::new(model::store::INFLIGHT_SEEN, start.clone());
    model::store::declare_scoped(&mut fx.store, &start.frozen.session, "l", "mcp", &item, ctx.as_ref(), None)
}
