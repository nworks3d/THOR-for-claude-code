use super::*;

/// A comfortably-sized backlog for the message's own "N item(s) currently
/// owe a verdict here" context line - no longer tied to any threshold the
/// evaluation debt itself gates on (see this file's own module doc comment
/// for why the ceiling is gone).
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
        cmd.env("HOME", self.home.path());
        cmd.env("USERPROFILE", self.home.path());
        // The Stop starts the evaluation itself: these tests read what that Stop says.
        cmd.env(serve::eval_worker::PREPARE_ENV, "inline");
    }

    /// A real, empty directory with no marker and no `.git` anywhere above
    /// it (it lives under the OS temp directory, never inside this
    /// repository), so `project::resolve_project` reliably resolves it to
    /// `None` - the deliberate stand-in for "global", used instead of
    /// simply omitting `cwd` from a payload, which would instead inherit
    /// wherever `cargo test` itself was invoked from (inside this very
    /// repository, and so a REAL project). This is also the fixture for "no
    /// project at all", which is a checkout the evaluation debt must never
    /// speak in - see this file's own module doc comment.
    pub(crate) fn global_cwd(&self) -> PathBuf {
        let dir = self.home.path().join("no-project-cwd");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A real, empty directory carrying a `.thor-project` marker naming
    /// `project` - so a payload's own `cwd` resolves to a REAL, named
    /// project (`project::resolve_project`). Needed by every test that
    /// expects the evaluation debt to actually fire: `model::gate`'s
    /// ground 21 refuses a Report with no project at all except one exempt
    /// id, so "global" is not an option for those, and the debt itself
    /// never speaks for a checkout with no project regardless of whether a
    /// report is ever filed.
    pub(crate) fn project_dir(&self, project: &str) -> PathBuf {
        let dir = self.home.path().join("checkouts").join(project);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".thor-project"), format!("{project}\n")).unwrap();
        dir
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
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("isolated-serve");
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(format!("serve{}", std::env::consts::EXE_SUFFIX));
        let original = env!("CARGO_BIN_EXE_serve");
        let _ = std::fs::remove_file(&copy);
        if std::fs::hard_link(original, &copy).is_err() {
            std::fs::copy(original, &copy).unwrap();
        }
        copy
    })
}

