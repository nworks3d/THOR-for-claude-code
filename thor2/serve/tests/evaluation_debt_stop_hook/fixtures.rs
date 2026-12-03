use super::*;

#[path = "../common/checkout.rs"]
mod checkout;

/// A comfortably-sized backlog for the message's own "N item(s) currently
/// owe a verdict here" context line. The evaluation debt gates on no
/// threshold of it.
pub(crate) const OWED_CONTEXT_COUNT: usize = 12;

pub(crate) const AFTER: usize = serve::usefulness::JUDGEMENT_DEBT_AFTER;

pub(crate) struct Sandbox {
    pub(crate) home: tempfile::TempDir,
}

impl Sandbox {
    pub(crate) fn new() -> Self {
        Self { home: tempfile::tempdir().unwrap() }
    }

    pub(crate) fn eval_command_path(&self) -> PathBuf {
        self.home.path().join(".claude").join("commands").join("thor-eval.md")
    }

    /// Write a (fake, non-empty) eval command file at the exact path
    /// `serve::claude_dirs::eval_command_file` would resolve to under this
    /// sandbox's own HOME - so the debt's message can name a file that is
    /// really there.
    pub(crate) fn seed_eval_command(&self) {
        let path = self.eval_command_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "fixture eval routine").unwrap();
    }

    pub(crate) fn apply(&self, cmd: &mut Command) {
        common::apply_sandbox(cmd);
        cmd.env("HOME", self.home.path());
        cmd.env("USERPROFILE", self.home.path());
        // The Stop starts the evaluation itself: these tests read what that Stop says.
        cmd.env(serve::eval_worker::PREPARE_ENV, "inline");
    }

    /// A real, empty directory with no marker and no `.git` anywhere above
    /// it (it lives in the sandbox home), so `project::resolve_project`
    /// resolves it to `None`: the stand-in for "global", used instead of
    /// omitting `cwd` from a payload, which would inherit the folder
    /// `cargo test` runs in (inside this repository, so a real project).
    /// It is also the fixture for "no project at all", a checkout the
    /// evaluation debt never speaks in.
    pub(crate) fn global_cwd(&self) -> PathBuf {
        let dir = self.home.path().join("no-project-cwd");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A real, empty directory carrying a `.thor-project` marker naming
    /// `project`, so a payload's own `cwd` resolves to a named project. Every
    /// test that expects the evaluation debt to fire needs one: the write gate
    /// refuses a Report with no project, and the debt never speaks for a
    /// checkout with no project.
    pub(crate) fn project_dir(&self, project: &str) -> PathBuf {
        checkout::marker_checkout(&self.home.path().join("checkouts"), project)
    }
}

/// The hook binary, run from a folder of its own with no tool server (`mcp`)
/// beside it. Run in place it would find the `mcp` the workspace build leaves
/// next to it and, as the stale-tool-server check compares a session's start
/// with that file's age, a session start written seconds ago could look older
/// than a build finished a minute ago.
pub(crate) fn isolated_serve() -> &'static Path {
    static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    COPY.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("isolated-serve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(format!("serve{}", std::env::consts::EXE_SUFFIX));
        let original = env!("CARGO_BIN_EXE_serve");
        if std::fs::hard_link(original, &copy).is_err() {
            std::fs::copy(original, &copy).unwrap();
        }
        copy
    })
}

pub(crate) fn run_hook(db: &Path, payload: &str, sandbox: &Sandbox) -> String {
    hook::hook_program(isolated_serve(), db).configure(|cmd| sandbox.apply(cmd)).run(payload).stdout_clean()
}

/// A Stop payload with an empty last assistant message (the Response Guard
/// has nothing to say), `stop_hook_active: false` (the first Stop of a new
/// turn) and an explicit `cwd`, so the Stop resolves to a known project.
pub(crate) fn stop_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": "",
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

/// The shape of `stop_payload` with `stop_hook_active: true`: Claude Code's
/// signal that a Stop hook already held this turn once and this is a retry
/// within the same turn. The debt relies on `hook_once`'s `already_fired`
/// branch (`bin/serve/hook_entry.rs`) for "at most once per turn".
pub(crate) fn retry_stop_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": true,
        "last_assistant_message": "",
        "cwd": cwd.to_string_lossy(),
    })
    .to_string()
}

/// The shape of `stop_payload` plus `agent_id`, Claude Code's signal (see
/// `payload_is_from_a_subagent` in `serve/payload.rs`) that a Stop payload
/// comes from inside a Task-tool subagent rather than the owner's main session.
pub(crate) fn subagent_stop_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": session_id,
        "stop_hook_active": false,
        "last_assistant_message": "",
        "cwd": cwd.to_string_lossy(),
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
    })
    .to_string()
}

