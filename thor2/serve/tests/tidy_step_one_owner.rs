//! The tidy step belongs to ONE conversation. Field finding: a conversation
//! prepared for another subject was held for the same step, so two
//! conversations were held at once. Only the owner is held; any other
//! conversation gets at most one plain line and is never held; an owner quiet
//! for 30 minutes is taken over; and the owner cannot leave without the
//! evidence (the person's answer plus THOR's own tidy record).
//! Isolated: HOME and USERPROFILE point at a throwaway folder.

mod common;
#[path = "common/hook.rs"]
mod hook;
#[path = "common/setup_note.rs"]
mod setup_note;
#[path = "common/transcript_lines.rs"]
mod transcript_lines;
use transcript_lines::{assistant, inventory_call, person as typed, tool_call};

use model::store::ORDER_NOTE_ID;
use std::path::PathBuf;
use thor_core::event_store::EventStore;

const A: &str = "aaaaaaaa-2222-3333-4444-555555555555";
const B: &str = "bbbbbbbb-2222-3333-4444-555555555555";

struct Fx {
    root: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let f = Self { root: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(f.projects().join("enc")).unwrap();
        // The folder belongs to no project; the ask to move is not what these tests are about.
        std::fs::write(f.root.path().join(NO_PROJECT_ASK_MODE_FILE), "{\"mode\": \"off\"}").unwrap();
        let mut store = EventStore::new(&f.db()).unwrap();
        setup_note::declare_answered_setup(&mut store);
        f
    }
    fn db(&self) -> PathBuf {
        self.root.path().join("thor.db")
    }
    fn projects(&self) -> PathBuf {
        self.root.path().join(".claude").join("projects")
    }
    fn transcript(&self, session: &str) -> PathBuf {
        self.projects().join("enc").join(format!("{session}.jsonl"))
    }
    fn write(&self, session: &str, lines: &[String]) {
        std::fs::write(self.transcript(session), lines.join("\n") + "\n").unwrap();
        // The owner typed each of his messages: the hook recorded each prompt (`serve::prompt_record`).
        for text in lines.iter().filter_map(|l| serve::attest::owner_text(l)) {
            serve::prompt_record::record(&self.db(), session, &text, 0);
        }
    }
    /// What the Stop hook of `session` printed (`Null` when nothing); `retry` is Claude Code's
    /// own `stop_hook_active`, true when the turn is a retry of one the hook held.
    fn stop_with(&self, session: &str, retry: bool) -> serde_json::Value {
        let payload = serde_json::json!({
            "hook_event_name": "Stop", "session_id": session, "stop_hook_active": retry, "last_assistant_message": "",
            "transcript_path": self.transcript(session).display().to_string(), "cwd": self.root.path().display().to_string(),
        });
        hook::hook(&self.db()).home(self.root.path()).env_remove("CLAUDE_CODE_ENTRYPOINT").run(payload).json_ok()
    }
    fn stop(&self, session: &str) -> serde_json::Value {
        self.stop_with(session, false)
    }
    fn live(&self) -> bool {
        let store = EventStore::open_existing(&self.db()).unwrap();
        model::store::show(&store, ORDER_NOTE_ID).is_ok()
    }
}

fn person(at: &str, text: &str) -> String {
    typed(at, text, None)
}

fn setup_call(at: &str) -> String {
    tool_call(at, None, "mcp__thor__remember", serde_json::json!({"id":"owner-setup-answers","kind":"report","text":"Setup finished."}))
}

/// A conversation whose welcome was answered (the first-session setup ran in it), no proposal yet.
fn welcome_answered() -> Vec<String> {
    vec![
        person("2026-03-02T10:00:00Z", "Help me with my CV"),
        assistant("2026-03-02T10:01:00Z", "Welcome. Shall I set it up like this?", None),
        person("2026-03-02T10:02:00Z", "yes"),
        setup_call("2026-03-02T10:02:30Z"),
    ]
}

/// A conversation with nothing to do with the setup (for example one prepared for another subject).
fn no_stake() -> Vec<String> {
    vec![
        person("2026-03-02T10:00:00Z", "Plan my kitchen"),
        assistant("2026-03-02T10:01:00Z", "Sure.", None),
        person("2026-03-02T10:02:00Z", "ok"),
    ]
}

/// The same conversation after the held turn ran the inventory and showed its
/// proposal, with the person's answer still to come.
fn proposal_shown() -> Vec<String> {
    let mut lines = welcome_answered();
    lines.push(inventory_call("2026-03-02T10:03:00Z", None));
    lines.push(assistant("2026-03-02T10:04:00Z", "Proposal:\n1. CV and job hunting\nShall I do it? Say yes.", None));
    lines
}

/// What the owner's session counts as quiet: the idle window and one minute more, in seconds.
const QUIET_SECONDS: i64 = (model::store::EVALUATION_IDLE_MINUTES as i64 + 1) * 60;

/// Sidecar files beside the store that the take-over reads (their names are private to `serve`).
const WAITING_FILE: &str = "order-waiting.json";
const NO_PROJECT_ASK_MODE_FILE: &str = "no-project-ask-mode.json";