pub(crate) fn run_hook(db: &Path, payload: &str, sandbox: &Sandbox) -> String {
    let mut cmd = Command::new(isolated_serve());
    cmd.arg("--db").arg(db).arg("hook").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    sandbox.apply(&mut cmd);
    let mut child = cmd.spawn().expect("spawn serve");
    let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
    let out = child.wait_with_output().expect("wait serve");
    assert!(out.status.success(), "the hook must always exit 0");
    assert!(out.stderr.is_empty(), "the hook must never write to stderr: {:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap()
}

/// A Stop payload with an EMPTY last assistant message (the Response Guard
/// has nothing to say), `stop_hook_active: false` (the FIRST Stop of a new
/// turn), and an explicit `cwd` - see this file's own module doc comment
/// for why every payload here names one deliberately.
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

/// The identical shape as `stop_payload`, except `stop_hook_active: true` -
/// Claude Code's own signal that a Stop hook already held this turn once
/// and this is a retry within the SAME turn. Needed by `does_not_block_
/// twice_in_the_same_turn` below: this debt relies entirely on `hook_once`'s
/// own top-of-`Stop`-arm handling of this flag (`bin/serve/hook_entry.rs`'s
/// `already_fired` branch) for its "at most once per turn" safety, adding
/// no second copy of the mechanism itself, so this is the one payload shape
/// that actually exercises it.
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

/// The same shape as `stop_payload`, plus `agent_id` - Claude Code's own
/// documented signal (per `payload_is_from_a_subagent`'s doc comment in
/// `serve/payload.rs`) that a Stop payload arrived from inside a Task-tool subagent
/// rather than the owner's own main session.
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

/// A `PreToolUse` payload from inside a subagent - the identical `agent_id`
/// signal as `subagent_stop_payload` above, on the event type the fifth
/// rewrite's own accrual (`usefulness::record_hook_event`) runs on
/// unconditionally, subagent or not (see that function's own doc comment).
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

/// Declares `n` never-judged rules, scoped to `project` (`None` for
/// global), and serves each one `AFTER` times under a throwaway fixture
/// session id, so all `n` sit in this checkout's own judgement debt - feeds
/// the evaluation debt's own message, "N item(s) currently owe a verdict
/// here", never a condition for it to speak any more. Returns the ids.
///
/// TARGET-BOUND, EACH ON ITS OWN UNIQUE COMMAND ANCHOR - never `Binding::
/// Always`, since `judgement_debt_counts` (and so this debt's own owed
/// count) excludes pinned items an all-pinned fixture here
/// would silently stop testing the evaluation debt at all. A `Command`
/// target, not `Path`: ground 19 (`model::gate`) refuses a GLOBAL item
/// anchored at a source file, and a unique value per item (rather than one
/// shared anchor) keeps every one of them clear of `model::item::MAX_ITEMS`
/// crowding regardless of how large `n` is.
///
/// NEVER SERVED UNDER A REAL SESSION ID HERE - only under the throwaway
/// "fixture" one, which feeds the OWED COUNT (`judgement_debt_counts`,
/// unscoped by session) but is never anyone's `served_ids_in_session`. A
/// test that also needs THIS session to have accrued work in the project
/// uses `seed_session_work` below instead of serving one of these owed
/// items directly - serving an OWED item under the real session would also
/// satisfy `judgement_debt`'s own per-item "seen" filter and make it a
/// second, unwanted contender for most of the tests below.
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
        // Decided by THOR's trial (a note): the teeth question
        // asks about every rule without a verdict, whatever its weight, and
        // these fixtures are about the judgement and evaluation debts.
        serve::teeth::fixture::decide(store, &id);
        for i in 0..AFTER {
            serve::deliver::record_delivery_with_trigger(store, &serve::deliver::nth_session("fixture", i), "fixture", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(&id), Some("git push origin main"));
        }
        ids.push(id);
    }
    ids
}

/// Seed this (project, session) pair's own accrued-work sidecar entry
/// directly, with `minutes` worth of work already accrued - the fifth
/// rewrite's own fixture lever (`serve::usefulness`'s own
/// "evaluation debt" section), replacing the retired `serve_marker_in_
/// session`/`serve_marker_in_session_minutes_ago` (which drove the OLD
/// mechanism, a wall-clock timestamp on an `item_served` event) now that
/// "how long has this session worked here" comes from hook-event accrual
/// (`serve::usefulness::SessionWorkState`/`record_hook_event`) instead.
///
/// THE ANCHOR IS BUILT FROM THE LITERAL "now" this process reads right now,
/// `minutes` in the past - safe (seventh rewrite,
/// `serve::usefulness`'s own "evaluation debt" section) in a way it was not
/// before: `accrue_session_work` (unlike a plain `last_evaluation_seen`
/// comparison) re-derives its own answer from a FRESH wall-clock read
/// inside the real hook subprocess, so a seed built from literal "now"
/// minus `minutes` could land on a DIFFERENT UTC calendar day
/// than the subprocess's own "now" whenever a test happened to run within
/// `minutes` of real UTC midnight - measured directly: this test suite
/// failed exactly this way when run at 00:25 UTC, seeding "90 minutes ago"
/// one calendar day before the subprocess's own clock read moments later,
/// which `session_work_reset_needed` would read as a new-day reset,
/// silently zeroing the very accrual the test meant to prove. That rule is
/// gone: `session_work_reset_needed` no longer reads a calendar day at all,
/// only whether there is an anchor yet and whether a newer report was seen,
/// so there is no boundary left here to dodge and the elaborate "pin at
/// noon UTC" workaround is not needed along with
/// it.
///
/// A seed `last_event_unix` that lands slightly in the FUTURE relative to
/// the real subprocess's own clock (a few milliseconds of test overhead) is
/// harmless: `accrue_session_work` only ever ADDS a gap when it is positive
/// and under `EVAL_PAUSE_MINUTES`, so a negative gap just leaves the seeded
/// total untouched, which is exactly what a fixture asking for an EXACT
/// accrued total needs anyway.
///
/// Reads the sidecar first and merges in, rather than overwriting the whole
/// file, so another session's own accrual for the same project is never
/// clobbered.
pub(crate) fn seed_session_work(db: &Path, project: Option<&str>, session_id: &str, minutes: i64) {
    seed_session_work_with_risk(db, project, session_id, minutes, 0, false);
}