/// A `PreToolUse` payload from inside a subagent: the `agent_id` signal of
/// `subagent_stop_payload` on the event type the work accrual
/// (`usefulness::record_hook_event`) runs on for a subagent too.
pub(crate) fn subagent_pretooluse_payload(session_id: &str, cwd: &Path) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session_id,
        "cwd": cwd.to_string_lossy(),
        "agent_id": "a1dca2c0feb7f44fb",
        "agent_type": "general-purpose",
        "tool_name": "Read",
        "tool_input": { "file_path": "fixture.txt" },
    })
    .to_string()
}

/// Declares `n` never-judged rules, scoped to `project` (`None` for global),
/// and serves each one `AFTER` times under a throwaway fixture session id, so
/// all `n` sit in this checkout's judgement debt and feed the message "N
/// item(s) currently owe a verdict here". Returns the ids.
///
/// Each rule is bound to its own unique `Command` target, never to
/// `Binding::Always`: pinned items are left out of the owed count, and a
/// `Command` anchor (not a `Path`) is accepted for a global item. A unique
/// value per item keeps every one clear of `model::item::MAX_ITEMS` crowding.
///
/// They are served only under the throwaway "fixture" session, which feeds
/// the owed count (`judgement_debt_counts`, unscoped by session) but is
/// nobody's `served_ids_in_session`. A test that needs a real session to have
/// accrued work uses `seed_session_work` instead: serving an owed item under
/// the real session would make it a second contender of `judgement_debt`.
pub(crate) fn declare_owed_items(store: &mut EventStore, n: usize, project: Option<&str>) -> Vec<String> {
    let label = project.unwrap_or("global");
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let id = format!("owed-{label}-{i:02}");
        let item = Item {
            id: id.clone(),
            kind: Kind::Rule,
            text: format!("fixture evaluation debt item number {i} for {label}"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-eval-debt-command-{label}-{i:02}") }],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("fixture evaluation debt item number {i} turns out to be wrong")),
            check: None,
        };
        model::store::declare(store, "fixture", "fixture", "fixture", &item).unwrap();
        // Decided by THOR's trial (a note), so the teeth question does not ask about it.
        serve::teeth::fixture::decide(store, &id);
        for i in 0..AFTER {
            serve::deliver::record_delivery_with_trigger(store, &serve::deliver::nth_session("fixture", i), "fixture", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(&id), Some("git push origin main"));
        }
        ids.push(id);
    }
    ids
}

/// Seeds this (project, session) pair's accrued-work sidecar entry with
/// `minutes` of work already accrued (`serve::usefulness::SessionWorkState`).
///
/// The anchor is `minutes` before the "now" this process reads. That is safe
/// because `accrue_session_work` re-reads the clock inside the hook
/// subprocess and `session_work_reset_needed` looks only at whether an anchor
/// exists and whether a newer report was seen. A `last_event_unix` a few
/// milliseconds ahead of the subprocess clock is harmless: a negative gap
/// leaves the seeded total untouched.
///
/// The sidecar is read first and merged into, so another session's accrual
/// for the same project is kept.
pub(crate) fn seed_session_work(db: &Path, project: Option<&str>, session_id: &str, minutes: i64) {
    seed_session_work_bare(db, project, session_id, minutes);
    if let Some(project) = project {
        listed_item(db, project);
    }
}

/// One rule owing a verdict, so the project's evaluation has something on its
/// list: an evaluation with nothing on any list is settled by THOR itself and
/// holds no turn. Declared once per project.
pub(crate) fn listed_item(db: &Path, project: &str) {
    let mut store = EventStore::new(db).unwrap();
    if model::store::show(&store, &format!("owed-{project}-00")).is_ok() {
        return;
    }
    declare_owed_items(&mut store, 1, Some(project));
}