fn blocked(v: &serde_json::Value) -> bool {
    v["decision"] == "block"
}

fn say(v: &serde_json::Value) -> String {
    v["systemMessage"].as_str().unwrap_or_default().to_string()
}

#[test]
fn only_the_owner_is_held_and_the_other_conversation_gets_one_line() {
    let f = Fx::new();
    f.write(A, &welcome_answered());
    f.write(B, &no_stake());

    let first = f.stop(A);
    assert!(blocked(&first), "the first conversation held for the step owns it: {first}");
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().session, A);

    let second = f.stop(B);
    assert!(!blocked(&second), "a second conversation is never held for the same step: {second}");
    assert!(say(&second).contains("Another conversation is finishing the last setup step"), "{second}");
    assert!(!say(&second).contains(A) && !say(&second).contains("minute"), "no session id and no changing minutes: {second}");
    // Across many turns the line comes once per conversation, never again.
    for turn in 0..6 {
        let again = f.stop(B);
        assert!(!blocked(&again) && !say(&again).contains("Another conversation"), "turn {turn}: {again}");
    }

    // The owner is still held: nothing was settled by the other conversation.
    assert!(blocked(&f.stop(A)));
    assert!(f.live());
}

#[test]
fn a_quiet_owner_is_taken_over_after_thirty_minutes() {
    let f = Fx::new();
    f.write(A, &welcome_answered());
    f.write(B, &no_stake());
    assert!(blocked(&f.stop(A)));
    // Quiet past the idle window: the owner's last sign of life on file is that old, and the log holds none.
    let mut owner = serve::order_earlier::owner_on_file(&f.db()).unwrap();
    owner.seen_unix -= QUIET_SECONDS;
    std::fs::write(f.root.path().join(serve::order_earlier::OWNER_FILE), serde_json::to_string(&owner).unwrap()).unwrap();
    let store = EventStore::open_existing(&f.db()).unwrap();
    assert!(
        serve::usefulness::session_idle_minutes(&store, A, serve::time::now_unix(), model::store::EVALUATION_IDLE_MINUTES).is_none(),
        "fixture sanity: the owner left no recent trace on the log"
    );
    drop(store);

    let taken = f.stop(B);
    assert!(blocked(&taken), "the next conversation that ends a turn becomes the owner: {taken}");
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().session, B);
    // B owns it with no stake only as a fallback: A, which has a stake, takes it back at once.
    assert!(blocked(&f.stop(A)));
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().session, A);
    assert!(!blocked(&f.stop(B)));
}

#[test]
fn the_owner_cannot_leave_without_the_evidence_and_the_persons_answer() {
    let f = Fx::new();
    let mut lines = proposal_shown();
    f.write(A, &lines);
    f.write(B, &no_stake());
    assert!(!blocked(&f.stop(A)), "a proposal waiting for the answer ends the turn");
    lines.push(person("2026-03-02T10:05:00Z", "ja"));
    f.write(A, &lines);
    // The person said yes but nothing was carried out: the owner stays held, again and again.
    assert!(blocked(&f.stop(A)));
    assert!(blocked(&f.stop(A)));
    // The other conversation cannot settle it either.
    assert!(!blocked(&f.stop(B)));
    assert!(f.live());
    // THOR's own tidy record after the answer lets the owner go, and the note is retracted.
    {
        let mut store = EventStore::open_existing(&f.db()).unwrap();
        model::store::record_order_evidence(&mut store, "tidy", serde_json::json!({"folders": ["x"], "moved": 0, "refused": 0})).unwrap();
    }
    assert!(!blocked(&f.stop(A)));
    assert!(!f.live());
}

/// The step follows the proposal. B was held first and owns the step; the
/// proposal is shown in A (the person answered there and the tidy ran): A takes
/// the step as soon as its proposal is seen, and the judgement settles it for
/// both conversations, so B is released too.
#[test]
fn the_step_follows_the_proposal_and_settles_for_every_conversation() {
    let f = Fx::new();
    f.write(B, &welcome_answered());
    assert!(blocked(&f.stop(B)), "B is held first and owns the step");
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().session, B);

    let mut lines = proposal_shown();
    f.write(A, &lines);
    assert!(!blocked(&f.stop(A)), "a proposal waiting for the answer ends the turn");
    let owner = serve::order_earlier::owner_on_file(&f.db()).unwrap();
    assert_eq!((owner.session.as_str(), owner.rank), (A, serve::order_earlier::RANK_PROPOSED), "ownership moved to the conversation that showed the proposal");
    // B is no longer held: it gets the plain line.
    let line = f.stop(B);
    assert!(!blocked(&line) && say(&line).contains("Another conversation"), "{line}");

    // The person answers in A and the tidy runs: settled in A, and B is free for good.
    lines.push(person("2026-03-02T10:05:00Z", "ja"));
    f.write(A, &lines);
    {
        let mut store = EventStore::open_existing(&f.db()).unwrap();
        model::store::record_order_evidence(&mut store, "tidy", serde_json::json!({"folders": ["x"], "moved": 0, "refused": 0})).unwrap();
    }
    assert!(!blocked(&f.stop(A)));
    assert!(!f.live());
    assert!(!blocked(&f.stop(B)));
}

