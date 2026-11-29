//! A COPY'S WEEKLY-CHECK REPORT, FROM THE CONNECTOR'S QUEUE TO THE MAIN LOG.
//!
//! The real `sync recv --inbox` (the receiver beside the connector) and the
//! real `sync drain`, over loopback - never the live store, never the NAS. The
//! queue is filled the way the connector fills it: `inbox::append` of the
//! report as a captured `remember`, and of the copy's attestation as the
//! captured `remember` of a note tagged `copy-attestation` (the call the copy's
//! Stop hands its session, `serve::copy_eval`).
//!
//! What must hold: a report counts only when an attestation with its capture id
//! matches it; a forged, edited or missing attestation never counts and the
//! report says why; a report whose attestation has not come yet is held, not
//! lost, and not counted.

use serde_json::json;
use serve::copy_eval::{self, CopyAttestation};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use thor_core::event_store::EventStore;
use thor_core::inbox::{self, InboxOp};

const TOKEN: &str = "test-shared-secret";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";
const TEXT: &str = "Judged the three notes I used; one was stale and is retracted.";

struct Receiver(std::process::Child);

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Fixtures start in a line: a port picked by binding port 0 and dropping the
/// listener is free again at once, so two tests picking at the same moment were
/// handed the SAME port. The second receiver then failed to bind and exited
/// while its test's readiness probe connected to the first test's receiver, and
/// the drain read another fixture's inbox (seen as `cap-a` in a test that never
/// queued it). Holding this lock from the pick until the receiver listens keeps
/// the port taken before the next test may pick.
static RECEIVER_START: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Start a real `sync recv` on a free port and return it with that port, once
/// it actually listens.
fn start_receiver(db: &Path, inbox: &Path) -> (Receiver, u16) {
    let _one_at_a_time = RECEIVER_START.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sync"))
        .args(["recv", "--db"])
        .arg(db)
        .args(["--bind", &format!("127.0.0.1:{port}"), "--inbox"])
        .arg(inbox)
        .env("THOR_SYNC_TOKEN", TOKEN)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the fixture receiver");
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err() {
        assert!(std::time::Instant::now() < deadline, "the receiver never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(child.try_wait().unwrap().is_none(), "the receiver exited at once: port {port} was not its own");
    (Receiver(child), port)
}

struct Fixture {
    _dir: tempfile::TempDir,
    main: std::path::PathBuf,
    inbox: std::path::PathBuf,
    _receiver: Receiver,
    base: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.db");
    drop(EventStore::new(&main).unwrap());
    let inbox = dir.path().join("inbox.jsonl");
    let (receiver, port) = start_receiver(&dir.path().join("replica.db"), &inbox);
    Fixture { _dir: dir, main, inbox, _receiver: receiver, base: format!("http://127.0.0.1:{port}") }
}

fn report_op(capture: &str, text: &str) -> InboxOp {
    let mut op = InboxOp::new(
        "remember",
        json!({"id": "eval-demo-1", "kind": "report", "project": "demo", "tags": ["evaluation-report"], "text": text}),
    );
    op.capture_id = capture.to_string();
    op
}

fn attestation_op(capture: &str, text: &str) -> InboxOp {
    note_op(&attestation(capture, text))
}

/// The queued call of the note that carries `att`, as the connector captured it.
fn note_op(att: &CopyAttestation) -> InboxOp {
    InboxOp::new(
        "remember",
        json!({"id": copy_eval::attestation_id(&att.capture_id), "kind": "report", "project": "demo", "tags": [copy_eval::ATTESTATION_TAG], "text": att.to_text()}),
    )
}

fn attestation(capture: &str, text: &str) -> CopyAttestation {
    CopyAttestation {
        v: copy_eval::ATTESTATION_VERSION,
        session: SESSION.to_string(),
        project: "demo".to_string(),
        report: "eval-demo-1".to_string(),
        tool_use_id: "toolu_file".to_string(),
        capture_id: capture.to_string(),
        text_sha256: copy_eval::text_digest(text),
        attested_at: "2026-10-26T10:00:00.000Z".to_string(),
        covered: vec![copy_eval::Covered { tool: "mark".into(), id: "some-note".into(), capture_id: "cap-mark".into() }],
        seal: String::new(),
    }
    .sealed()
}

fn drain(f: &Fixture) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sync"))
        .args(["drain", "--db"])
        .arg(&f.main)
        .args(["--from", &f.base])
        .env("THOR_SYNC_TOKEN", TOKEN)
        .output()
        .expect("run sync drain");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).to_string())
}

fn counted(f: &Fixture) -> Option<String> {
    let store = EventStore::open_existing(&f.main).unwrap();
    serve::eval_filing::newest_valid_evaluation(&store, Some("demo")).map(|v| v.report)
}

