//! Draining the replica's capture inbox into the authority's log.
//!
//! This is the second half of the round trip that lets a write arrive
//! somewhere other than the main machine. The replica captured the CALL
//! (`thor_core::inbox`); this replays it here, against the store that is
//! allowed to grow, and the result ships back out on the next `sync ship`.
//!
//! THE ACK IS UNCONDITIONAL ONCE THE BATCH HAS BEEN ATTEMPTED, and that is
//! deliberate. Holding the batch back when something in it was refused would
//! park every later capture behind one bad line: a refusal here is usually
//! permanent (a rule with no falsifier is refused again in an hour, and again
//! the hour after), and a deterministic refusal on a repeated retract once
//! froze a batch so that nothing captured afterwards ever arrived. So the
//! batch clears, and every refusal is REPORTED instead - loudly enough that
//! the owner can see what did not make it and why. Every call that did not
//! land is first written beside the store (`park_stranded`).

use anyhow::bail;
use std::path::Path;
use thor_core::event_store::EventStore;
use thor_core::inbox::InboxOp;

use crate::transport::{ack_inbox, pull_inbox};
use serve::copy_eval;

/// What one drain did, as data, so the CLI and any caller render it in their
/// own words rather than parsing a printed line.
pub struct DrainSummary {
    pub pulled: usize,
    pub applied: usize,
    pub not_applied: usize,
    /// One line per captured call, in the order they were captured: what it
    /// was, and what happened to it.
    pub lines: Vec<String>,
}

impl DrainSummary {
    /// True when the batch was completely clean. Anything else deserves a
    /// look, so the CLI can exit non-zero on it.
    pub fn all_applied(&self) -> bool {
        self.not_applied == 0
    }
}

/// A short label for one capture, for the report. Names the tool and the id
/// it targets when there is one, because "remember refused" without the id is
/// useless six hours later.
fn label(op: &InboxOp) -> String {
    match op.args.get("id").and_then(|v| v.as_str()) {
        Some(id) => format!("{} {}", op.tool, id),
        None => op.tool.clone(),
    }
}