/// The sidecar seeding alone, with nothing on the project's lists.
pub(crate) fn seed_session_work_bare(db: &Path, project: Option<&str>, session_id: &str, minutes: i64) {
    let mut all = serve::usefulness::read_eval_debt_state(db);
    let key = project.unwrap_or("").to_string();
    let mut entry = all.get(&key).cloned().unwrap_or_default();
    let now = serve::time::now_unix();
    entry.sessions.insert(
        session_id.to_string(),
        serve::usefulness::SessionWorkState {
            anchor_unix: Some(now - minutes * 60),
            accrued_secs: minutes * 60,
            last_event_unix: Some(now),
            // A session that worked here this long has ended a turn here
            // before: its first Stop in the project is never held.
            stops: 1,
        },
    );
    // The project's own clock is never below what one of its sessions accrued.
    if entry.work.accrued_secs < minutes * 60 {
        entry.work = serve::usefulness::SessionWorkState {
            anchor_unix: Some(now - minutes * 60),
            accrued_secs: minutes * 60,
            last_event_unix: Some(now),
            stops: 0,
        };
    }
    all.insert(key, entry);
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// Seeds the sidecar as though THOR started tracking this project
/// `hours_ago` hours before now, through the production write of the Stop arm
/// (`usefulness::update_eval_debt_state`). Only the "no project at all" tests
/// use it: they check whether a no-project Stop touches the sidecar at all.
pub(crate) fn seed_tracking_since(store: &EventStore, db: &Path, project: Option<&str>, hours_ago: i64) {
    let since = serve::time::now_unix() - hours_ago * 3600;
    serve::usefulness::update_eval_debt_state(store, db, project, since);
}

/// A valid evaluation report of `project`, filed at unix time `seen` as far
/// as its transcript tells, and validated the way a Stop validates it. This is
/// the way to give the project a covering report at an exact instant:
/// `last_evaluation_seen` comes from the log and a Stop overwrites the
/// sidecar's copy with it. It is filed by an evaluating session of its own
/// (`EVALUATOR`), which saw none of the fixture's firings, so its frozen
/// judgement list is empty.
pub(crate) fn seed_valid_report(db: &Path, project: &str, seen: i64, id: &str) {
    let mut store = EventStore::open_existing(db).unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let report = serve::eval_filing::fixture::report(id, project, "fixture evaluation report");
    serve::eval_filing::fixture::valid_filing_at(&mut store, transcripts.path(), EVALUATOR, &report, "toolu_fixture_report", seen);
}

/// The evaluating session of the fixtures' reports (UUID-shaped: only such a
/// session has a transcript THOR reads).
pub(crate) const EVALUATOR: &str = "7a1e0c3a-0000-4000-8000-00000000e7a1";

/// An instant `usefulness::eval_report_covers` agrees still covers, relative
/// to the real "now", whatever hour the suite runs at.
///
/// It is four hours back because tests seed it next to
/// `seed_session_work(.., EVAL_REPEAT_WORK_MINUTES + 1)`, whose anchor is about
/// three hours back. `session_work_reset_needed` resets the accrual when a
/// report is seen after the anchor, so a shorter offset would zero the
/// accrual the test means to prove. Four hours clears the longest accrual
/// seeded here and stays inside `usefulness::EVAL_REPORT_COVERS_HOURS`.
pub(crate) fn recently_covered() -> i64 {
    serve::time::now_unix() - 4 * 3600
}

/// The mirror of `recently_covered`: an instant outside the covering window,
/// for the "does not cover any more" branch.
pub(crate) fn no_longer_covered() -> i64 {
    serve::time::now_unix() - (serve::usefulness::EVAL_WEEKLY_DAYS * 24 + 1) * 3600
}

/// Settles the judgement debt `declare_owed_items` creates by giving every id
/// a "useful" verdict, the "Judge what fired" step of `eval-command.example.md`
/// in miniature. A test that creates owed items for a project and then files
/// that project's evaluation report needs it: the filing gate refuses a live
/// `evaluation-report` while judgement debt remains
/// (`model::store::check_evaluation_report_filing`).
pub(crate) fn pay_down_judgement_debt(store: &mut EventStore, ids: &[String]) {
    for id in ids {
        serve::mark::record_useful(store, "fixture", "fixture", "fixture", "2026-09-17T00:00:00Z", id, None).unwrap();
    }
}

/// A live evaluation-report Report, tagged and scoped the way the last step of
/// `eval-command.example.md` writes it with `remember`. The write gate refuses
/// a Report with no project (except one exempt id), so it needs a real project.
pub(crate) fn declare_report(store: &mut EventStore, id: &str, project: &str) {
    let item = Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: "fixture evaluation report".to_string(),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec!["evaluation-report".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    // Filed through THOR's remember tool by the shared fixture, in an evaluating
    // session of its own with an empty frozen judgement list, and validated the
    // way the next Stop validates it.
    let transcripts = tempfile::tempdir().unwrap();
    serve::eval_filing::fixture::valid_filing(store, transcripts.path(), EVALUATOR, &item, "toolu_fixture_report");
}

/// The shape `ops::install::working_contract` seeds the real setup note as,
/// written out by hand because `serve/tests` has no dependency on `ops`.
pub(crate) fn declare_setup_note(store: &mut EventStore) {
    let item = Item {
        id: model::store::SETUP_NOTE_ID.to_string(),
        kind: Kind::Rule,
        text: "walk the owner through setup once, then retract this note".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec!["working-contract".to_string()],
        expires: None,
        key: None,
        falsifier: Some("this note is still served after the owner already answered".to_string()),
        check: None,
    };
    // Not "installer": that name is reserved for THOR itself and the store
    // refuses it from anything but the installer's own token.
    model::store::declare(store, "install", "install", "install-fixture", &item).unwrap();
}


