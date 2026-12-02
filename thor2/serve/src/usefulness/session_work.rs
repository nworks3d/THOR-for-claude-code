use super::*;

/// How many Edit/Write/NotebookEdit calls on a non-doc file, since the last
/// test or build command, are enough to count as a risk on their own - see
/// `HookEventKind::UntestedEdit`/`SessionWorkState::edits_since_test`. Three,
/// not one: a single edit is routine and would make the repeat fire on
/// almost any three-hour stretch of real work, which is exactly the
/// unconditional-repeat defect this rewrite exists to close; three in a row
/// with no test or build run in between is a real pattern, not noise.
pub const EVAL_REPEAT_MIN_UNTESTED_EDITS: u32 = 3;

/// Commands that reset `SessionWorkState::edits_since_test` back to zero when
/// they appear in a Bash/PowerShell call's own command text - matched as a
/// plain substring (`str::contains`), deliberately: a real invocation carries
/// flags, a working directory change, output redirection and the rest around
/// the bare runner name, and a substring match catches all of that without
/// ever having to parse a shell command line. Read generically off whichever
/// tool call carries a `command` field at all (`absent_guard::
/// proposed_command`'s own stance, "nothing here hard-codes that name") - a
/// `Bash` tool and a `PowerShell` tool alike, on whichever platform the
/// session happens to run on.
///
/// A NAMED CONSTANT LIST, not a config file or a per-project setting: THOR
/// itself works across many of the owner's own projects, of several
/// different languages and build tools, so this stays generic rather than
/// tuned to any one of them - unrelated to, and deliberately not shared
/// with, `eval-command.example.md`'s own narrower `allowed-tools` list (the
/// commands THAT file pre-approves for running THIS evaluation routine
/// itself, a Rust workspace's own subset of this list).
pub const EVAL_TEST_RUNNER_COMMANDS: &[&str] =
    &["cargo test", "cargo build", "npm test", "npm run test", "npm run verify", "node --test", "pytest", "python -m pytest", "python -m unittest", "python3 -m unittest", "py -m unittest", "py -3 -m unittest", "-m unittest", "pio run", "pio test", "make test", "go test", "dotnet test"];

/// File extensions an Edit/Write/NotebookEdit call never counts toward
/// `edits_since_test` for, even with no test or build run since - prose and
/// documentation carry no behaviour a test could ever catch failing, so
/// editing one is not the risk this counter exists to flag.
pub(crate) const EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS: &[&str] = &[".md", ".txt", ".rst"];

/// What one hook event means for the two risk counters above - decided once,
/// at the call site in `bin/serve/hook_inner.rs` where the raw JSON payload is still in
/// scope (`classify_hook_event` below), so `accrue_session_work` itself never
/// needs to know Claude Code's own payload shape, only this closed
/// vocabulary. `Copy`: cheap enough, and passed by value everywhere it is
/// used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEventKind {
    /// An Edit, Write or NotebookEdit call on a file whose extension is not
    /// in `EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS`.
    UntestedEdit,
    /// A Bash/PowerShell-style call whose own command text contains one of
    /// `EVAL_TEST_RUNNER_COMMANDS`.
    TestRun,
    /// A `SessionStart` whose own `source` field reads `"compact"`.
    CompactStart,
    /// Everything else - contributes to the accrued-work clock only, neither
    /// risk counter moves.
    Other,
}

/// The pure classification `bin/serve/hook_inner.rs` calls once per hook event, straight
/// off the raw payload fields it already has in scope, before ever touching
/// `accrue_session_work`/`record_hook_event` below - see `HookEventKind`'s
/// own doc comment for why this stays a plain function of a few borrowed
/// strings rather than the whole `serde_json::Value` payload: a pure function
/// of plain fields is unit-testable with no fixture JSON at all.
///
/// ORDER OF CHECKS: a compaction is decided first and returns immediately -
/// `event_name`/`source` are meaningless for a PreToolUse-shaped payload, so
/// there is no ambiguity to break here. A command matching a test/build
/// runner wins over the untested-edit check below it on purpose, though in
/// practice the two can never both be true of the same real Claude Code
/// payload anyway (a Bash/PowerShell call carries a `command` and no
/// `file_path`; an Edit/Write/NotebookEdit call carries a `file_path` and no
/// `command` - the identical non-overlap `bin/serve.rs`'s own command-guard
/// doc comment already notes for the same two shapes).
pub fn classify_hook_event(event_name: &str, tool_name: &str, file_path: Option<&str>, command: Option<&str>, source: Option<&str>) -> HookEventKind {
    if event_name == "SessionStart" && source == Some("compact") {
        return HookEventKind::CompactStart;
    }
    if let Some(command) = command {
        if EVAL_TEST_RUNNER_COMMANDS.iter().any(|runner| command.contains(runner)) {
            return HookEventKind::TestRun;
        }
    }
    if matches!(tool_name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
        if let Some(file_path) = file_path {
            if !EVAL_UNTESTED_EDIT_EXEMPT_EXTENSIONS.iter().any(|ext| file_path.ends_with(ext)) {
                return HookEventKind::UntestedEdit;
            }
        }
    }
    HookEventKind::Other
}