/// Pull the capture inbox from the receiver at `base`, replay every captured
/// call into the authority store at `db`, then ack so the receiver may drop
/// its copy.
///
/// Refuses to run against a receiver that is not in capture mode: a drain
/// that quietly reports "0 captured" against a plain mirror is the exact
/// silent no-op this transport already refuses in the other direction.
pub fn drain_from(db: &Path, base: &str, token: &str) -> anyhow::Result<DrainSummary> {
    // The HTTP calls use a blocking client, so they must happen outside the
    // runtime the replay needs - building a blocking reqwest client inside an
    // active tokio context is a self-checked misuse, not just a slow path.
    let pulled = pull_inbox(base, token)?;
    if !pulled.capture_enabled {
        bail!(
            "the receiver at {base} is not in capture mode, so nothing written there is being kept \
             and this drain can never find anything. Start it with an inbox path (sync recv \
             --inbox <file>) before relying on remote writes."
        );
    }
    // Lines of the queue that were too damaged to read: the receiver kept
    // them aside. They count as writes that did not land, and the drain says so.
    let damaged_line = (pulled.unreadable > 0).then(|| {
        format!(
            "LOST {} captured line(s) on the receiver could not be read (they are damaged), so they were NOT applied. The receiver keeps their text in {}: open that file on the receiver to see what was written.",
            pulled.unreadable,
            if pulled.set_aside_in.is_empty() { "a file beside its capture inbox" } else { pulled.set_aside_in.as_str() }
        )
    });
    if pulled.ops.is_empty() {
        // Nothing new, but a copy's report may be waiting for an attestation
        // that came in an earlier drain, or have waited long enough to be filed
        // dead: settle what is held.
        let mut summary = DrainSummary { pulled: 0, applied: 0, not_applied: pulled.unreadable, lines: Vec::new() };
        if let Some(line) = &damaged_line {
            // A batch of nothing but damaged lines: the ack makes the receiver keep them and clear its queue.
            summary.lines.push(line.clone());
            ack_inbox(base, token)?;
        }
        let mut pending = copy_eval::Pending::read(db);
        if !pending.is_empty() {
            let mut stranded = Vec::new();
            settle_and_park(db, &mut pending, &mut summary, &mut stranded)?;
        }
        return Ok(summary);
    }

    // THE VERSION GUARD, and it runs BEFORE a single call is applied.
    //
    // A replica running a newer build queues calls this authority has never
    // heard of. Checking the whole batch up front means nothing is applied,
    // nothing is acked, and the queue is served again unchanged on the next
    // drain (see
    // `inbox::rotate_and_read`, which re-serves an un-acked batch rather than
    // dropping it). So the fix is a deploy, not a recovery - update this
    // machine to the replica's build and drain again, and everything lands.
    //
    // Deliberately the whole batch and not just the unknown calls: applying
    // the known ones now would ack them away, and then the un-acked remainder
    // could never be replayed in the order it was captured.
    let unknown = mcp::unreplayable_tools(&pulled.ops);
    if !unknown.is_empty() {
        bail!(
            "this machine cannot replay {} of the queued call(s) - the connector is running a NEWER \
             build than this one. NOTHING was applied and the queue was NOT cleared, so no write is \
             lost: update this machine to the connector's build and drain again. Unknown here: {}",
            unknown.len(),
            unknown.join(", ")
        );
    }

    let store = EventStore::open_existing(db)?;
    // The replay server needs the SAME library the local session uses, or a
    // filing captured on the replica arrives here and is told there is no
    // library, which would strand a queued recipe.
    //
    // No root and no session, on purpose: every replayed Rule/Orientation
    // write runs THOR's trial against its project's REGISTERED working copy
    // (`serve::teeth::trial_for_write` reads it from this store), which is
    // the right root for the first time - the replica has no working copy at
    // all. With no session, a file check whose project has no registered
    // working copy is stored as a note with its check pending rather than
    // refused, since the session that wrote it cannot hear a refusal here; a
    // refusal still lands in this drain's report and in doctor's drain line.
    let server = mcp::ThorMcpServer::new(store).with_library(library::default_path(db));

    let runtime = tokio::runtime::Runtime::new()?;
    // A copy's weekly-check report and the proof of it are not replayed: they
    // are held until they meet (`serve::copy_eval`).
    let mut pending = copy_eval::Pending::read(db);
    // The captures an earlier drain already applied: a batch served again
    // because its ack never reached the receiver must not be applied twice.
    let already: std::collections::HashSet<String> = read_drained(db)?.into_iter().collect();
    let (applied, not_applied, mut lines, mut stranded) = runtime.block_on(async {
        let mut applied = 0usize;
        let mut not_applied = pulled.unreadable;
        let mut lines = Vec::new();
        if let Some(line) = &damaged_line {
            lines.push(line.clone());
        }
        let mut stranded: Vec<InboxOp> = Vec::new();
        let now = thor_core::time::now_unix();
        // Sequentially and in capture order: a revise that follows a remember
        // in the same batch has to see the item the remember created.
        for op in &pulled.ops {
            if !op.capture_id.is_empty() && already.contains(&op.capture_id) {
                lines.push(format!("SKIP {}: an earlier drain already applied it (its ack never reached the receiver)", label(op)));
                continue;
            }
            if copy_eval::is_copy_report(op) || copy_eval::is_copy_attestation(op) {
                match copy_eval::absorb(&mut pending, op, now) {
                    Ok(line) => lines.push(format!("HELD {line}")),
                    Err(why) => {
                        not_applied += 1;
                        lines.push(format!("LOST {}: {why}", label(op)));
                        stranded.push(op.clone());
                    }
                }
                continue;
            }
            match server.apply_captured(op).await {
                mcp::CapturedOutcome::Applied(text) => {
                    applied += 1;
                    lines.push(format!("OK   {}: {text}", label(op)));
                }
                mcp::CapturedOutcome::NotApplied(text) => {
                    not_applied += 1;
                    lines.push(format!("LOST {}: {text}", label(op)));
                    stranded.push(op.clone());
                }
            }
        }
        (applied, not_applied, lines, stranded)
    });
    drop(server);
    // Written down BEFORE anything below can fail and before the ack: if the ack
    // never arrives, the next drain finds these ids and skips them.
    if let Err(e) = record_drained(db, &pulled.ops) {
        lines.push(format!(
            "WARNING: the ids of the {} call(s) above could NOT be written beside the store ({e:#}); if the ack does not reach the receiver, the next drain may apply them a second time",
            pulled.ops.len()
        ));
    }
    let mut summary = DrainSummary {
        pulled: pulled.ops.len(),
        applied,
        not_applied,
        lines,
    };
    // The held reports that now have their attestation (or have waited too
    // long) are filed and the rest stay held beside the store; every call that
    // did not land is parked before any failure of that can end the drain.
    settle_and_park(db, &mut pending, &mut summary, &mut stranded)?;

    // Only now, once every call in the batch has been attempted.
    ack_inbox(base, token)?;
    Ok(summary)
}