/// A plain write the connector queued: a global note bound to a host, the shape
/// the setup guide itself gives as an example.
fn plain_op(capture: &str, id: &str, text: &str) -> InboxOp {
    let mut op = InboxOp::new(
        "remember",
        json!({
            "id": id,
            "kind": "orientation",
            "text": text,
            "targets": [{"kind": "host", "value": "staging.example.internal"}],
            "falsifier": "A request to staging succeeds with the VPN off."
        }),
    );
    op.capture_id = capture.to_string();
    op
}

/// 9.7: one damaged line in the queue used to fail every drain for ever, with a
/// bare 500, and park every write behind it. It is now set aside, said, and
/// kept; the writes around it land.
#[test]
fn a_damaged_line_in_the_queue_is_set_aside_and_said_and_the_rest_still_lands() {
    use std::io::Write as _;
    let f = fixture();
    inbox::append(&f.inbox, &plain_op("cap-1", "note-before", "The staging server only answers over the VPN; without it every request just times out.")).unwrap();
    std::fs::OpenOptions::new().append(true).open(&f.inbox).unwrap().write_all(b"this is not json\n").unwrap();
    inbox::append(&f.inbox, &plain_op("cap-2", "note-after", "Invoices for the shop are exported on the first Monday of every month by the bookkeeper.")).unwrap();

    let (ok, out) = drain(&f);

    assert!(!ok, "a write that did not land is not a clean drain: {out}");
    assert!(out.contains("OK   remember note-before") && out.contains("OK   remember note-after"), "{out}");
    assert!(out.contains("could not be read") && out.contains(".unreadable"), "{out}");
    let store = EventStore::open_existing(&f.main).unwrap();
    assert!(model::store::show(&store, "note-before").is_ok() && model::store::show(&store, "note-after").is_ok());
    // The text is kept on the receiver, once, and the next drain is clean.
    let kept = std::fs::read_to_string(inbox::unreadable_path(&f.inbox)).unwrap();
    assert_eq!(kept.trim(), "this is not json");
    let (ok, out) = drain(&f);
    assert!(ok, "the next drain finds nothing wrong: {out}");
}

/// 9.7: a queue that holds nothing but a damaged line is still reported and cleared.
#[test]
fn a_queue_of_only_a_damaged_line_is_reported_once_and_cleared() {
    use std::io::Write as _;
    let f = fixture();
    std::fs::OpenOptions::new().create(true).append(true).open(&f.inbox).unwrap().write_all(b"{\"broken\n").unwrap();

    let (ok, out) = drain(&f);
    assert!(!ok && out.contains("could not be read"), "{out}");
    let (ok, out) = drain(&f);
    assert!(ok, "reported once, then clean: {out}");
}

/// 9.7: a batch served again because its ack never arrived must not be applied
/// twice. The second serving here is the same call, with the same capture id.
#[test]
fn a_batch_served_again_after_a_failed_ack_is_not_applied_twice() {
    let f = fixture();
    let op = plain_op("cap-9", "note-once", "The staging server only answers over the VPN; without it every request just times out.");
    inbox::append(&f.inbox, &op).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");

    // The ack that did not arrive: the receiver serves the same call again.
    inbox::append(&f.inbox, &op).unwrap();
    let (ok, out) = drain(&f);

    assert!(ok, "a replay is not a lost write: {out}");
    assert!(out.contains("SKIP remember note-once") && out.contains("already applied"), "{out}");
    let store = EventStore::open_existing(&f.main).unwrap();
    assert_eq!(store.get_events_by_entity("note-once").unwrap().len(), 1, "applied once");
}

/// A queued report with a matching attestation counts as the project's
/// evaluation, and its machine section says what a copy covers and what it
/// does not.
#[test]
fn a_report_with_a_matching_attestation_counts_after_the_drain() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();

    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("COUNTS"), "{out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
    let store = EventStore::open_existing(&f.main).unwrap();
    let item = model::store::show(&store, "eval-demo-1").unwrap();
    assert!(item.text.starts_with(model::gate::MACHINE_SECTION_PREFIX), "{}", item.text);
    assert!(item.text.contains("COPY EVALUATION") && item.text.contains("toolu_file") && item.text.contains("- mark some-note"), "{}", item.text);
    assert!(item.text.contains("Not computed for a copy evaluation"), "{}", item.text);
    assert!(item.text.ends_with(TEXT), "the writer's own text follows the machine section");
    let validation = serve::eval_filing::current_validation(&store, "eval-demo-1").unwrap();
    assert_eq!(validation.filed_at.as_deref(), Some("2026-10-26T10:00:00.000Z"));
    assert_eq!(validation.session, SESSION);
}

