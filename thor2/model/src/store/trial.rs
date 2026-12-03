use super::*;

// ------------------------------------------------ the verdict in the log
//
// A rule's verdict - on the rule track (proven or wired) or on the note
// track - lives in ONE place: a trial record spliced into the fact event it
// was written with, as the trailing key `"teeth_trial"` (after `because`, by
// the same byte splice). It counts only while its fingerprint equals the
// current head's: change the kind, the text, an anchor, the check, the
// project or the severity and it stops counting, and `current_verdict` says
// which one changed. Tags never decide it.
//
// SEALED, because a record is data that is built in another crate and read
// back from the log, so no type can hold it alone:
// - `TrialRecord` has a private field and no `Deserialize`. From the log a
//   record comes only through `trial_of`; a new one only through
//   `TrialRecord::seal`; and its fields are read-only (`fields`), so a record
//   read back can never be edited into another one.
// - Two grep tests below (`trial_record_is_built_only_in_teeth_rs`,
//   `trial_record_is_deserialized_only_in_trial_of`) fail when `seal` is
//   called, a record is built, or the key is read anywhere else.
//
// Nothing writes a record yet: every caller of the write functions passes
// `None`, so no write changes behaviour until the trial is switched on.

/// The version of `TrialFields` this build writes and `trial_of` reads. A
/// record of any other version reads as unreadable, never as this one.
pub const TRIAL_RECORD_VERSION: u32 = 1;

/// The verdict a trial recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedVerdict {
    /// On the rule track, and reality agrees: see `TrialFields::evidence`.
    /// Without evidence it reads as `RuleWired` (`current_verdict`).
    RuleProven,
    /// On the rule track: the forbidden form was refused and every clean
    /// form let through, and nothing real has met the check yet.
    RuleWired,
    /// On the note track: no tooth held. A note carries no check.
    Note,
}

/// What the hook's own pipeline did with one form a trial tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptOutcome {
    Refused,
    LetThrough,
}

/// One form a trial tried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialAttempt {
    /// What was tried, in words a reader can repeat ("git push --force x",
    /// "an Edit of NOTES.md removing every 'keep me'").
    pub form: String,
    /// The tool the synthetic call was made as ("Bash", "Edit", "Write").
    pub via: String,
    pub outcome: AttemptOutcome,
}

/// A real call that stopped a derived tooth from forcing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedForcing {
    pub call: String,
    pub session: String,
    pub seq: i64,
}

/// What the trial read from the real calls in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialCorpus {
    /// Real calls the check's anchor reaches.
    pub reached: usize,
    /// Of those, the ones that carry the literal as a whole token.
    pub whole_hits: usize,
    /// Reached calls the log recorded cut (an older build kept 120 characters,
    /// a longer call is cut at `serve::deliver::TRIGGER_LIMIT`), which prove
    /// nothing absent: they were not tried.
    pub cut: usize,
    pub stopped_forcing: Vec<StoppedForcing>,
}

/// The writer's disputes, kept for the owner to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialDisputes {
    pub legitimate_calls: Vec<String>,
    pub may_change: Vec<String>,
}

/// An earlier check on the rule's own log, and whether a revise that carried
/// a because removed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialHistory {
    pub seq: i64,
    pub check: Check,
    /// The because of the revise that removed or replaced it; `None` when no
    /// revise with a because did.
    pub removed_with_because: Option<String>,
}

/// Why a note keeps a check it could not try or could not hang yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingWhy {
    /// The project has no registered working copy on this machine.
    NoWorkingCopy,
    /// The check holds in the session's own checkout, not in the registered one.
    NotTrueInRegisteredCheckout,
}

/// A check a note keeps in its record only - never live, never on the item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCheck {
    pub check: Check,
    pub why: PendingWhy,
}

/// What made a rule proven rather than wired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrialEvidence {
    /// A refusal by the real hook in a real session, at this log seq.
    FieldRefusal { seq: i64 },
    /// A contains literal present in the file at this commit of the
    /// registered checkout.
    InHead { commit: String },
    /// A literal that really lived in the checked file, at this commit.
    LivedInHistory { commit: String },
}