/// Settle the held copy evaluations, then park every call that did not land.
/// The parking comes first in effect: whatever `settle_held` fails on, the
/// stranded calls are already beside the store when its error is returned.
fn settle_and_park(
    db: &Path,
    pending: &mut copy_eval::Pending,
    summary: &mut DrainSummary,
    stranded: &mut Vec<InboxOp>,
) -> anyhow::Result<()> {
    let settled = settle_held(db, pending, summary, stranded);
    let refs: Vec<&InboxOp> = stranded.iter().collect();
    park_stranded(db, &refs, &mut summary.lines);
    settled
}

/// How many capture ids the drain remembers. A batch is served again only
/// after a failed ack, so the last few thousand are far more than needed.
const DRAINED_KEEP: usize = 5000;

/// The file beside the store that lists the capture ids this drain has handled.
pub fn drained_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::named_after(db, ".drained-captures.json")
}

/// The capture ids an earlier drain handled, oldest first. A missing file is an
/// empty list; a file that cannot be read is an error, because treating it as
/// empty would apply a batch that was served again a second time.
fn read_drained(db: &Path) -> anyhow::Result<Vec<String>> {
    let path = drained_path(db);
    match serve::store_dir::read_json_for_update::<Vec<String>>(&path) {
        Some(ids) => Ok(ids.unwrap_or_default()),
        None => bail!(
            "{} cannot be read, so the drain cannot tell which captures it already applied",
            path.display()
        ),
    }
}

/// Remember the ids of the calls in `ops` (every call a drain attempted: applied,
/// refused and parked, or held). A call without an id (an older connector) has
/// nothing to remember it by and is left out.
fn record_drained(db: &Path, ops: &[InboxOp]) -> std::io::Result<()> {
    serve::store_dir::update_json::<Vec<String>, ()>(&drained_path(db), |ids| {
        for op in ops.iter().filter(|op| !op.capture_id.is_empty()) {
            if !ids.contains(&op.capture_id) {
                ids.push(op.capture_id.clone());
            }
        }
        let skip = ids.len().saturating_sub(DRAINED_KEEP);
        ids.drain(..skip);
    })
}

/// Write the calls that did not land beside the store, and say so in `lines`.
fn park_stranded(db: &Path, stranded: &[&InboxOp], lines: &mut Vec<String>) {
    if stranded.is_empty() {
        return;
    }
    let path = stranded_path(db);
    match append_stranded(&path, stranded) {
        Ok(()) => lines.push(format!(
            "the {} call(s) above were kept in {} - the queue clears either way, so this file is the only copy",
            stranded.len(),
            path.display()
        )),
        // The batch has already been applied: failing here would only strand it a second time.
        Err(e) => lines.push(format!(
            "WARNING: the {} call(s) above could NOT be written to {} ({e}), so they exist nowhere now",
            stranded.len(),
            path.display()
        )),
    }
}

/// File the copy-evaluation reports held in `pending` that have their
/// attestation (or waited too long), save what is still held, and fold the
/// outcome into `summary`. Reports that could not be filed at all are added to
/// `stranded`.
pub fn settle_held(
    db: &Path,
    pending: &mut copy_eval::Pending,
    summary: &mut DrainSummary,
    stranded: &mut Vec<InboxOp>,
) -> anyhow::Result<()> {
    let mut store = match EventStore::open_existing(db) {
        Ok(store) => store,
        Err(e) => {
            // The held reports stay held: they are saved before the failure is returned.
            save_pending(db, pending, summary);
            return Err(e.into());
        }
    };
    let settled = copy_eval::settle(&mut store, pending, thor_core::time::now_unix());
    summary.applied += settled.applied;
    summary.not_applied += settled.not_applied;
    summary.lines.extend(settled.lines);
    stranded.extend(settled.stranded);
    save_pending(db, pending, summary);
    Ok(())
}

