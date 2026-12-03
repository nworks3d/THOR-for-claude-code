//! Trying a stored rule again: the retest, its application to the log and the maintenance outcome.

use super::*;

// ---------------------------------------------------------------- retest

/// What a retest decided (no write).
#[derive(Debug, Clone)]
pub enum Maintenance {
    /// On the rule track, with this check.
    Rule { check: Check, proven: bool },
    /// On the note track; `because` says why the check (if any) is cleared.
    Note { because: String },
    Blocked(Blocker),
    /// The agent has to act: the one fix, in words.
    NeedsAgent(String),
}

/// A retest's full result: the outcome, and what `apply` needs.
#[derive(Debug, Clone)]
pub struct Retest {
    pub id: String,
    pub outcome: Maintenance,
    /// The rule's project, and the registered working copy the trial used
    /// (or why there is none) - `serve retest` prints it first.
    pub project: Option<String>,
    pub root: Result<PathBuf, RootProblem>,
    /// Every form the trial tried, in order, with what the hook's pipeline
    /// did with it.
    pub attempts: Vec<TrialAttempt>,
    /// Every line of the trial, for a reader.
    pub lines: Vec<String>,
    /// The fingerprint and head of the item that was tried.
    pub fingerprint: String,
    pub head_rev: String,
    /// The item to write and its record, for a rule or a note.
    pub write: Option<(Item, TrialRecord)>,
    /// For a rule that needs the agent: its check bites and only the A4
    /// naming is missing - the evaluation's machine pass lists those
    /// apart from every other fix.
    pub a4_only: bool,
}

/// The head of `id`: its item and its rev hash, when it has one live head.
pub(crate) fn head(store: &EventStore, id: &str) -> Result<(Item, String), String> {
    let events = store.get_events_by_entity(id).map_err(|e| e.to_string())?;
    let heads = thor_core::cas::compute_head_sets(&events);
    let set = heads.get(id).ok_or_else(|| format!("there is no item '{id}'"))?;
    if set.heads.len() != 1 {
        return Err(format!("'{id}' has {} heads - resolve it first", set.heads.len()));
    }
    let hash = set.heads.iter().next().expect("one head").clone();
    let event: &Event = events.iter().find(|e| e.this_hash == hash).ok_or_else(|| format!("there is no item '{id}'"))?;
    if event.kind == EventKind::FactRetracted {
        return Err(format!("'{id}' was retracted"));
    }
    let item = model::store::parse_body(&event.body).map_err(|e| e.to_string())?;
    Ok((item, hash))
}

/// The disputes and accepted refusals the head's last matching trial
/// recorded - a retest keeps what the writer decided, but only a decision that
/// came with its reason (`model::store::dispute_reason`). A dispute stored
/// with none is not carried: a retest must never write a dispute nobody
/// explained, so it tries the rule without it. The second field says when
/// that happened, for the retest's own receipt.
fn recorded_disputes(store: &EventStore, id: &str, fp: &str) -> (Disputes, Option<PendingCheck>, bool) {
    let events = match store.get_events_by_entity(id) {
        Ok(events) => events,
        Err(e) => {
            crate::trace::point(&format!("retest: the history of '{id}' could not be read, so its disputes are not carried: {e}"));
            return (Disputes::default(), None, false);
        }
    };
    for e in events.iter().rev() {
        if let Ok(Some(record)) = model::store::trial_of(e) {
            let f = record.fields();
            if f.fingerprint != fp {
                return (Disputes::default(), None, false);
            }
            let named = !model::store::dispute_arguments(f).is_empty();
            if named && model::store::dispute_reason(&events, i64::MAX).is_none() {
                return (Disputes::default(), f.pending.clone(), true);
            }
            return (
                Disputes {
                    legitimate_calls: f.disputes.legitimate_calls.clone(),
                    may_change: f.disputes.may_change.clone(),
                    accept_refusing: f.accept_refusing.clone(),
                },
                f.pending.clone(),
                false,
            );
        }
    }
    (Disputes::default(), None, false)
}