/// An owner whose last-seen time lies in the future (a clock set back) is taken
/// over once it is quiet, not later.
#[test]
fn an_owner_time_in_the_future_does_not_delay_the_take_over() {
    let f = Fx::new();
    f.write(A, &welcome_answered());
    f.write(B, &no_stake());
    assert!(blocked(&f.stop(A)));
    let mut owner = serve::order_earlier::owner_on_file(&f.db()).unwrap();
    owner.seen_unix = serve::time::now_unix() + 10 * 24 * 3600;
    std::fs::write(f.root.path().join(serve::order_earlier::OWNER_FILE), serde_json::to_string(&owner).unwrap()).unwrap();
    // Still alive by the clamp (seen counts as now): B is not held.
    assert!(!blocked(&f.stop(B)));
    // Quiet for good: clamped to now, then aged past the idle window, it is taken over.
    let store = EventStore::open_existing(&f.db()).unwrap();
    assert!(serve::usefulness::session_idle_minutes(&store, A, serve::time::now_unix(), model::store::EVALUATION_IDLE_MINUTES).is_none());
    drop(store);
    let (now, aged) = (serve::time::now_unix(), QUIET_SECONDS);
    let mut owner = serve::order_earlier::owner_on_file(&f.db()).unwrap();
    owner.seen_unix = now - aged;
    std::fs::write(f.root.path().join(serve::order_earlier::OWNER_FILE), serde_json::to_string(&owner).unwrap()).unwrap();
    assert!(blocked(&f.stop(B)));
}

/// A second conversation, with nothing to do with the setup, ends a turn
/// BEFORE the first conversation was ever held. It must never be held. The first,
/// once it has its stake, is held and settles. And if no conversation with a stake
/// has been active for 30 minutes, the next one that asks may own the step.
#[test]
fn a_conversation_without_a_stake_is_never_held_first_and_the_fallback_comes_after_thirty_minutes() {
    let f = Fx::new();
    f.write(B, &no_stake());
    // B ends turns first, twice: never held, and at most one plain line.
    let first = f.stop(B);
    assert!(!blocked(&first), "no stake, nobody owns the step yet: {first}");
    assert!(say(&first).contains("Another conversation"), "{first}");
    assert!(!blocked(&f.stop(B)));
    assert!(serve::order_earlier::owner_on_file(&f.db()).is_none(), "a conversation without a stake owns nothing");

    // A (the welcome ran there) ends its turn: it owns the step and is held, and B stays free.
    f.write(A, &welcome_answered());
    assert!(blocked(&f.stop(A)));
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().session, A);
    assert!(!blocked(&f.stop(B)));

    // A shows the proposal, the person says yes and the tidy runs: settled for everybody.
    let mut lines = proposal_shown();
    lines.push(person("2026-03-02T10:05:00Z", "ja"));
    f.write(A, &lines);
    {
        let mut store = EventStore::open_existing(&f.db()).unwrap();
        model::store::record_order_evidence(&mut store, "tidy", serde_json::json!({"folders": ["x"], "moved": 0, "refused": 0})).unwrap();
    }
    assert!(!blocked(&f.stop(A)));
    assert!(!f.live());
}

#[test]
fn the_fallback_lets_a_conversation_without_a_stake_own_the_step_after_thirty_quiet_minutes() {
    let f = Fx::new();
    f.write(B, &no_stake());
    assert!(!blocked(&f.stop(B)));
    // Nobody with a stake showed up for the whole idle window: the waiting mark is that old.
    let old = serve::time::now_unix() - QUIET_SECONDS;
    std::fs::write(f.root.path().join(WAITING_FILE), old.to_string()).unwrap();
    let held = f.stop(B);
    assert!(blocked(&held), "the step is never left undone for ever: {held}");
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().rank, serve::order_earlier::RANK_NONE);
}

/// The proposal shown in the retry Stop of a held turn is recorded as the owner's stake.
#[test]
fn the_proposal_stake_is_recorded_in_a_retry_stop() {
    let f = Fx::new();
    f.write(A, &welcome_answered());
    assert!(blocked(&f.stop(A)));
    assert_eq!(serve::order_earlier::owner_on_file(&f.db()).unwrap().rank, serve::order_earlier::RANK_SETUP);
    // The held turn runs the inventory and shows the proposal; the retry Stop follows.
    let lines = proposal_shown();
    f.write(A, &lines);
    let retry = f.stop_with(A, true);
    assert!(!blocked(&retry), "a retry Stop never holds the step again: {retry}");
    let owner = serve::order_earlier::owner_on_file(&f.db()).unwrap();
    assert_eq!((owner.session.as_str(), owner.rank), (A, serve::order_earlier::RANK_PROPOSED));
}
