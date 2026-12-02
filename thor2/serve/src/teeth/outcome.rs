//! The trial history and the types a trial answers with: outcome, refusal codes, disputes and the write it judges.

use super::*;

/// Every distinct earlier check on `id`'s own log that is not `current`,
/// with the seq it first appeared at and - when a revise that carried a
/// because removed or replaced it - that because (D7).
pub fn history(store: &EventStore, id: &str, current: Option<&Check>) -> Vec<TrialHistory> {
    let Ok(events) = store.get_events_by_entity(id) else { return Vec::new() };
    let mut out: Vec<TrialHistory> = Vec::new();
    let mut live: Option<(Check, i64)> = None;
    for e in events.iter().filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised)) {
        let Ok(item) = model::store::parse_body(&e.body) else { continue };
        if live.as_ref().map(|(c, _)| Some(c)) == Some(item.check.as_ref()) {
            continue;
        }
        if let Some((old, seq)) = live.take() {
            let because = serde_json::from_str::<Value>(&e.body)
                .ok()
                .and_then(|b| b.get("because").and_then(|v| v.as_str()).map(str::to_string));
            if !out.iter().any(|h| h.check == old) {
                out.push(TrialHistory { seq, check: old, removed_with_because: because });
            }
        }
        live = item.check.map(|c| (c, e.seq));
    }
    out.retain(|h| Some(&h.check) != current);
    out
}

/// `history`, for a write: plus the head's own check when this write
/// changes it, with this write's because (D7) - a check removed right now
/// with a because forces nothing, and one removed without a because is tried
/// like any earlier check.
pub fn history_for_write(store: &EventStore, before: Option<&Item>, updated: &Item, because: Option<&str>) -> Vec<TrialHistory> {
    let mut out = history(store, &updated.id, updated.check.as_ref());
    let Some(old) = before.and_then(|b| b.check.as_ref()) else { return out };
    if Some(old) == updated.check.as_ref() || out.iter().any(|h| &h.check == old) {
        return out;
    }
    let events = store.get_events_by_entity(&updated.id).unwrap_or_default();
    let seq = crate::attest::check_since(&events, Some(old));
    let because = because.map(str::trim).filter(|b| !b.is_empty()).map(str::to_string);
    out.push(TrialHistory { seq, check: old.clone(), removed_with_because: because });
    out
}

/// Every distinct earlier text of `id` other than `current`'s, as the item
/// written with it and the seq it was written at, oldest first.
pub(crate) fn earlier_texts(store: &EventStore, id: &str, current: &Item) -> Vec<(i64, Item)> {
    let Ok(events) = store.get_events_by_entity(id) else { return Vec::new() };
    let mut out: Vec<(i64, Item)> = Vec::new();
    for e in events.iter().filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised)) {
        let Ok(item) = model::store::parse_body(&e.body) else { continue };
        if item.text != current.text && !out.iter().any(|(_, o)| o.text == item.text) {
            out.push((e.seq, item));
        }
    }
    out
}

/// The seq of `id`'s first write THOR's trial refused (`GateRefused` by
/// actor `teeth-write`): a real call made after it never stops a derived
/// tooth from forcing (K8(c)).
pub(crate) fn first_refused_write(store: &EventStore, id: &str) -> Option<i64> {
    store
        .get_events_by_entity(id)
        .ok()?
        .iter()
        .find(|e| e.kind == EventKind::GateRefused && e.actor == model::store::TEETH_WRITE_ACTOR)
        .map(|e| e.seq)
}

// ----------------------------------------------------------- the outcome

/// Why a write is refused, one code per kind of fix (the refusal table, G1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefuseCode {
    /// A file check THOR cannot try: register the checkout, give the rule a
    /// project, make the file readable, or remove an empty dispute entry.
    Untryable,
    /// A literal the text does not name: name it, or drop the check.
    A4,
    /// A file check that is false right now: fix the check or the file.
    FalseNow,
    /// A tooth THOR built bites: hang it, or dispute it.
    Forcing,
    /// The check refuses most real calls it reaches: narrow it, or name one
    /// listed call in `accept_refusing`.
    Majority,
}

impl RefuseCode {
    pub fn as_str(self) -> &'static str {
        match self {
            RefuseCode::Untryable => "untryable",
            RefuseCode::A4 => "a4",
            RefuseCode::FalseNow => "false_now",
            RefuseCode::Forcing => "forcing",
            RefuseCode::Majority => "majority",
        }
    }
}

/// THE REFUSAL TABLE of this module (G1): every code a trial or a retest can
/// answer with, and the words its message always carries that name the way
/// on - an action the agent runs itself. The table test
/// (`mcp/tests/every_refusal_names_a_way_on.rs`) reads this list.
pub const REFUSAL_TABLE: &[(&str, &str)] = &[
    ("untryable", "then write this again"),
    ("a4", "or drop the check"),
    ("false_now", "then write this again"),
    ("forcing", "check_kind"),
    ("majority", "accept_refusing"),
    ("needs_agent:a4", "revise the text to name"),
    ("needs_agent:forcing", "check_kind"),
    ("needs_agent:majority", "accept_refusing"),
    ("needs_agent:no_reach", "bind it to"),
    ("needs_agent:false_now", "revise the check"),
    ("needs_agent:crowded", "fold this rule into a neighbour"),
    ("needs_agent:full_place", "Then bind this rule there"),
];