/// Everything a trial records, in the order it is written. Only ever held
/// inside a `TrialRecord` once it is written; building one of these alone
/// proves nothing and writes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialFields {
    /// Always `TRIAL_RECORD_VERSION` for a record this build writes.
    pub v: u32,
    /// `fingerprint` of the item exactly as it was tried.
    pub fingerprint: String,
    /// The registered checkout the trial ran against, when it needed one.
    pub root: Option<String>,
    pub project: Option<String>,
    /// The commit at the top of `root` when the trial ran.
    pub head_commit: Option<String>,
    /// `gate::teeth_candidates` of the item as it was tried.
    pub candidates: Vec<gate::Candidate>,
    pub attempts: Vec<TrialAttempt>,
    pub corpus: TrialCorpus,
    /// The clean forms the writer's own check refused.
    pub clean_failed: Vec<String>,
    pub disputes: TrialDisputes,
    /// Real calls the writer accepted being refused.
    pub accept_refusing: Vec<String>,
    pub history: Vec<TrialHistory>,
    pub pending: Option<PendingCheck>,
    /// `gate::unnamed_literals` of the item as it was tried: empty when its
    /// check's every literal is named in its text. Anything here keeps the
    /// verdict undecided.
    pub a4: Vec<String>,
    pub verdict: RecordedVerdict,
    pub evidence: Vec<TrialEvidence>,
    /// A contains literal found in the working tree but not in HEAD.
    pub uncommitted: bool,
    /// The head the trial read the item from (the compare-and-swap).
    pub parent_rev: Option<String>,
    /// For a file check: the git blob hash of the checked file in `root` as it
    /// was tried (`git hash-object`), so a later pass can tell the file
    /// changed. Absent from a record written before this field existed.
    #[serde(default)]
    pub file_blob: Option<String>,
    /// THOR's own mark that this rule's OLD contains check counts as a
    /// tooth although `a4` names its literal as unnamed: the guarded fragment,
    /// shown to every reader so they can judge whether it guards the rule's
    /// subject. Only THOR's retest writes it (`old_stock_ground`), and
    /// `current_verdict` re-reads the log before it counts. Left out of the
    /// JSON when absent, so every record without it reads and writes exactly
    /// as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a4_old_stock: Option<OldContainsStock>,
    /// Set when a revise kept the rule's check although its bindings never
    /// reach a write to the file it reads: a text revise never
    /// clears a check as a side effect. Says what is still missing (the
    /// binding, or the owner's decision when that place is full), and keeps
    /// the verdict undecided until a later trial finds the check reaching.
    /// Left out of the JSON when absent, so every other record reads and
    /// writes exactly as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreached: Option<String>,
    /// The matcher revision of the build that decided this verdict
    /// (`serve::teeth::matcher_rev`): a hash of the sources that decide
    /// whether a call is refused. A record written before this field existed
    /// has none, and reads as decided by an older matcher. Never part of the
    /// fingerprint, so a rule is not made undecided by a newer build - it is
    /// only tried again (`serve retest --compare`, the evaluation start).
    /// Left out of the JSON when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher_rev: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
impl TrialFields {
    /// A trial record body for `item` with `verdict` and nothing else recorded: no checkout,
    /// no attempts, no evidence, no corpus. A test sets the one field it is about.
    pub fn fixture(item: &Item, verdict: RecordedVerdict) -> Self {
        Self {
            v: TRIAL_RECORD_VERSION,
            fingerprint: fingerprint(item),
            root: None,
            project: crate::normalize::normalize_project(item.project.as_deref()),
            head_commit: None,
            candidates: Vec::new(),
            attempts: Vec::new(),
            corpus: TrialCorpus { reached: 0, whole_hits: 0, cut: 0, stopped_forcing: Vec::new() },
            clean_failed: Vec::new(),
            disputes: TrialDisputes { legitimate_calls: Vec::new(), may_change: Vec::new() },
            accept_refusing: Vec::new(),
            history: Vec::new(),
            pending: None,
            a4: Vec::new(),
            verdict,
            evidence: Vec::new(),
            uncommitted: false,
            parent_rev: None,
            file_blob: None,
            a4_old_stock: None,
            unreached: None,
            matcher_rev: None,
        }
    }
}