/// Whether `head` - a rule on the rule track, never a note's pending check -
/// is old contains stock whose literal its text does not name, judged
/// against the recorded A4 cutoff, or, while none is recorded, against the
/// one `apply` would record now (`model::store::prospective_a4_cutoff`).
fn old_stock_candidate(store: &EventStore, id: &str, head: &Item) -> Option<OldContainsStock> {
    if !matches!(head.check, Some(Check::Contains { .. })) || gate::unnamed_literals(head).is_empty() {
        return None;
    }
    let cutoff = match model::store::a4_cutoff(store) {
        Some(recorded) => recorded,
        None => model::store::prospective_a4_cutoff(store).ok()?,
    };
    let events = store.get_events_by_entity(id).ok()?;
    model::store::old_contains_stock(&events, cutoff)
}

/// Retest rule `id` against its registered checkout and the real calls in
/// `corpus`, with no session (nobody is writing). Writes nothing. Never runs
/// `git log -S` (that label is set at the write and by doctor only).
pub fn retest(store: &EventStore, db: Option<&Path>, id: &str, corpus: &Corpus) -> Result<Retest, String> {
    let (head_item, head_rev) = head(store, id)?;
    let fingerprint = model::store::fingerprint(&head_item);
    let (disputes, pending, unexplained) = recorded_disputes(store, id, &fingerprint);
    // A note that keeps a pending check is retried with that check.
    let mut item = head_item.clone();
    if item.check.is_none() {
        if let Some(p) = &pending {
            item.check = Some(p.check.clone());
        }
    }
    let root = model::checkout::check_root(store, &item);
    let env = Env { store, db };
    let hist = history(store, id, item.check.as_ref());
    let write = Write { item: &item, before: Some(&head_item), because: None, parent_rev: Some(head_rev.clone()) };
    let session = SessionCtx::default();
    let mut work = new_work(&env, &write, &root, &session, corpus, &disputes, &hist, Mode::Retest);
    work.old_stock = old_stock_candidate(store, id, &head_item);
    let decision = work.decide();
    if work.old_stock_granted && model::store::a4_cutoff(store).is_none() {
        let cutoff = work.old_stock.as_ref().map_or(0, |m| m.cutoff);
        work.receipt.push(format!(
            "the A4 cutoff is not recorded yet: --apply records log seq {cutoff} as the cutoff, once, before it writes \
             this verdict, and it never moves after that"
        ));
    }
    let mut lines = work.receipt.clone();
    let attempts = work.attempts.clone();
    let outcome = match &decision {
        Decision::Rule { proven } => Maintenance::Rule { check: item.check.clone().expect("a rule has a check"), proven: *proven },
        Decision::Undecided { why } => Maintenance::NeedsAgent(why.clone()),
        Decision::Note { dropped, .. } => {
            let because = dropped.clone().unwrap_or_else(|| lines.first().cloned().unwrap_or_else(|| "no tooth bites".to_string()));
            Maintenance::Note { because }
        }
        Decision::Refuse { retest: RetestAs::Blocked(b), .. } => Maintenance::Blocked(b.clone()),
        Decision::Refuse { message, .. } => Maintenance::NeedsAgent(message.clone()),
    };
    // A note keeping a pending check stays that note unless its check now
    // holds and bites (a rule) or is blocked: nothing to write for it.
    let pending_note = head_item.check.is_none() && pending.is_some();
    let outcome = match outcome {
        Maintenance::NeedsAgent(why) | Maintenance::Note { because: why } if pending_note => {
            Maintenance::Note { because: format!("its pending check is still not a working tooth: {why}") }
        }
        other => other,
    };
    let write_out = match &outcome {
        Maintenance::Note { .. } if pending_note => None,
        Maintenance::Rule { proven, .. } => {
            let verdict = if *proven { RecordedVerdict::RuleProven } else { RecordedVerdict::RuleWired };
            let mut stored = item.clone();
            stored.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            stored.tags.push(if *proven { model::store::TEETH_PROVEN_TAG } else { model::store::TEETH_WIRED_TAG }.to_string());
            let record = work.record(&stored, verdict, None);
            Some((stored, record))
        }
        Maintenance::Note { .. } => {
            let mut stored = head_item.clone();
            stored.check = None;
            stored.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            stored.tags.push(model::store::TEETH_NOTE_TAG.to_string());
            let record = work.record(&stored, RecordedVerdict::Note, pending.filter(|_| head_item.check.is_none()));
            Some((stored, record))
        }
        _ => None,
    };
    if unexplained {
        lines.push(
            "this rule was stored by dispute with no reason on record, so the retest did NOT carry the dispute: it tried \
             the rule without it. Better, hang a check on the literal that IS the rule's subject; to keep the dispute, \
             send the same call again with because (at least 20 characters: why the span may change, or the call is \
             legitimate, while the rule stays true)"
                .to_string(),
        );
    }
    let project = model::normalize::normalize_project(item.project.as_deref());
    let a4_only = work.a4_only && matches!(outcome, Maintenance::NeedsAgent(_));
    Ok(Retest { id: id.to_string(), outcome, project, root: root.clone(), attempts, lines, fingerprint, head_rev, write: write_out, a4_only })
}