/// Where a write stands after its trial.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// On the rule track: stored with its check.
    Rule { proven: bool },
    /// On the note track: stored with no check. `pending` keeps a check THOR
    /// could not try or hang yet (K20); `by_dispute` names a writer's dispute
    /// that turned a forcing tooth into this note (K22).
    Note { pending: Option<PendingCheck>, by_dispute: bool },
    /// A pre-existing A4 failure on a write that leaves the check alone
    /// (K23): the write lands, the check stays, no verdict counts.
    Undecided { why: String },
    /// Refused: nothing is written on the item.
    Refuse { code: RefuseCode, message: String },
}

/// A trial's result.
#[derive(Debug, Clone)]
pub struct Trial {
    pub outcome: Outcome,
    /// The check the item is stored with: its own for a rule or an undecided
    /// write, none for a note or a refusal.
    pub check: Option<Check>,
    /// What the writer is told, one line each, in plain words.
    pub receipt: Vec<String>,
    /// The record to splice into the write; `None` for a refusal.
    pub record: Option<TrialRecord>,
    /// For a refusal with code `forcing`: each forcing tooth in words.
    pub forcing: Vec<String>,
}

/// The writing session, for K20 and K8(c). Empty for a retest.
#[derive(Debug, Clone, Default)]
pub struct SessionCtx {
    /// The top of the checkout the session works in.
    pub own_checkout: Option<PathBuf>,
    /// The project that checkout resolves to.
    pub own_project: Option<String>,
    /// The writing session's id.
    pub session_id: Option<String>,
}

/// The writer's disputes and accepted refusals (K22, K8(d)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Disputes {
    pub legitimate_calls: Vec<String>,
    pub may_change: Vec<String>,
    pub accept_refusing: Vec<String>,
}

impl Disputes {
    /// Whether the writer named no dispute at all.
    pub fn is_empty(&self) -> bool {
        self.legitimate_calls.is_empty() && self.may_change.is_empty() && self.accept_refusing.is_empty()
    }
}

/// The disputes `head` stands on today: what its newest trial record says it
/// was stored with, when that record is for `head` as it reads now. A revise
/// that changes a field a trial reads and gives a reason of its own, but names
/// no dispute, CONFIRMS the dispute the rule stands on: the trial runs again
/// with these, so a rule whose tooth still cannot work stays a note by
/// dispute with the new reason in its history (a dispute the trial does not
/// need is simply not recorded again). Without this the retry dropped the
/// dispute and the reason with it.
pub fn standing_disputes(store: &EventStore, head: &Item) -> Disputes {
    let Ok(events) = store.get_events_by_entity(&head.id) else { return Disputes::default() };
    let Some(record) = events.iter().rev().find_map(|e| model::store::trial_of(e).ok().flatten()) else {
        return Disputes::default();
    };
    let f = record.fields();
    if f.fingerprint != model::store::fingerprint(head) {
        return Disputes::default();
    }
    Disputes {
        legitimate_calls: f.disputes.legitimate_calls.clone(),
        may_change: f.disputes.may_change.clone(),
        accept_refusing: f.accept_refusing.clone(),
    }
}

/// The write being tried.
#[derive(Debug, Clone)]
pub struct Write<'a> {
    /// The item exactly as it would be written, its check included.
    pub item: &'a Item,
    /// The head it replaces, for a revise, pin or unpin.
    pub before: Option<&'a Item>,
    /// The because this write carries, if any.
    pub because: Option<&'a str>,
    /// The head the item was read from.
    pub parent_rev: Option<String>,
}

/// What the trial reads besides the write: the real store (read only) and
/// the file it lives in, for the commands a message prints.
pub struct Env<'a> {
    pub store: &'a EventStore,
    pub db: Option<&'a Path>,
}

pub(crate) fn check_path(check: &Check) -> Option<&str> {
    match check {
        Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } | Check::PathExists { path } => Some(path),
        _ => None,
    }
}

/// A check in words: "forbidden '--force' on 'git push'".
pub(crate) fn describe(check: &Check, bindings: &[Binding]) -> String {
    let anchor = command_anchor(bindings).map(|a| format!(" on '{a}'")).unwrap_or_default();
    let list = |ls: &[String]| ls.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", ");
    match check {
        Check::Forbidden { literals } => format!("forbidden {}{anchor}", list(literals)),
        Check::Requires { when, required, .. } => format!("requires {} after '{}'{anchor}", list(required), gate::shown_literal(when)),
        Check::Contains { path, literal } => format!("contains '{}' in {path}", gate::shown_literal(literal)),
        Check::Absent { path, literal } => format!("absent '{}' in {path}", gate::shown_literal(literal)),
        Check::AbsentAll { path, literals } => format!("absent {} in {path}", list(literals)),
        Check::PathExists { path } => format!("path_exists {path}"),
    }
}