/// THE OLD-STOCK EXEMPTION, in one value: an OLD contains check - one that stood on
/// the rule, with its text and anchors, at the A4 cutoff (`a4_cutoff`) and
/// that nothing changed since - whose text does not name its literal. THOR's
/// retest counts it as a tooth when it bites in the working copy registered
/// for the rule's project (the file proves the literal is real), and writes
/// this into the record so the fragment it guards is visible to every reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldContainsStock {
    /// The guarded fragment: the literal the check keeps in its file.
    pub literal: String,
    /// The file (or directory) the check reads, relative to the checkout.
    pub path: String,
    /// The log seq of the fact event that gave the check this value.
    pub set_at: i64,
    /// The A4 cutoff it was judged against.
    pub cutoff: i64,
}

impl OldContainsStock {
    /// The fragment in words, for a receipt, `history` and doctor: "it guards
    /// 'keep me' in NOTES.md (its check was set at log seq 12, before the A4
    /// cutoff at log seq 40)".
    pub fn describe(&self) -> String {
        format!(
            "it guards '{}' in {} (its check was set at log seq {}, before the A4 cutoff at log seq {})",
            gate::shown_literal(&self.literal),
            self.path,
            self.set_at,
            self.cutoff
        )
    }
}

/// A trial record: `TrialFields`, sealed. See this section's banner for why
/// it has a private field and no `Deserialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct TrialRecord {
    fields: TrialFields,
}

impl TrialRecord {
    /// Seal a new record. Called only by THOR's own trial
    /// (`serve/src/teeth/`); a grep test fails on any other caller.
    pub fn seal(fields: TrialFields) -> Self {
        Self { fields }
    }

    /// The record's fields, read-only.
    pub fn fields(&self) -> &TrialFields {
        &self.fields
    }

    /// A record read back from the log - `trial_of` only.
    fn from_log(fields: TrialFields) -> Self {
        Self { fields }
    }
}

/// Keeps the fingerprint of one thing from ever equalling the hash of
/// another thing `hash_event` is used for.
pub(super) const FINGERPRINT_DOMAIN: &str = "thor-teeth-fingerprint-v1";

/// The fingerprint a trial record is matched on: the existing
/// `thor_core::event_store::hash_event` over the canonical JSON of exactly
/// the item's kind, text, bindings, check, project (normalised, the way every
/// write stores it) and severity. Tags, falsifier, expires and key are not
/// part of it: changing them changes nothing a trial tried.
pub fn fingerprint(item: &Item) -> String {
    #[derive(Serialize)]
    struct Tried<'a> {
        kind: Kind,
        text: &'a str,
        bindings: &'a [Binding],
        check: Option<&'a Check>,
        project: Option<String>,
        severity: Option<Severity>,
    }
    let tried = Tried {
        kind: item.kind,
        text: &item.text,
        bindings: &item.bindings,
        check: item.check.as_ref(),
        project: crate::normalize::normalize_project(item.project.as_deref()),
        severity: item.severity,
    };
    let json = serde_json::to_string(&tried).expect("an item's own fields always serialize");
    thor_core::event_store::hash_event(FINGERPRINT_DOMAIN, &json)
}

/// `body` with one more trailing key, `"teeth_trial":{...}`, spliced on
/// exactly the way `body_with_because` splices `because`, so the item's
/// fields keep their order and `parse_body` reads the body unchanged. The one
/// writer of the key; `trial_of` is its one reader.
pub(super) fn body_with_trial(body: &str, trial: &TrialRecord) -> Result<String, serde_json::Error> {
    let record = serde_json::to_string(trial)?;
    debug_assert!(body.ends_with('}'), "canonical_body always produces a JSON object");
    Ok(format!("{},\"teeth_trial\":{record}}}", &body[..body.len() - 1]))
}

