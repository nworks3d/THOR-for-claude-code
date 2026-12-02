//! Units of `serve::teeth` - one per outcome of `decide`, plus the red and
//! green probes of step 7b of the build (R7b.x / G7b.x in the names).

#![cfg(test)]

use super::*;
use model::item::{Kind, Severity};
use std::fs;

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";
const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";

/// A reason tag as rules written carry it, naming what the
/// rule is about. it answers nothing.
fn no_literal(subject: &str) -> String {
    format!("no-literal:a change to {subject} leaves no fixed text in any call")
}

/// A store on disk (so `command_root` never falls back to the temp folder
/// for a registered project) and the folder its checkouts live in.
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

    fn base(&self) -> &Path {
        self.dir.path()
    }

    /// A git checkout of project `key` under the fixture folder, holding
    /// `files`, committed when `commit`; its git hooks point at an empty
    /// folder, so no shared hook ever acts on it (builder rule 11).
    fn checkout(&self, key: &str, files: &[(&str, &str)], commit: bool) -> PathBuf {
        let root = self.base().join(key);
        fs::create_dir_all(&root).unwrap();
        let hooks = self.base().join("no-hooks");
        fs::create_dir_all(&hooks).unwrap();
        git(&root, &["init", "-q"]);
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
    /// writes it (a test holds no `SystemActor`).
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

    fn served(&mut self, session: &str, trigger: &str) {
        crate::deliver::record_delivery_with_trigger(&mut self.store, session, session, "hook", "2026-09-28T00:00:00Z", &["any".to_string()], Some(trigger));
    }

    /// A write, raw, the way an older store holds it (no gate).
    fn legacy(&mut self, item: &Item) -> Event {
        let body = model::store::canonical_body(item).unwrap();
        let kind = if self.store.get_events_by_entity(&item.id).unwrap().is_empty() {
            EventKind::FactCreated
        } else {
            EventKind::FactRevised
        };
        if kind == EventKind::FactCreated {
            self.store.append_event("legacy", &item.id, "migration", kind, &item.id, None, &body).unwrap()
        } else {
            self.store.append_mutate_checked("legacy", &item.id, "migration", kind, &item.id, None, &body).unwrap()
        }
    }

    fn run(&self, item: &Item, before: Option<&Item>, session: &SessionCtx, disputes: &Disputes) -> Trial {
        self.run_because(item, before, None, session, disputes)
    }

    fn run_because(&self, item: &Item, before: Option<&Item>, because: Option<&str>, session: &SessionCtx, disputes: &Disputes) -> Trial {
        let root = crate::project::registered_checkout(&self.store, item.project.as_deref());
        let env = Env { store: &self.store, db: Some(&self.db) };
        let corpus = Corpus::load(&self.store);
        let hist = history_for_write(&self.store, before, item, because);
        let write = Write { item, before, because, parent_rev: None };
        trial(&env, &write, &root, session, &corpus, disputes, &hist)
    }

    fn write(&self, item: &Item) -> Trial {
        self.run(item, None, &SessionCtx::default(), &Disputes::default())
    }

    fn retest(&self, id: &str) -> Retest {
        retest(&self.store, Some(&self.db), id, &Corpus::load(&self.store)).unwrap()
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

fn receipt(t: &Trial) -> String {
    t.receipt.join("\n")
}

fn refusal(t: &Trial) -> (RefuseCode, String) {
    match &t.outcome {
        Outcome::Refuse { code, message } => (*code, message.clone()),
        other => panic!("expected a refusal, got {other:?}\n{}", receipt(t)),
    }
}

fn session_in(project: &str, checkout: Option<&Path>, id: &str) -> SessionCtx {
    SessionCtx {
        own_checkout: checkout.map(Path::to_path_buf),
        own_project: Some(project.to_string()),
        session_id: Some(id.to_string()),
    }
}

mod untryable_a4_and_bans;
mod bites;
mod derived_teeth;
mod history_and_retest;
mod fences_and_exits;
mod old_stock_and_scope;
mod matcher_revision;

/// A rule of project alpha with nothing to try, named after `words`.
fn plain(words: &[&str]) -> Item {
    rule(&words.join("-"), "Run the linter before a release.", vec![cmd("make release")], None, Some("alpha"))
}
