use super::*;

// ------------------------------------------------ a dispute and its reason
//
// A dispute (`legitimate_calls`, `may_change`, `accept_refusing`) turns a rule
// that bites into a note that cannot refuse anything, or keeps a check that
// refuses real calls. of 11 disputes one maintenance pass
// saved, 7 were wrong (the disputed literal was the rule's real subject, or a
// better check existed), and nothing had asked the writer why. So a dispute is
// written with a `because` (the write tools refuse one without it), the reason
// lives in the item's history like a revise's, and everything below reads it
// back from the LOG: the evaluation's machine section lists every dispute with
// its reason, the evaluation's batch hands each unverified one to the agent,
// and doctor shows the reason beside it. A dispute from before this (no
// reason) reads as "no reason recorded" everywhere, and THOR's retest never
// carries one forward silently.

/// The fewest characters a dispute's `because` may have.
pub const DISPUTE_REASON_MIN_CHARS: usize = 20;

/// What a dispute of `fields` names, as (argument, calls or spans) - only the
/// arguments the writer used, in the order the door documents them.
pub fn dispute_arguments(fields: &TrialFields) -> Vec<(String, Vec<String>)> {
    [
        ("legitimate_calls", &fields.disputes.legitimate_calls),
        ("may_change", &fields.disputes.may_change),
        ("accept_refusing", &fields.accept_refusing),
    ]
    .into_iter()
    .filter(|(_, values)| !values.is_empty())
    .map(|(name, values)| (name.to_string(), values.clone()))
    .collect()
}

/// The reason the dispute standing at log seq `seq` is kept with: the newest
/// `because` given for it, at or before `seq`, by anyone but THOR's own actors,
/// on ANY write of the item since the dispute began - the write that carried it,
/// or a later revise that only restates the reason (the agent's "confirm the
/// dispute" call changes no field a trial reads, so it has no trial record of
/// its own). THOR's own retest carries a dispute forward under its own name, so
/// its events are looked through. `None` when no writer ever gave one (every
/// dispute stored before the reason was required), or when `seq` carries no
/// dispute.
pub fn dispute_reason(events: &[Event], seq: i64) -> Option<String> {
    let (last, record) = events
        .iter()
        .rev()
        .filter(|e| e.seq <= seq)
        .find_map(|e| trial_of(e).ok().flatten().map(|record| (e.seq, record)))?;
    if dispute_arguments(record.fields()).is_empty() {
        return None;
    }
    let origin = dispute_origin(events, last);
    events
        .iter()
        .rev()
        .filter(|e| e.seq >= origin && e.seq <= seq)
        .filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised))
        .filter(|e| !RESERVED_ACTORS.contains(&e.actor.as_str()))
        .find_map(|e| because_reason(&e.body).map(|r| r.trim().to_string()).filter(|r| !r.is_empty()))
}

/// The log seq where the run of records naming the dispute that `seq` carries
/// began: a retest that carries a dispute forward writes a newer record of the
/// same dispute, and that is not a new dispute.
pub(super) fn dispute_origin(events: &[Event], seq: i64) -> i64 {
    let mut wanted: Option<Vec<(String, Vec<String>)>> = None;
    let mut origin = seq;
    for event in events.iter().rev().filter(|e| e.seq <= seq) {
        let Ok(Some(record)) = trial_of(event) else { continue };
        let arguments = dispute_arguments(record.fields());
        match &wanted {
            None => wanted = Some(arguments),
            Some(first) if *first != arguments => break,
            Some(_) => {}
        }
        origin = event.seq;
    }
    origin
}

/// The dispute `id` stands on today, in words (`dispute_in_words`): `Some` for
/// a note by dispute or a rule kept with accept_refusing, `None` for a rule
/// that carries none.
pub fn current_dispute_in_words(store: &EventStore, id: &str) -> Option<String> {
    let arguments = dispute_arguments(current_record(store, id)?.fields());
    (!arguments.is_empty()).then(|| dispute_in_words(&arguments))
}

/// The reason the dispute `id` stands on today was written with: see
/// `dispute_reason`. `None` for an item that carries no dispute, too.
pub fn current_dispute_reason(store: &EventStore, id: &str) -> Option<String> {
    let events = store.get_events_by_entity(id).ok()?;
    dispute_reason(&events, i64::MAX)
}

/// A later write by the agent that answers a dispute: a revise with a reason
/// (`because`, at least `DISPUTE_REASON_MIN_CHARS` characters - the same
/// floor a dispute needs when it is written) after log seq `after` by anyone
/// but THOR's own actors. It confirms the dispute (the reason restates why) -
/// or it came with the check that replaced the dispute, which no longer
/// carries one.
pub(super) fn dispute_answered_since(events: &[Event], after: i64) -> Option<&Event> {
    events.iter().find(|e| {
        e.seq > after
            && e.kind == EventKind::FactRevised
            && !RESERVED_ACTORS.contains(&e.actor.as_str())
            && because_reason(&e.body).is_some_and(|r| r.trim().chars().count() >= DISPUTE_REASON_MIN_CHARS)
    })
}