/// The trial record `event` carries: `Ok(None)` when it carries none (or its
/// body is not JSON at all), `Err` with the reason when it carries one this
/// build cannot read - a record of another version, or one that does not
/// parse - so a reader never mistakes an unreadable record for no record.
/// The ONE place a record is read back from the log.
pub fn trial_of(event: &Event) -> Result<Option<TrialRecord>, String> {
    let Ok(body) = serde_json::from_str::<serde_json::Value>(&event.body) else { return Ok(None) };
    let Some(raw) = body.get("teeth_trial") else { return Ok(None) };
    let version = raw.get("v").and_then(serde_json::Value::as_u64);
    if version != Some(u64::from(TRIAL_RECORD_VERSION)) {
        let found = version.map_or_else(|| "without a version".to_string(), |v| format!("version {v}"));
        return Err(format!(
            "its trial record at log seq {} is {found}, and this THOR reads version {TRIAL_RECORD_VERSION} only",
            event.seq
        ));
    }
    let fields = TrialFields::deserialize(raw)
        .map_err(|e| format!("its trial record at log seq {} does not read ({e})", event.seq))?;
    Ok(Some(TrialRecord::from_log(fields)))
}

/// Where a rule stands right now, read from the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrentVerdict {
    RuleProven,
    RuleWired,
    Note,
    /// No verdict counts: `why` says what is missing, in words a reader can
    /// act on.
    Undecided { why: String },
}

/// `a`, `a and b`, `a, b and c`.
pub(super) fn and_list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Why the head no longer matches its last trial: the fields that differ
/// between the item that trial was written with (`carrier`) and the head.
pub(super) fn changed_since_trial(carrier: &Event, head: &Item) -> String {
    let Ok(tried) = parse_body(&carrier.body) else {
        return "its last trial record rides on an event that no longer reads as an item".to_string();
    };
    let mut changed = Vec::new();
    if tried.kind != head.kind {
        changed.push("kind");
    }
    if tried.text != head.text {
        changed.push("text");
    }
    if tried.bindings != head.bindings {
        changed.push("anchors");
    }
    if tried.check != head.check {
        changed.push("check");
    }
    let project = |item: &Item| crate::normalize::normalize_project(item.project.as_deref());
    if project(&tried) != project(head) {
        changed.push("project");
    }
    if tried.severity != head.severity {
        changed.push("severity");
    }
    if changed.is_empty() {
        return "its last trial record was made for a different version of it".to_string();
    }
    format!("its {} changed after its last trial", and_list(&changed))
}

/// The verdict of rule `id` right now: the LAST trial record on the item's
/// own line (its head, then each parent in turn), and only when that
/// record's fingerprint equals the head's. A tags-, falsifier-, expires- or
/// key-only revise keeps it; any other change makes the item Undecided until
/// it is tried again. Tags are never read, so a reason tag or an old
/// `teeth:` label changes nothing here.
///
/// Also Undecided, each with its reason: no item, a diverged or retracted
/// one, a kind that is never tried, a record this build cannot read, a
/// record whose `a4` names an unnamed literal - unless it carries
/// THOR's old-stock mark and the log still bears it out (`old_stock_stands`),
/// and a record that contradicts the item it matches (a rule verdict on an item
/// with no check, a note that still carries one). A proven verdict with no
/// evidence reads as wired.
pub fn current_verdict(store: &EventStore, id: &str) -> CurrentVerdict {
    verdict_and_record(store, id).verdict
}

/// What one read of an item's log answers: `current_verdict`, the trial
/// record it counted (`Some` only for a verdict that is not Undecided), and
/// the head as it stands - read once, so `settlement` never reads the log of
/// an item twice.
pub(super) struct VerdictRead {
    pub(super) verdict: CurrentVerdict,
    pub(super) record: Option<TrialRecord>,
    /// The head item, when there is exactly one head and it reads as an item.
    pub(super) head: Option<Item>,
    /// The one head is a tombstone.
    pub(super) retracted: bool,
}