/// One session's own running account of ACCRUED WORK inside one project -
/// see this section's own doc comment, fifth rewrite, for the whole story.
/// Lives inside that project's `ProjectEvalState`, keyed by session id
/// (`ProjectEvalState::sessions`), since the obligation this backs is
/// always asked of ONE session at a time, never the project as a whole.
///
/// `#[serde(default)]` on every field, the same stance `ProjectEvalState`
/// itself already takes: a sidecar written before this field existed at all
/// must still parse, reading a session it has never heard of as the
/// all-default "no work accrued yet" state rather than a parse failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionWorkState {
    /// When this accrual period started - `None` before this (project,
    /// session) pair has ever seen a hook event. Reset to `Some(now)`
    /// alongside `accrued_secs` by `session_work_reset_needed`/`accrue_
    /// session_work` below; otherwise left exactly as it was, the same
    /// "set once, moves only on a reset" shape `tracking_since` above uses.
    #[serde(default)]
    pub anchor_unix: Option<i64>,
    /// Seconds of work accrued since `anchor_unix` - the sum of every gap
    /// between two consecutive hook events of this exact (project, session)
    /// pair that was itself under `EVAL_PAUSE_MINUTES`. Never decreases
    /// except by a full reset back to zero.
    #[serde(default)]
    pub accrued_secs: i64,
    /// The instant of the most recent hook event this (project, session)
    /// pair was seen at - the basis `accrue_session_work` measures its next
    /// gap from. Distinct from `anchor_unix`: this one moves on EVERY event,
    /// reset or not, while `anchor_unix` only ever moves on a reset.
    #[serde(default)]
    pub last_event_unix: Option<i64>,
    /// How many Edit/Write/NotebookEdit calls on a non-doc file have fired
    /// since `anchor_unix`, minus whichever of those a test or build command
    /// has since cancelled out - see `HookEventKind::UntestedEdit`/`TestRun`
    /// and this section's own "the repeat's own risk" doc comment. Reset to
    /// zero by the same full reset that zeroes `accrued_secs` (a new UTC day,
    /// or a new evaluation report), AND independently by a test/build
    /// command that changes nothing else about this state.
    #[serde(default)]
    pub edits_since_test: u32,
    /// Whether a `SessionStart` with `"source": "compact"` has arrived for
    /// this session since `anchor_unix` - see `HookEventKind::CompactStart`.
    /// Sticky once true (a compaction earlier in this same anchor period is
    /// still a real risk now), reset only by the same full reset that zeroes
    /// `accrued_secs`.
    #[serde(default)]
    pub compacted_since_anchor: bool,
    /// How many main-session Stops of this session were seen in this project
    /// Survives every reset: it counts Stops, not work. Always 0 in the
    /// project clock (`ProjectEvalState::work`). A sidecar copy any local
    /// process can write, so the Stop also asks the session's transcript
    /// whether an earlier turn ended in the project (`attest::earlier_turn_in`).
    #[serde(default)]
    pub stops: u32,
}