/// Save the held copy evaluations beside the store, or say in the report that they could not be.
fn save_pending(db: &Path, pending: &copy_eval::Pending, summary: &mut DrainSummary) {
    if let Err(e) = pending.write(db) {
        summary.lines.push(format!(
            "WARNING: the held copy evaluations could NOT be saved beside the store ({e}); the next drain may not find them"
        ));
    }
}

/// Where a call that could not be replayed is parked: beside the store it was
/// meant for, so it travels with a backup of that store and is never somewhere
/// only this one machine knows about.
pub fn stranded_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::named_after(db, ".stranded-captures.jsonl")
}

/// Append the calls, one JSON object per line, in the order they were captured.
/// Appended and never rewritten: an earlier drain's strandings stay put.
fn append_stranded(path: &Path, ops: &[&InboxOp]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    for op in ops {
        writeln!(file, "{}", serde_json::to_string(op)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The label is what the owner reads when a capture did not make it, so
    /// it has to carry the id whenever the call had one.
    #[test]
    fn a_label_names_the_tool_and_the_id_when_there_is_one() {
        let with_id = InboxOp::new("remember", json!({ "id": "no-force-push", "kind": "rule" }));
        assert_eq!(label(&with_id), "remember no-force-push");

        let without = InboxOp::new("retract", json!({ "reason": "wrong" }));
        assert_eq!(label(&without), "retract");
    }

    #[test]
    fn a_clean_batch_reports_all_applied() {
        let s = DrainSummary { pulled: 2, applied: 2, not_applied: 0, lines: vec![] };
        assert!(s.all_applied());
        let s = DrainSummary { pulled: 2, applied: 1, not_applied: 1, lines: vec![] };
        assert!(!s.all_applied(), "one lost capture must not read as a clean drain");
    }

    /// Draining against a store path that does not exist must not create a
    /// new, empty, healthy-looking authority and apply real captures into it,
    /// where nothing would ever find them. This path takes a `--db` from a
    /// scheduled task nobody watches.
    #[test]
    fn draining_into_a_store_that_does_not_exist_never_creates_one() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("not-a-store.db");
        // No receiver is running, so this fails at the pull; the point is
        // that the store file is not conjured up on the way past either.
        let _ = drain_from(&missing, "http://127.0.0.1:1", "tok");
        assert!(!missing.exists(), "a drain must never create the authority store");
    }

    /// A failure of the held-report step must not lose the calls that did not
    /// land: they are parked beside the store before the error is returned.
    #[test]
    fn stranded_calls_are_parked_even_when_the_held_reports_cannot_be_settled() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("missing.db");
        let mut pending = copy_eval::Pending::default();
        let mut summary = DrainSummary {
            pulled: 1,
            applied: 0,
            not_applied: 1,
            lines: vec![],
        };
        let mut stranded = vec![InboxOp::new("remember", json!({ "id": "lost-one" }))];
        let result = settle_and_park(&db, &mut pending, &mut summary, &mut stranded);
        assert!(
            result.is_err(),
            "the store does not exist, so settling fails"
        );
        let parked =
            std::fs::read_to_string(stranded_path(&db)).expect("the stranded call is parked");
        assert!(parked.contains("lost-one"));
    }

    /// A damaged id file must stop the drain: reading it as empty would apply a
    /// batch that was served again a second time.
    #[test]
    fn an_unreadable_drained_file_is_an_error_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(
            read_drained(&db).unwrap().is_empty(),
            "no file yet means nothing drained"
        );
        std::fs::create_dir(drained_path(&db)).unwrap(); // a folder where the file should be: cannot be read
        assert!(read_drained(&db).is_err());
    }

    #[test]
    fn recorded_ids_are_kept_once_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let mut op = InboxOp::new("remember", json!({}));
        op.capture_id = "c1".to_string();
        record_drained(&db, &[op.clone(), op]).unwrap();
        assert_eq!(read_drained(&db).unwrap(), vec!["c1".to_string()]);
    }
}