/// The attestation may arrive in a later drain than the report: the report is
/// held (not lost, not counted) until it does.
#[test]
fn a_report_waits_for_its_attestation_and_is_not_counted_meanwhile() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();

    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert!(out.contains("attestation has not arrived yet") && out.contains("0 NOT applied"), "{out}");
    assert_eq!(counted(&f), None, "nothing counts without its proof");
    assert!(model::store::show(&EventStore::open_existing(&f.main).unwrap(), "eval-demo-1").is_err(), "not on the log yet");

    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"), "{out}");
}

/// A forged or edited attestation: the report is on file but does not count,
/// and its machine section and the validator's record say why.
#[test]
fn an_attestation_for_another_text_never_counts_and_says_why() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", "A report that was rewritten after the copy checked it.")).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();

    let (ok, out) = drain(&f);

    assert!(ok, "a dead filing is not a lost write: {out}");
    assert!(out.contains("does NOT count") && out.contains("sha256 of the text differs"), "{out}");
    assert_eq!(counted(&f), None);
    let store = EventStore::open_existing(&f.main).unwrap();
    let (_, dead) = serve::eval_filing::reports_not_counted(&store, "demo");
    assert_eq!(dead.len(), 1, "the dead report is listed for the next ask: {dead:?}");
    assert!(dead[0].1.contains("sha256 of the text differs"), "{dead:?}");
    let item = model::store::show(&store, "eval-demo-1").unwrap();
    assert!(item.text.contains("DOES NOT COUNT"), "{}", item.text);
}

/// An attestation edited after the copy sealed it (here: another session id
/// put in) fails its seal.
#[test]
fn an_edited_attestation_fails_its_seal() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    let mut forged = attestation("cap-1", TEXT);
    forged.session = "99999999-2222-4333-8444-555555555555".to_string();
    inbox::append(&f.inbox, &note_op(&forged)).unwrap();

    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("does not match its own seal"), "{out}");
    assert_eq!(counted(&f), None);
}

/// No attestation within a day: the report is filed dead, with the reason, so
/// the next ask names it instead of the report sitting held forever.
#[test]
fn a_report_with_no_attestation_after_a_day_is_filed_dead() {
    let f = fixture();
    let mut report = report_op("cap-1", TEXT);
    report.ts = "1000000000".to_string();
    inbox::append(&f.inbox, &report).unwrap();

    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("no attestation arrived within 24 hours"), "{out}");
    assert_eq!(counted(&f), None);
    let store = EventStore::open_existing(&f.main).unwrap();
    let (_, dead) = serve::eval_filing::reports_not_counted(&store, "demo");
    assert_eq!(dead.len(), 1);
}

/// The inbox is at-least-once: a batch served again after a crash must not
/// file the same report twice.
#[test]
fn a_replayed_batch_does_not_file_the_report_twice() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");

    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert!(out.contains("already known"), "{out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
}

/// The proof is read, never kept: the attestation note is not a memory item on
/// the main log, and a note whose text is no attestation is parked, not lost.
#[test]
fn the_attestation_note_is_not_stored_and_a_mangled_one_is_parked() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-1", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
    let store = EventStore::open_existing(&f.main).unwrap();
    assert!(model::store::show(&store, "eval-attest-cap-1").is_err(), "the proof note itself is not on the log");

    let mangled = InboxOp::new(
        "remember",
        json!({"id": "eval-attest-cap-2", "kind": "report", "project": "demo", "tags": ["copy-attestation"], "text": "I sent the proof."}),
    );
    inbox::append(&f.inbox, &mangled).unwrap();
    let (ok, out) = drain(&f);
    assert!(!ok, "a proof nobody can read is a failed drain, not a silent one: {out}");
    assert!(out.contains("copy attestation does not parse") && out.contains("1 NOT applied") && out.contains("stranded-captures"), "{out}");
}

/// An attestation a 2.6.2 connector queued from its `/copy/attest` route is
/// still read.
#[test]
fn an_attestation_queued_by_an_older_connector_still_counts() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-1", TEXT)).unwrap();
    inbox::append(&f.inbox, &InboxOp::new(copy_eval::LEGACY_ATTEST_TOOL, serde_json::to_value(attestation("cap-1", TEXT)).unwrap())).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"), "{out}");
}