/// The identical fixture as `seed_session_work` above, plus the two risk
/// counters the sixth rewrite added to `SessionWorkState` - see
/// `serve::usefulness`'s own "the repeat's own risk" doc comment. Needed by
/// every test proving a REPEAT ask actually fires: accrued time alone is no
/// longer enough, so `seed_session_work`'s own all-default risk (0, false)
/// would silently stay silent for any of those.
pub(crate) fn seed_session_work_with_risk(db: &Path, project: Option<&str>, session_id: &str, minutes: i64, edits_since_test: u32, compacted_since_anchor: bool) {
    seed_session_work_bare(db, project, session_id, minutes, edits_since_test, compacted_since_anchor);
    if let Some(project) = project {
        listed_item(db, project);
    }
}

/// One rule owing a verdict, so the project's evaluation has something on its list: an evaluation with nothing on any list is settled by THOR itself and holds no turn. Declared once per project.
pub(crate) fn listed_item(db: &Path, project: &str) {
    let mut store = EventStore::new(db).unwrap();
    if model::store::show(&store, &format!("owed-{project}-00")).is_ok() {
        return;
    }
    let ids = declare_owed_items(&mut store, 1, Some(project));
    let _ = ids;
}

/// The sidecar seeding alone, with nothing on the project's lists.
pub(crate) fn seed_session_work_bare(db: &Path, project: Option<&str>, session_id: &str, minutes: i64, edits_since_test: u32, compacted_since_anchor: bool) {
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
            edits_since_test,
            compacted_since_anchor,
            // A session that worked here this long has ended a turn here
            // before: its first Stop in the project is never held (Q10).
            stops: 1,
        },
    );
    // The project's own clock: never below what any one of
    // its sessions accrued, so a seeded session carries the project with it.
    if entry.work.accrued_secs < minutes * 60 {
        entry.work = serve::usefulness::SessionWorkState {
            anchor_unix: Some(now - minutes * 60),
            accrued_secs: minutes * 60,
            last_event_unix: Some(now),
            edits_since_test,
            compacted_since_anchor,
            stops: 0,
        };
    }
    all.insert(key, entry);
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// Seed the sidecar as though THOR started tracking this project
/// `hours_ago` hours before the real "now" - drives the sidecar-backed
/// `tracking_since` field (retired from the predicate itself, still
/// written - see `usefulness`'s own "evaluation debt" section, fourth
/// rewrite) through the exact same production write `bin/serve.rs`'s Stop
/// arm itself uses (`usefulness::update_eval_debt_state`). Kept only for
/// the "no project at all" tests below, which care about whether the
/// sidecar is touched AT ALL by a no-project Stop, never about which
/// particular field a pre-existing entry happens to carry.
pub(crate) fn seed_tracking_since(store: &EventStore, db: &Path, project: Option<&str>, hours_ago: i64) {
    let since = serve::time::now_unix() - hours_ago * 3600;
    serve::usefulness::update_eval_debt_state(store, db, project, since);
}

/// A VALID evaluation report of `project`, filed at unix time `seen` as far
/// as its transcript tells, and validated the way a Stop validates it (step
/// 16) - the only way to give the project a covering report at an exact
/// instant: `last_evaluation_seen` comes from the log, and a
/// Stop overwrites whatever the sidecar says with it. Filed by an evaluating
/// session of its own (`EVALUATOR`), which saw none of the fixture's
/// firings, so its frozen judgement list is empty.
pub(crate) fn seed_valid_report(db: &Path, project: &str, seen: i64, id: &str) {
    let mut store = EventStore::open_existing(db).unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let report = serve::eval_filing::fixture::report(id, project, "fixture evaluation report");
    serve::eval_filing::fixture::valid_filing_at(&mut store, transcripts.path(), EVALUATOR, &report, "toolu_fixture_report", seen);
}