/// One dispute an evaluation hands to the agent to verify (`MachinePass::disputes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisputeItem {
    pub id: String,
    /// The log seq of the write that first carried this dispute.
    pub seq: i64,
    /// What it names: (argument, calls or spans), only the arguments used.
    pub arguments: Vec<(String, Vec<String>)>,
    /// The writer's reason; `None` for a dispute stored before one was required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
    /// The files and folders the rule is bound to (its path and dir targets):
    /// where a `may_change` span lives, so call 1 can name the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// Every dispute of `project`'s rules (its own and global) that nobody has
/// answered yet and that was written after log seq `since` (the project's
/// previous evaluation report) or was left over from the previous evaluation's
/// list (`carried`): oldest first, the left-over ones before the rest. A
/// dispute is "answered" once the agent revised the rule with a reason after
/// it was written (`dispute_answered_since`); one that has been replaced by a
/// check is no dispute any more and is not listed. An unreadable log
/// is an error.
pub fn unverified_disputes(store: &EventStore, project: &str, since: i64, carried: &[String]) -> anyhow::Result<Vec<DisputeItem>> {
    let mut found: Vec<(Option<usize>, i64, DisputeItem)> = Vec::new();
    for (id, item) in all_live_items(store)? {
        if !item.kind.can_fire() || !project_applies_to(item.project.as_deref(), Some(project)) {
            continue;
        }
        let Some(record) = current_record(store, &id) else { continue };
        let arguments = dispute_arguments(record.fields());
        if arguments.is_empty() {
            continue;
        }
        let events = store.get_events_by_entity(&id)?;
        let Some(last) = events.iter().rev().find(|e| matches!(trial_of(e), Ok(Some(_)))).map(|e| e.seq) else { continue };
        let origin = dispute_origin(&events, last);
        let left_over = carried.iter().position(|c| *c == id);
        if dispute_answered_since(&events, origin).is_some() || (origin <= since && left_over.is_none()) {
            continue;
        }
        let because = dispute_reason(&events, last);
        let files = item
            .bindings
            .iter()
            .filter_map(|b| match b {
                Binding::Target { kind: crate::item::TargetKind::Path | crate::item::TargetKind::Dir, value } => Some(value.clone()),
                _ => None,
            })
            .collect();
        found.push((left_over, origin, DisputeItem { id, seq: origin, arguments, because, files }));
    }
    found.sort_by(|a, b| {
        match (a.0, b.0) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.1.cmp(&b.1),
        }
        .then_with(|| a.2.id.cmp(&b.2.id))
    });
    Ok(found.into_iter().map(|(_, _, item)| item).collect())
}

/// The dispute on `id`, frozen on `start`'s dispute list, in words, when it
/// is still to be answered: `None` once the rule is gone, off the rule track,
/// carries no dispute any more (a check replaced it), or the agent revised it
/// with a reason after the start. What the filing gate holds a report to.
pub(super) fn dispute_owed(store: &EventStore, id: &str, start: &EvaluationStart) -> anyhow::Result<Option<String>> {
    // Read the log first: an unreadable one is an error here, not "no such rule".
    let events = store.get_events_by_entity(id)?;
    let Ok(item) = show(store, id) else { return Ok(None) };
    if !item.kind.can_fire() {
        return Ok(None);
    }
    let Some(record) = current_record(store, id) else { return Ok(None) };
    let arguments = dispute_arguments(record.fields());
    if arguments.is_empty() {
        return Ok(None);
    }
    if dispute_answered_since(&events, start.frozen.started_seq).is_some() {
        return Ok(None);
    }
    Ok(Some(format!("a dispute ({}) nobody has verified", dispute_in_words(&arguments))))
}

/// A dispute's arguments in words: "may_change ['version'], legitimate_calls ['a call']".
pub fn dispute_in_words(arguments: &[(String, Vec<String>)]) -> String {
    arguments
        .iter()
        .map(|(name, values)| {
            let list = values.iter().map(|v| format!("'{}'", plain(v))).collect::<Vec<_>>().join(", ");
            format!("{name} [{list}]")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The disputes on `start`'s frozen dispute list that are still to be
/// answered, each with its reason in words, in the order they were frozen.
pub fn evaluation_frozen_disputes_owed(store: &EventStore, start: &EvaluationStart) -> anyhow::Result<Vec<(String, String)>> {
    let mut owed = Vec::new();
    for dispute in start.frozen.dispute_list() {
        if credited_to_other_session(store, start, &dispute.id)?.is_some() {
            continue;
        }
        if let Some(why) = dispute_owed(store, &dispute.id, start)? {
            owed.push((dispute.id.clone(), why));
        }
    }
    Ok(owed)
}