/// How many times report `eval-demo-1` was filed on the log, and how many
/// validator records it has: exactly one of each may stand under an id.
fn filings_of_the_report(f: &Fixture) -> (usize, usize) {
    let store = EventStore::open_existing(&f.main).unwrap();
    let created = store.get_events_by_entity("eval-demo-1").unwrap().iter().filter(|e| e.kind == thor_core::event_store::EventKind::FactCreated).count();
    let records = model::store::evaluation_validations(&store).iter().filter(|(_, v)| v.report == "eval-demo-1").count();
    (created, records)
}

/// Make every report the drain holds look a day old, as if the wait were over.
fn age_the_held_reports(f: &Fixture) {
    let mut pending = copy_eval::Pending::read(&f.main);
    for op in &mut pending.reports {
        op.ts = "1000000000".to_string();
    }
    pending.write(&f.main).unwrap();
}

/// THE LAPTOP CASE. A session filed the same report id twice: capture A never
/// got a proof, capture B did. When B's proof arrives A has waited out its day
/// too. A must be closed as superseded, not filed dead on top of B.
#[test]
fn an_unproven_filing_is_superseded_by_the_proven_one_of_the_same_id() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-a", "The first filing, never proven.")).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok && out.contains("attestation has not arrived yet"), "{out}");
    age_the_held_reports(&f);

    inbox::append(&f.inbox, &report_op("cap-b", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-b", TEXT)).unwrap();
    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("SUPERSEDED") && out.contains("cap-a") && out.contains("already counts"), "{out}");
    assert!(!out.contains("no attestation arrived"), "the older filing is not filed dead: {out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
    assert_eq!(filings_of_the_report(&f), (1, 1), "exactly one report stands under the id");
    assert!(copy_eval::Pending::read(&f.main).is_empty(), "nothing stays held");
}

/// A filing of a counted id reaches the queue late and its day has run out: it
/// is closed as superseded, never filed dead.
#[test]
fn a_later_arriving_filing_of_a_counted_id_is_superseded_even_after_a_day() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-b", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-b", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok && out.contains("COUNTS"), "{out}");

    let mut late = report_op("cap-a", "A filing that reached the queue late.");
    late.ts = "1000000000".to_string();
    inbox::append(&f.inbox, &late).unwrap();
    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("SUPERSEDED") && !out.contains("no attestation arrived"), "{out}");
    assert_eq!(filings_of_the_report(&f), (1, 1));
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
}

/// The proof of the OLDER filing arrives after the newer one was filed: it
/// files nothing, and a replay of either capture afterwards files nothing.
#[test]
fn the_proof_of_the_older_filing_arriving_late_files_nothing() {
    let f = fixture();
    inbox::append(&f.inbox, &report_op("cap-a", "The first filing.")).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");

    inbox::append(&f.inbox, &report_op("cap-b", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-b", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok && out.contains("SUPERSEDED"), "{out}");
    assert_eq!(filings_of_the_report(&f), (1, 1));

    inbox::append(&f.inbox, &attestation_op("cap-a", "The first filing.")).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert!(out.contains("already known"), "{out}");
    assert_eq!(filings_of_the_report(&f), (1, 1));

    inbox::append(&f.inbox, &report_op("cap-a", "The first filing.")).unwrap();
    inbox::append(&f.inbox, &report_op("cap-b", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-a", "The first filing.")).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-b", TEXT)).unwrap();
    let (ok, out) = drain(&f);
    assert!(ok, "{out}");
    assert_eq!(filings_of_the_report(&f), (1, 1), "a replayed batch files nothing: {out}");
    assert_eq!(counted(&f).as_deref(), Some("eval-demo-1"));
    assert!(copy_eval::Pending::read(&f.main).is_empty(), "no proof or report is left held: {out}");
}

/// Both filings were proven and arrive in one batch: the newer capture counts,
/// the older is superseded - one report under the id, whatever the order.
#[test]
fn two_proven_filings_of_one_id_leave_exactly_one_report() {
    let f = fixture();
    let mut older = report_op("cap-a", "The first filing.");
    older.ts = "1700000000".to_string();
    inbox::append(&f.inbox, &attestation_op("cap-a", "The first filing.")).unwrap();
    inbox::append(&f.inbox, &older).unwrap();
    inbox::append(&f.inbox, &report_op("cap-b", TEXT)).unwrap();
    inbox::append(&f.inbox, &attestation_op("cap-b", TEXT)).unwrap();

    let (ok, out) = drain(&f);

    assert!(ok, "{out}");
    assert!(out.contains("SUPERSEDED") && out.contains("capture cap-a"), "{out}");
    assert_eq!(filings_of_the_report(&f), (1, 1));
    let store = EventStore::open_existing(&f.main).unwrap();
    let item = model::store::show(&store, "eval-demo-1").unwrap();
    assert!(item.text.ends_with(TEXT), "the newer capture is the one that stands: {}", item.text);
}