pub(super) fn verdict_and_record(store: &EventStore, id: &str) -> VerdictRead {
    let undecided = |why: String| VerdictRead { verdict: CurrentVerdict::Undecided { why }, record: None, head: None, retracted: false };
    let events = match store.get_events_by_entity(id) {
        Ok(events) => events,
        Err(e) => return undecided(format!("its log could not be read ({e})")),
    };
    let heads = compute_head_sets(&events);
    let Some(head_set) = heads.get(id) else { return undecided(format!("there is no item '{id}'")) };
    if head_set.heads.len() != 1 {
        return undecided(format!("its log has {} heads - resolve it first", head_set.heads.len()));
    }
    let by_hash: HashMap<&str, &Event> = events.iter().map(|e| (e.this_hash.as_str(), e)).collect();
    let head_hash = head_set.heads.iter().next().expect("checked len == 1 above");
    let Some(head) = by_hash.get(head_hash.as_str()).copied() else {
        return undecided(format!("there is no item '{id}'"));
    };
    if head.kind == EventKind::FactRetracted {
        return VerdictRead { retracted: true, ..undecided("it was retracted".to_string()) };
    }
    let Ok(item) = parse_body(&head.body) else {
        return undecided("its current body does not read as an item".to_string());
    };
    // From here on the head reads as an item: every answer carries it.
    let undecided = |why: String, item: Item| VerdictRead {
        verdict: CurrentVerdict::Undecided { why },
        record: None,
        head: Some(item),
        retracted: false,
    };
    if !item.kind.can_fire() {
        let kind = serde_json::to_value(item.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        return undecided(format!("a {kind} is never tried - only a rule or an orientation carries a verdict"), item);
    }
    // The last trial on the item's own line. Bounded by the number of events,
    // so a malformed chain can never loop.
    let mut at = Some(head);
    let mut found = None;
    for _ in 0..events.len() {
        let Some(event) = at else { break };
        match trial_of(event) {
            Err(why) => return undecided(why, item),
            Ok(Some(record)) => {
                found = Some((record, event));
                break;
            }
            Ok(None) => at = event.parent_rev.as_deref().and_then(|p| by_hash.get(p).copied()),
        }
    }
    let Some((record, carrier)) = found else {
        return undecided("it has never been tried - there is no trial record on its log".to_string(), item);
    };
    let fields = record.fields();
    if fields.fingerprint != fingerprint(&item) {
        let why = changed_since_trial(carrier, &item);
        return undecided(why, item);
    }
    if let Some(why) = &fields.unreached {
        return undecided(why.clone(), item);
    }
    if !fields.a4.is_empty() && !old_stock_stands(store, &events, carrier, &item, fields) {
        let list = fields.a4.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", ");
        let (verb, pronoun) = if fields.a4.len() == 1 { ("is", "it") } else { ("are", "them") };
        return undecided(
            format!(
                "A4: {list} {verb} not named in the text - revise the text to name {pronoun}, or clear the check with \
                 a because"
            ),
            item,
        );
    }
    let verdict = match (fields.verdict, item.check.is_some()) {
        (RecordedVerdict::Note, true) => {
            return undecided("its last trial made it a note, yet it carries a check - a note carries none".to_string(), item)
        }
        (RecordedVerdict::RuleProven | RecordedVerdict::RuleWired, false) => {
            return undecided("its last trial put it on the rule track, yet it carries no check".to_string(), item)
        }
        (RecordedVerdict::RuleProven, true) if fields.evidence.is_empty() => CurrentVerdict::RuleWired,
        (RecordedVerdict::RuleProven, true) => CurrentVerdict::RuleProven,
        (RecordedVerdict::RuleWired, true) => CurrentVerdict::RuleWired,
        (RecordedVerdict::Note, false) => CurrentVerdict::Note,
    };
    VerdictRead { verdict, record: Some(record), head: Some(item), retracted: false }
}

/// The trial record `current_verdict` counts for `id` right now, `None` while
/// it is Undecided - for a reader that lists what the verdict rests on
/// (disputes, accepted refusals, a pending check).
pub fn current_record(store: &EventStore, id: &str) -> Option<TrialRecord> {
    verdict_and_record(store, id).record
}