/// The evaluating session of the fixtures' reports (UUID-shaped: only such a
/// session has a transcript THOR reads).
pub(crate) const EVALUATOR: &str = "7a1e0c3a-0000-4000-8000-00000000e7a1";

/// An instant `usefulness::eval_report_covers` will always agree still
/// covers, relative to the real "now" - regardless of what wall-clock hour
/// the test suite happens to run at. Replaces the retired
/// `start_of_today_utc` (seventh rewrite the UTC calendar day
/// it measured against is gone).
///
/// FOUR HOURS, NOT ONE - MEASURED WHY. Several tests in this file seed this
/// alongside `seed_session_work_with_risk(..., serve::usefulness::
/// EVAL_REPEAT_WORK_MINUTES + 1, ...)`, whose own anchor lands
/// `EVAL_REPEAT_WORK_MINUTES + 1` (181) minutes - about three hours - before
/// "now". `session_work_reset_needed` resets the accrual the instant a
/// report is seen AFTER that anchor (`last_evaluation_seen` strictly later
/// than `anchor_unix`), so an offset shorter than the accrual it is paired
/// with silently zeroes the very accrual the test means to prove: measured
/// directly, one hour here against a three-hour accrual reset it to zero
/// and turned a "fires" test into a false silence with no visible error
/// beyond the eventual assertion failure. Four hours clears the longest
/// accrual this file seeds with room to spare, while staying comfortably
/// inside the 16-hour window.
pub(crate) fn recently_covered() -> i64 {
    serve::time::now_unix() - 4 * 3600
}

/// The mirror of `recently_covered` above: an instant safely OUTSIDE
/// `usefulness::EVAL_REPORT_COVERS_HOURS`, so a fixture can prove the "does
/// not cover any more" branch regardless of wall-clock time.
pub(crate) fn no_longer_covered() -> i64 {
    serve::time::now_unix() - (serve::usefulness::EVAL_WEEKLY_DAYS * 24 + 1) * 3600
}

/// Settles the judgement debt `declare_owed_items` creates, by giving every
/// id it returns a plain "useful" verdict - the "Judge what fired" step of
/// `eval-command.example.md`, in miniature. Needed by any
/// test that both creates owed items for a project AND then files that
/// SAME project's evaluation report: `model::store`'s own evaluation-filing
/// gate now refuses to declare a live `evaluation-report` while real
/// judgement debt remains, so `declare_report` below would otherwise be
/// refused for the exact reason this whole rebuild exists - see that
/// gate's own doc comment (`model::store::check_evaluation_report_filing`).
pub(crate) fn pay_down_judgement_debt(store: &mut EventStore, ids: &[String]) {
    for id in ids {
        serve::mark::record_useful(store, "fixture", "fixture", "fixture", "2026-09-17T00:00:00Z", id, None).unwrap();
    }
}

/// A live evaluation-report Report, correctly tagged and scoped - the exact
/// shape `eval-command.example.md`'s own final step now writes with
/// `remember`. `model::gate`'s ground 21 refuses a Report with no project
/// at all (except one exempt id), so this always needs a real project.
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
    // Filed the way Claude Code files one: through THOR's remember
    // tool, for a quiet evaluation of the project, by the shared fixture -
    // in an evaluating session of its own, which saw none of the fixture's
    // firings (its frozen judgement list is empty) - and validated the way
    // the next Stop validates it.
    let transcripts = tempfile::tempdir().unwrap();
    serve::eval_filing::fixture::valid_filing(store, transcripts.path(), EVALUATOR, &item, "toolu_fixture_report");
}

/// The exact shape `ops::install::working_contract` seeds the real setup
/// note as - written out by hand (`serve/tests` has no dependency on `ops`) -
/// copied from `setup_debt_stop_hook.rs`'s own `declare_setup_note` for the
/// regression test below, which needs setup_debt to still fire first.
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

// ------------------------------------------------------------- fires
//
// Every test below is scoped to a REAL project (`Sandbox::project_dir`),
// never `Sandbox::global_cwd`: a checkout with no project can never file
// the report that would silence this debt, so it must never be asked in
// the first place - see the "silences: no project at all" section below.