/// The arguments that hang `check`, as the writer would pass them.
pub(crate) fn hang_it(check: &Check) -> String {
    let list = |ls: &[String]| format!("[{}]", ls.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", "));
    match check {
        Check::Forbidden { literals } => format!("check_kind forbidden, check_literals {}", list(literals)),
        // The remember/revise door takes a requires check as check_literals
        // with the trigger first, never a check_path.
        Check::Requires { when, required, .. } => {
            let mut literals = vec![when.clone()];
            literals.extend(required.iter().cloned());
            format!("check_kind requires, check_literals {}", list(&literals))
        }
        Check::Contains { path, literal } => format!("check_kind contains, check_path '{path}', check_literal '{}'", gate::shown_literal(literal)),
        Check::Absent { path, literal } => format!("check_kind absent, check_path '{path}', check_literal '{}'", gate::shown_literal(literal)),
        Check::AbsentAll { path, literals } => format!("check_kind absent_all, check_path '{path}', check_literals {}", list(literals)),
        Check::PathExists { path } => format!("check_kind path_exists, check_path '{path}'"),
    }
}

/// The literal a derived tooth turns on, for disputes and naming.
pub(crate) fn tooth_literal(check: &Check) -> Option<&str> {
    match check {
        Check::Forbidden { literals } | Check::AbsentAll { literals, .. } => literals.first().map(String::as_str),
        Check::Requires { required, .. } => required.first().map(String::as_str),
        Check::Contains { literal, .. } | Check::Absent { literal, .. } => Some(literal),
        Check::PathExists { path } => Some(path),
    }
}

/// `bindings` with a derived tooth's proposed binding FIRST: the tooth was
/// built for that command (a span starting with a command the rule is not
/// bound to, derive (b)), so it is tried, described and hung on it - never
/// on whichever command anchor the rule happened to list first.
pub(crate) fn proposed_first(bindings: &[Binding], proposed: Option<&Binding>) -> Vec<Binding> {
    let Some(p) = proposed else { return bindings.to_vec() };
    let mut out = vec![p.clone()];
    out.extend(bindings.iter().filter(|b| *b != p).cloned());
    out
}

/// `item` without the labels that answer nothing about its tooth: THOR's own
/// `teeth:` label and a `no-literal:`/`no-catch-on-command:` reason tag.
pub(crate) fn without_answer_labels(item: &Item) -> Item {
    let mut out = item.clone();
    out.tags.retain(|t| {
        !t.starts_with(model::store::TEETH_TAG_PREFIX)
            && model::store::teeth_answer(t).is_none()
            && gate::command_teeth_answer(t).is_none()
    });
    out
}

/// How one derived tooth fared.
#[derive(Debug, Clone)]
pub(crate) struct DerivedTrial {
    pub(crate) d: Derived,
    pub(crate) tried: Tried,
    /// Real calls of another session, before the first refused write, that it
    /// refuses: each stops it from forcing (K8(c)).
    pub(crate) stopped: Vec<StoppedForcing>,
    /// Real calls it refuses that do not count, and why.
    pub(crate) not_counting: Vec<String>,
    /// Why the rule with this tooth would not pass the gate or has no room.
    pub(crate) blocked: Option<String>,
    pub(crate) replay: Option<Replay>,
}

impl DerivedTrial {
    pub(crate) fn forces(&self) -> bool {
        let may_force = !matches!(self.d.origin, Origin::History { may_force: false, .. } | Origin::EarlierText { .. });
        may_force && self.tried.bites() && self.stopped.is_empty() && self.blocked.is_none()
    }

    pub(crate) fn bindings(&self, item: &Item) -> Vec<Binding> {
        proposed_first(&item.bindings, self.d.proposed.as_ref())
    }

    /// "forbidden '--force' on 'git push' refuses 'git push --force' and lets
    /// 'git push' and 3 real calls through".
    pub(crate) fn words(&self, item: &Item) -> String {
        let bindings = self.bindings(item);
        let refused: Vec<String> = self.tried.forbidden.iter().map(|(c, _)| format!("'{}'", c.shown)).collect();
        let passed: Vec<String> = self.tried.clean.iter().take(1).map(|(c, _)| format!("'{}'", c.shown)).collect();
        let mut s = format!("{} refuses {}", describe(&self.d.check, &bindings), refused.join(", "));
        if !passed.is_empty() {
            s.push_str(&format!(" and lets {}", passed.join(", ")));
            if let Some(r) = &self.replay {
                let through = r.reached.saturating_sub(r.refused.len());
                if through > 0 {
                    s.push_str(&format!(" and {through} real call(s)"));
                }
            }
            s.push_str(" through");
            if let Some(r) = self.replay.as_ref().filter(|r| r.cut > 0) {
                s.push_str(&format!(" ({} more real call(s) were cut in the log and not tried)", r.cut));
            }
        }
        if let Origin::History { seq, .. } = &self.d.origin {
            s = format!("the check it carried at log seq {seq} ({}) still bites", describe(&self.d.check, &bindings));
        }
        s
    }
}