/// Why `apply` wrote nothing.
#[derive(Debug)]
pub enum ApplyError {
    /// The rule changed while it was being tried.
    Moved(String),
    /// A capacity refusal: the agent folds or moves the rule (X9).
    NeedsAgent(String),
    /// Nothing to write (blocked, or needs the agent).
    Nothing(String),
    Store(String),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::Moved(s) | ApplyError::NeedsAgent(s) | ApplyError::Nothing(s) | ApplyError::Store(s) => f.write_str(s),
        }
    }
}

/// Write a retest's rule or note as one `fact_revised` carrying its record,
/// only while the head is still the one tried (compare-and-swap, X4). A
/// capacity refusal answers "needs the agent" (X9) and writes nothing.
pub fn apply(store: &mut EventStore, retest: &Retest, actor: SystemActor) -> Result<Event, ApplyError> {
    let Some((stored, record)) = &retest.write else {
        return Err(ApplyError::Nothing(format!("nothing to write for '{}': {:?}", retest.id, retest.outcome)));
    };
    let (now, now_rev) = head(store, &retest.id).map_err(ApplyError::Store)?;
    if model::store::fingerprint(&now) != retest.fingerprint || now_rev != retest.head_rev {
        return Err(ApplyError::Moved(format!(
            "REFUSED: {} changed while it was being tried (fingerprint moved) - run retest again",
            retest.id
        )));
    }
    // Judged as a revise is: a rule that keeps
    // every binding it stands on is answered by its own servings first, so the
    // machine pass and the revise reply can never disagree about one place.
    let measured = model::store::capacity_for_revise(store, &now, stored, &crate::time::now_iso8601());
    if let Err(e) = &measured {
        // The write gate measures the same room again when the revise is written.
        crate::trace::point(&format!("retest: the room at the rule's places could not be measured for '{}': {e}", retest.id));
    }
    if let Ok(model::store::Capacity::DeadOnArrival(r) | model::store::Capacity::Full(r)) = measured {
        let at = stored
            .bindings
            .iter()
            .find_map(|b| match b {
                Binding::Target { value, .. } => Some(value.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "its binding".to_string());
        return Err(ApplyError::NeedsAgent(format!(
            "crowded at {at}: fold this rule into a neighbour or move it to an anchor with room (a command that still starts with {at} is as full as {at}) ({})",
            r.problem
        )));
    }
    // The first old-stock verdict records the A4 cutoff it was judged
    // by; one recorded by another run in between means the retest judged by
    // a point that no longer stands - it is tried again.
    if let Some(mark) = record.fields().a4_old_stock.as_ref() {
        let recorded = model::store::record_a4_cutoff(store, actor, mark.cutoff).map_err(|e| ApplyError::Store(e.to_string()))?;
        if recorded != mark.cutoff {
            return Err(ApplyError::Moved(format!(
                "REFUSED: {} was tried against an A4 cutoff at log seq {}, but the cutoff recorded is log seq {recorded} - \
                 run retest again",
                retest.id, mark.cutoff
            )));
        }
    }
    let because = match &retest.outcome {
        Maintenance::Note { because } => Some(because.clone()),
        _ => None,
    };
    // A note clears the check on purpose: the comparison baseline says so,
    // or the gate would read the missing check as a silent loss.
    let existing = if stored.check.is_none() && now.check.is_some() {
        gate::ClearedFields { check: true, ..Default::default() }.baseline(&now)
    } else {
        now.clone()
    };
    let written = model::store::revise_tried_scoped(
        store,
        "retest",
        &retest.id,
        actor,
        &existing,
        stored,
        &now,
        because.as_deref(),
        None,
        Some(record),
        Some(&retest.head_rev),
        None,
    );
    match written {
        Ok(event) => Ok(event),
        Err(WriteError::Store(e)) if e.downcast_ref::<thor_core::event_store::MutateConflict>().is_some() => {
            Err(ApplyError::Moved(format!("REFUSED: {} changed while it was being tried (fingerprint moved) - run retest again", retest.id)))
        }
        Err(WriteError::Refused(r)) => Err(ApplyError::Store(format!("the write gate refused it: {}. Fix: {}", r.problem, r.fix))),
        Err(e) => Err(ApplyError::Store(e.to_string())),
    }
}

/// `apply`, as the `retest` actor - for a caller outside this module (the
/// backfill loop), which may not build THOR's own actor token itself.
pub fn apply_as_retest(store: &mut EventStore, retest: &Retest) -> Result<Event, ApplyError> {
    apply(store, retest, SystemActor::new("retest"))
}

/// Whether `retest`'s verdict rests on old contains stock: its record
/// carries THOR's old-stock mark, which only the `retest` actor may write
/// (`model::store`'s old-stock fence) - so a caller that writes verdicts under
/// another of THOR's names writes this one through `apply_as_retest`.
pub fn is_old_stock_verdict(retest: &Retest) -> bool {
    retest.write.as_ref().is_some_and(|(_, record)| record.fields().a4_old_stock.is_some())
}

/// Whether a rule-track `contains` rule has to be tried again at an
/// evaluation start, and why: its record says the literal was not
/// committed yet (`uncommitted`), or the file changed since the trial
/// (`file_blob` is no longer the blob `git hash-object` gives the file now,
/// or the file is gone). `None` for every other item - nothing to try again.
///
/// `root` is the registered checkout; `blobs` holds the current blob hash of
/// every check path that is a readable file (`blob_hashes`). A check on a
/// DIRECTORY is tried on one of its children, so it has no one blob to
/// compare: it is tried again only while its record says `uncommitted`.
pub fn contains_retry_due(
    store: &EventStore,
    id: &str,
    item: &Item,
    root: &Path,
    blobs: &std::collections::HashMap<String, String>,
) -> Option<&'static str> {
    let Some(Check::Contains { path, .. }) = &item.check else { return None };
    let record = model::store::current_record(store, id)?;
    let fields = record.fields();
    if !matches!(fields.verdict, RecordedVerdict::RuleProven | RecordedVerdict::RuleWired) {
        return None;
    }
    if fields.uncommitted {
        return Some("its literal was not committed when it was last tried");
    }
    if root.join(path).is_dir() {
        return None;
    }
    match (fields.file_blob.as_deref(), blobs.get(path).map(String::as_str)) {
        (None, _) => None,
        (Some(then), Some(now)) if then == now => None,
        (Some(_), Some(_)) => Some("its file changed since it was last tried"),
        (Some(_), None) => Some("its file is gone or unreadable since it was last tried"),
    }
}

/// Whether writing `retest`'s verdict would change nothing a reader cares
/// about: the rule's current record already says the same verdict, the same
/// `uncommitted` and the same file blob. A rule tried again at an evaluation
/// start and found exactly as before is left alone, not rewritten.
pub fn same_as_current_record(store: &EventStore, retest: &Retest) -> bool {
    let (Some((_, new)), Some(old)) = (&retest.write, model::store::current_record(store, &retest.id)) else { return false };
    let (new, old) = (new.fields(), old.fields());
    new.verdict == old.verdict && new.uncommitted == old.uncommitted && new.file_blob == old.file_blob
}

/// The current blob hash of each of `paths` (relative to `root`), from ONE
/// `git hash-object` call; a path that is not a readable file has none.
pub fn blob_hashes(root: &Path, paths: &[String]) -> std::collections::HashMap<String, String> {
    let existing: Vec<&String> = paths.iter().filter(|p| root.join(p.as_str()).is_file()).collect();
    if existing.is_empty() {
        return Default::default();
    }
    let mut args: Vec<String> = vec!["hash-object".to_string(), "--".to_string()];
    args.extend(existing.iter().map(|p| git_path(p)));
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(out) = git(root, &arg_refs) else { return Default::default() };
    let hashes: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if hashes.len() != existing.len() {
        return Default::default();
    }
    existing.into_iter().cloned().zip(hashes.into_iter().map(str::to_string)).collect()
}