// ------------------------------------------------ old contains stock
//
// THE OWNER'S DECISION. A4 keeps an agent from tying a meaningless
// literal to a rule: a check's literal has to be named in the rule's own
// text. Exempting `contains` from A4 outright would open a new exit - any
// line of any file hung on any rule as a "tooth". So:
// - A4 stays in force for every new write and every revise that sets or
//   changes a check, of every kind (`gate::a4_ground`, untouched here).
// - The OLD stock gets a one-time exemption: a contains check that stood on
//   the rule, with its text and anchors, at a FIXED cutoff, and that THOR's
//   retest finds biting both ways in the working copy registered for the
//   rule's project, counts as a tooth although its text does not name it.
// - The cutoff is recorded ONCE, by THOR's retest, as its own record on the
//   reserved id `A4_CUTOFF_ID` in the log the migration keeps its state in
//   (the trial records); the first record is the only one ever read, so no
//   later write can move it (`a4_cutoff`).
// - The record carries the guarded fragment (`OldContainsStock`) - which
//   literal, in which file - in a form only THOR's retest writes
//   (`old_stock_ground`), so every reader can judge whether it guards the
//   rule's subject.
// - Any revise of the rule's check, text or anchors after the cutoff ends it
//   for good: `old_contains_stock` reads the whole log, so even a revise that
//   puts them back does not bring it back, and A4 applies from then on.
// - No other check kind is ever exempt.

/// The reserved id THOR's record of the A4 cutoff lives on. Only
/// `retest` writes it (`reserved_id_owner`).
pub const A4_CUTOFF_ID: &str = "teeth-a4-cutoff";

/// The actor of THOR's own retest (`serve retest --apply`), which alone
/// records the cutoff and writes the old-stock mark.
pub(super) const RETEST_ACTOR: &str = "retest";

/// The actor the evaluation's machine pass writes a rule's or a note's
/// verdict as. An old-stock
/// verdict is the one exception: only `retest` writes that mark, so
/// the pass writes it as THOR's retest, which is what it runs.
pub const TEETH_EVAL_ACTOR: &str = "teeth-eval";

/// The A4 cutoff recorded on this store: the log seq at or before which a
/// contains check counts as old stock. `None` until THOR's retest records it.
///
/// Only the FIRST record by `retest` on `A4_CUTOFF_ID` is ever read - a later
/// one, however it got there, changes nothing - and a record can never claim
/// a point after its own place in the log.
pub fn a4_cutoff(store: &EventStore) -> Option<i64> {
    let events = store.get_events_by_entity(A4_CUTOFF_ID).ok()?;
    a4_cutoff_in(&events)
}

/// `a4_cutoff`, over the events of `A4_CUTOFF_ID` already in hand.
pub(super) fn a4_cutoff_in(events: &[Event]) -> Option<i64> {
    let first = events
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == RETEST_ACTOR)
        .min_by_key(|e| e.seq)?;
    let body = serde_json::from_str::<serde_json::Value>(&first.body).ok()?;
    let cutoff = body.get("cutoff_seq")?.as_i64()?;
    Some(cutoff.min(first.seq - 1))
}

/// The cutoff a retest judges old stock by when none is recorded yet: the
/// last event of the log right now - what `record_a4_cutoff` records when
/// the first old-stock verdict is written.
pub fn prospective_a4_cutoff(store: &EventStore) -> anyhow::Result<i64> {
    Ok(store.log_tip()?)
}