/// Whether `session`'s own accrual must restart rather than fold one more
/// gap onto what it already carries - see this section's own doc comment,
/// fifth rewrite. Two cases, both "start over": no event has ever been seen
/// for this (project, session) pair (`anchor_unix` is `None`); or a newer
/// evaluation report has been seen for the project than this accrual period
/// ever accounted for (`last_evaluation_seen` strictly later than
/// `anchor_unix` - a report seen BEFORE this period began was already the
/// reason for the reset that started it, most recently).
///
/// NO LONGER TAKES `now_unix`, AND NO LONGER RESETS ON A CALENDAR-DAY
/// CROSSING - (seventh rewrite, this section's own doc
/// comment) alongside `eval_done_today`/`crate::time::same_utc_day`, which
/// this does not call for that clause. `eval_report_covers`'s own
/// rolling window has no midnight to cross in the first place, so there is
/// no longer an instant "a fresh `EVAL_FIRST_WORK_MINUTES` ask becomes
/// possible again" tied to the calendar for this to chase - only the two
/// cases above ever restart the accrual now. This also retired the elaborate
/// "pin the fixture at noon UTC" workaround `serve/tests/evaluation_debt_
/// stop_hook.rs`'s own `seed_session_work_with_risk` needed for the old
/// clause: measured there, a fixture built from literal "now" could land on
/// a different UTC day than the real hook subprocess's own clock read
/// moments later when a test happened to run within the fixture's own
/// minutes of real UTC midnight, so `seed_session_work_with_risk` had to
/// dodge the boundary instead of just using "now" - a race that no longer
/// exists once nothing here reads a calendar day at all.
pub(crate) fn session_work_reset_needed(session: &SessionWorkState, last_evaluation_seen: Option<i64>) -> bool {
    match session.anchor_unix {
        None => true,
        Some(anchor) => last_evaluation_seen.is_some_and(|seen| seen > anchor),
    }
}

/// One hook event's worth of work, folded onto `session`'s own running
/// total - the pure heart of the accrual (see this section's own doc
/// comment, fifth rewrite). A reset (`session_work_reset_needed` above)
/// discards whatever was accrued before it outright and starts a fresh
/// anchor at `now_unix`, contributing no gap of its own - there is no
/// honest "previous event" to measure against once the period it belonged
/// to is over. Otherwise, the gap since `session.last_event_unix` (`now_
/// unix` itself when this pair has an anchor but, oddly, no recorded event -
/// never observed in practice, since a reset always sets both together; the
/// safe "no gap" fallback rather than a panic) is real work when it is
/// under `EVAL_PAUSE_MINUTES` and is added in full; at or over it, it is a
/// pause and adds nothing - though `last_event_unix` still moves forward to
/// `now_unix` regardless, so a LATER short gap is never measured against a
/// stale instant from before the pause (the defect a naive "only update on
/// a write" version would have - see `record_hook_event`'s own doc comment
/// on the write throttle for why that one is safe and this one would not
/// be). A negative gap (clock skew) is clamped to zero, never subtracted.
///
/// `event` (sixth rewrite - see this section's own "the repeat's
/// own risk" doc comment) folds onto the two risk counters the identical way
/// a reset already folds onto `accrued_secs`: a reset discards them outright,
/// then this same event's own kind seeds the fresh period (an `UntestedEdit`
/// that itself triggered a reset still counts as the period's first edit;
/// nothing else does). Otherwise: `UntestedEdit` adds one to `edits_since_
/// test`, `TestRun` drops it straight back to zero, `CompactStart` sets
/// `compacted_since_anchor` (sticky - never cleared by anything but a reset),
/// and `Other` touches neither.
pub fn accrue_session_work(session: &SessionWorkState, now_unix: i64, last_evaluation_seen: Option<i64>, event: HookEventKind) -> SessionWorkState {
    if session_work_reset_needed(session, last_evaluation_seen) {
        return SessionWorkState {
            anchor_unix: Some(now_unix),
            accrued_secs: 0,
            last_event_unix: Some(now_unix),
            edits_since_test: u32::from(event == HookEventKind::UntestedEdit),
            compacted_since_anchor: event == HookEventKind::CompactStart,
            stops: session.stops,
        };
    }
    let gap = now_unix - session.last_event_unix.unwrap_or(now_unix);
    let add = if (0..EVAL_PAUSE_MINUTES * 60).contains(&gap) { gap } else { 0 };
    let edits_since_test = match event {
        HookEventKind::UntestedEdit => session.edits_since_test + 1,
        HookEventKind::TestRun => 0,
        HookEventKind::CompactStart | HookEventKind::Other => session.edits_since_test,
    };
    SessionWorkState {
        anchor_unix: session.anchor_unix,
        accrued_secs: session.accrued_secs + add,
        last_event_unix: Some(now_unix),
        edits_since_test,
        compacted_since_anchor: session.compacted_since_anchor || event == HookEventKind::CompactStart,
        stops: session.stops,
    }
}