/// Record the A4 cutoff, once: `cutoff` is the point the retest judged by
/// (`prospective_a4_cutoff` when it read the store). Returns the cutoff that
/// stands - the one already recorded when there is one, which is never
/// replaced. Only THOR's retest records it; a cutoff after the last event of
/// the log is refused.
pub fn record_a4_cutoff(store: &mut EventStore, actor: SystemActor, cutoff: i64) -> Result<i64, WriteError> {
    if actor.name() != RETEST_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("the A4 cutoff is recorded by THOR's retest only, not by '{}'", actor.name()),
            fix: "let `serve retest --apply` record it when it first counts an old contains check".to_string(),
        }));
    }
    if let Some(recorded) = a4_cutoff(store) {
        return Ok(recorded);
    }
    let last = store.log_tip().map_err(|e| WriteError::Store(e.into()))?;
    if !(0..=last).contains(&cutoff) {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an A4 cutoff at log seq {cutoff} lies outside the log (its last event is seq {last})"),
            fix: "run `serve retest --apply` again: it reads the log afresh".to_string(),
        }));
    }
    let name = fence(store, actor.into(), A4_CUTOFF_ID)?;
    let body = serde_json::json!({
        "cutoff_seq": cutoff,
        "why": "a contains check that stood on its rule, with its text and anchors, at this log seq and that nothing \
                changed since is old stock: THOR's retest counts it as a tooth when it bites, although its text does \
                not name its literal (Q24)",
    })
    .to_string();
    store
        .append_event(RETEST_ACTOR, RETEST_ACTOR, name, EventKind::GateStoodAside, A4_CUTOFF_ID, None, &body)
        .map_err(WriteError::Store)?;
    Ok(cutoff)
}

/// Whether a fact event moves an item's head: the only events whose body
/// can change its check, text or anchors.
pub(super) fn moves_the_head(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::FactCreated
            | EventKind::FactRevised
            | EventKind::FactSuperseded
            | EventKind::FactRetracted
            | EventKind::FactResolved
    )
}

/// Whether an item's own log (`events`, every event on its id) makes its
/// check OLD CONTAINS STOCK under `cutoff`: the last fact event at or before
/// the cutoff holds a contains check, and every fact event after it holds
/// exactly the same check, text and anchors - a retraction, or any change to
/// one of the three, ends it for good, even when a later revise puts them
/// back. The answer carries the guarded fragment and the seq the check got
/// this value; `None` for anything else, every other check kind included.
pub fn old_contains_stock(events: &[Event], cutoff: i64) -> Option<OldContainsStock> {
    let mut facts: Vec<&Event> = events.iter().filter(|e| moves_the_head(e.kind)).collect();
    facts.sort_by_key(|e| e.seq);
    let shape = |e: &Event| -> Option<(Option<Check>, String, Vec<Binding>)> {
        if e.kind == EventKind::FactRetracted {
            return None;
        }
        parse_body(&e.body).ok().map(|i| (i.check, i.text, i.bindings))
    };
    let (before, after): (Vec<&Event>, Vec<&Event>) = facts.into_iter().partition(|e| e.seq <= cutoff);
    let last = *before.last()?;
    let at_cutoff = shape(last)?;
    let Some(Check::Contains { path, literal }) = at_cutoff.0.clone() else { return None };
    if after.iter().any(|e| shape(e).as_ref() != Some(&at_cutoff)) {
        return None;
    }
    let mut set_at = last.seq;
    for e in before.iter().rev() {
        match shape(e) {
            Some((check, ..)) if check == at_cutoff.0 => set_at = e.seq,
            _ => break,
        }
    }
    Some(OldContainsStock { literal, path, set_at, cutoff })
}

/// Whether a record's old-stock mark still counts for `item`: THOR's
/// retest wrote the record, the mark names exactly the item's contains check
/// and the one literal A4 finds unnamed, and the log still bears it out under
/// the RECORDED cutoff - so a revise of the check, text or anchors after the
/// cutoff ends it, even a bin's revise that carries no record at all.
pub(super) fn old_stock_stands(store: &EventStore, events: &[Event], carrier: &Event, item: &Item, fields: &TrialFields) -> bool {
    let Some(mark) = &fields.a4_old_stock else { return false };
    if carrier.actor != RETEST_ACTOR {
        return false;
    }
    let Some(Check::Contains { path, literal }) = &item.check else { return false };
    if *path != mark.path || *literal != mark.literal || fields.a4.as_slice() != std::slice::from_ref(literal) {
        return false;
    }
    let Some(cutoff) = a4_cutoff(store) else { return false };
    old_contains_stock(events, cutoff).is_some_and(|now| now.path == mark.path && now.literal == mark.literal)
}
