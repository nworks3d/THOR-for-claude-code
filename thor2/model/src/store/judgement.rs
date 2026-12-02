use super::*;

/// The tag an evaluation report carries for one item it could not judge,
/// shaped `not-judgeable:<id>:<reason>`. The explicit "when in doubt, skip"
/// the evaluation routine asks for: a guessed verdict is worse than none, so
/// a skip with a reason settles the item for THIS filing, and the item stays
/// owed store-wide, where doctor and the Stop hook keep asking about it.
pub const NOT_JUDGEABLE_TAG_PREFIX: &str = "not-judgeable:";

/// How long a `not-judgeable` reason must be, trimmed. A reason, not a
/// placeholder: "no" or "skip" say nothing a reader could check.
pub const NOT_JUDGEABLE_REASON_MIN_CHARS: usize = 12;

/// The reason `tags` gives for skipping `id`, when it gives one long enough
/// to count (`NOT_JUDGEABLE_REASON_MIN_CHARS`). Matched against the id as a
/// whole, so an id that itself contains a colon still parses.
pub fn not_judgeable_reason<'a>(tags: &'a [String], id: &str) -> Option<&'a str> {
    tags.iter().find_map(|t| {
        let reason = t.strip_prefix(NOT_JUDGEABLE_TAG_PREFIX)?.strip_prefix(id)?.strip_prefix(':')?.trim();
        (reason.chars().count() >= NOT_JUDGEABLE_REASON_MIN_CHARS).then_some(reason)
    })
}

/// The judgement half of one evaluation's filing: every item this evaluation
/// must settle, and whether each one already is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvaluationJudgement {
    /// Still owed: on the frozen list (fired in this session before the
    /// evaluation started, in `JUDGEMENT_DEBT_AFTER`+ sessions since its last
    /// verdict as of that moment, the most-served
    /// `judgement_list_cap`), no verdict since, and not skipped
    /// with a reason.
    pub owed: Vec<String>,
    /// Given a verdict since the evaluation started, or no longer live.
    pub settled: Vec<String>,
    /// Skipped with a `not-judgeable` reason on the report being filed.
    pub skipped: Vec<String>,
    /// Of the owed ones: given a verdict (or taken off the rule track) by a
    /// THOR call of the evaluating session that is not verified yet, as
    /// (id, log seq of that write). They settle once the turn has ended.
    pub unverified: Vec<(String, i64)>,
    /// Of the settled ones: changed in the window by an attested THOR call of
    /// ANOTHER session, as (id, that session) - settled by that
    /// session, credited to it, and no longer this evaluation's to settle.
    pub credited: Vec<(String, String)>,
}

/// The judgement list of an evaluation of `project` by `session` starting at
/// log position `started_seq` - what its start record freezes
/// (`Frozen::judgement`). An unreadable log gives an empty list; `frozen_now`
/// reads the log first and starts nothing on one.
///
/// THE SET, computed from the log alone: an item belongs to it when, counting
/// only events at or before `started_seq`, it had fired in
/// `JUDGEMENT_DEBT_AFTER`+ SESSIONS (assistant deliveries only, once per
/// session, exactly as the store-wide debt counts) since its own last
/// ATTESTED verdict, AND it fired in `session` at least once at or before the
/// start, OR in another session of `project` (a session served an item scoped
/// exactly to it, `project_sessions_of`) since that last verdict. The second
/// half is what keeps
/// debt that fired in parallel sessions from being on no list, ever
/// Every project's report said "nothing is on the lists" while
/// 12 to 14 items of it owed a verdict); the item's line shows where and when
/// it fired there (`other_session_firings`) and the report can skip it with a
/// `not-judgeable` tag. This is
/// the ONLY place the owner is asked for a judgement: no Stop holds
/// a turn for it any more. It must also still be live,
/// still apply to `project` and still not be pinned. A firing after the start
/// never adds anything, whichever session it came from, which is what keeps
/// the evaluation's own writes - and every rule bound to the `remember` moment
/// they fire - from growing the list while it is being paid.
///
/// THE CAP: at most `judgement_list_cap(owed)` items - a quarter of what could be listed, at
/// least `EVALUATION_JUDGEMENT_LIST_MIN` and at most `EVALUATION_JUDGEMENT_LIST_MAX` - those `session`
/// saw fire first, then the most-served (most sessions) - never everything
/// that is owed at once. The rest stay
/// owed store-wide (doctor's judgement debt) and the next evaluation lists the
/// next ones.
///
/// ONLY ATTESTED VERDICTS RESET A COUNT HERE (D9): a verdict whose recorded
/// verification (`attested_write_seqs`) does not say it came through an
/// attested THOR call - a `serve mark` from a shell, a side-door client, an
/// older binary - resets nothing, so it cannot shrink the list before the
/// evaluation even starts.
pub fn evaluation_judgement_list(store: &EventStore, project: Option<&str>, session: &str, started_seq: i64) -> Vec<String> {
    let mut candidates = evaluation_judgement_candidates(store, project, session, started_seq);
    let cap = judgement_list_cap(candidates.ids.len());
    candidates.ids.truncate(cap);
    candidates.ids
}

/// Every note an evaluation of `project` by `session` could list for a verdict
/// at log position `started_seq`, BEFORE the cap, in the order the cap keeps
/// them (`evaluation_judgement_list` takes the first `judgement_list_cap` of
/// them), and how many of those this session itself saw fire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JudgementCandidates {
    pub ids: Vec<String>,
    pub fired_here: usize,
}

/// The candidates of `evaluation_judgement_list`, uncapped: the set and the
/// order are exactly the ones its doc comment describes. FAILS OPEN to none.
pub fn evaluation_judgement_candidates(
    store: &EventStore,
    project: Option<&str>,
    session: &str,
    started_seq: i64,
) -> JudgementCandidates {
    let Ok(events) = store.firings_and_verdicts() else { return JudgementCandidates::default() };
    let attested = attested_write_seqs(store);
    let live = live_items_for_listing(store);
    // THE OTHER SESSIONS OF THE PROJECT (`project_sessions_of`): an owed item
    // that fired in one of them since its last verdict is reachable by this
    // evaluation even when this session never saw it fire. (No lower bound
    // than the item's own last verdict: a bound at the previous evaluation
    // would drop what that evaluation's cap left over, which the cap promises
    // the next evaluation.)
    let own: HashSet<&str> = match project {
        Some(p) => live.iter().filter(|(_, it)| it.project.as_deref() == Some(p)).map(|(id, _)| id.as_str()).collect(),
        None => HashSet::new(),
    };
    let project_sessions = project_sessions_of(&events, &own, started_seq);
    // The firings of each item since its last verdict, as of the start. An
    // item counts once per session, and only for the firings that
    // still count (`counted_sessions`: a place it is no longer bound to is no
    // place to judge it at).
    let mut servings: HashMap<&str, Vec<(i64, String)>> = HashMap::new();
    let mut last_verdict: HashMap<&str, i64> = HashMap::new();
    for (seq, kind, id, actor, event_session) in &events {
        if *seq > started_seq {
            continue;
        }
        match kind {
            EventKind::ItemServed if actor == ASSISTANT_DELIVERY_ACTOR => {
                servings.entry(id.as_str()).or_default().push((*seq, event_session.clone()));
            }
            EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise if attested.contains(seq) => {
                servings.insert(id.as_str(), Vec::new());
                last_verdict.insert(id.as_str(), *seq);
            }
            _ => {}
        }
    }
    let mut sessions_at_start: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut fired_here: HashSet<&str> = HashSet::new();
    let mut fired_in_project: HashSet<&str> = HashSet::new();
    for (id, list) in &servings {
        let counted = counted_sessions(store, id, list);
        if counted.contains(session) {
            fired_here.insert(id);
        }
        if counted.iter().any(|s| project_sessions.contains(s.as_str())) {
            fired_in_project.insert(id);
        }
        sessions_at_start.insert(id, counted);
    }
    // An item that fired only in other sessions, and only at places the serving
    // record holds nothing of, cannot be judged from this session: it is not
    // put on the list until it fires somewhere a session can see.
    let unseen: HashSet<String> = match project {
        Some(p) => {
            let elsewhere_only: Vec<String> = sessions_at_start
                .iter()
                .filter(|(id, sessions)| sessions.len() >= JUDGEMENT_DEBT_AFTER && !fired_here.contains(**id) && fired_in_project.contains(**id))
                .map(|(id, _)| id.to_string())
                .collect();
            other_session_firings(store, session, p, &elsewhere_only, started_seq)
                .into_iter()
                .filter(|(_, f)| f.triggers.iter().all(|t| t == FIRED_WITHOUT_TRIGGER))
                .map(|(id, _)| id)
                .collect()
        }
        None => HashSet::new(),
    };
    let skipped_at = skip_seqs(store, project, started_seq);
    let live_by_id: HashMap<&str, &Item> = live.iter().map(|(id, it)| (id.as_str(), it)).collect();
    // (fired in this session, filing seq of the newest counting report that
    // skipped it since its last verdict, sessions served, id)
    let mut owed: Vec<(bool, Option<i64>, usize, String)> = sessions_at_start
        .iter()
        .filter(|(id, sessions)| {
            sessions.len() >= JUDGEMENT_DEBT_AFTER
                && (fired_here.contains(**id) || fired_in_project.contains(**id))
                && !unseen.contains(**id)
        })
        .filter_map(|(id, sessions)| {
            let item = live_by_id.get(id)?;
            let pinned = item.bindings.iter().any(|b| matches!(b, Binding::Always));
            let skipped = skipped_at.get(*id).copied().filter(|skip| *skip > last_verdict.get(id).copied().unwrap_or(0));
            // A counting report skipped it as not judgeable and it has not fired
            // since: nothing new to judge it by, so it waits until it fires again
            // (otherwise the same unjudgeable item came back at every evaluation).
            let fired_since_skip = |skip: i64| servings.get(id).is_some_and(|l| l.iter().any(|(s, _)| *s > skip));
            if skipped.is_some_and(|skip| !fired_since_skip(skip)) {
                return None;
            }
            (!pinned && project_applies_to(item.project.as_deref(), project))
                .then(|| (fired_here.contains(id), skipped, sessions.len(), id.to_string()))
        })
        .collect();
    // THE CAP: what this session saw fire first; then what no counting report
    // skipped since the item's last verdict, the most-served first; then the
    // skipped ones that fired again since their skip, the one skipped longest
    // ago first (a skipped one that did not fire since is left out above, so
    // the same unjudgeable items do not come back at every evaluation and the
    // rest are reached). Ties by id so
    // the list is the same on every read of the same log. The rest stay owed
    // store-wide.
    owed.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.is_some().cmp(&b.1.is_some()))
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    let fired_here = owed.iter().filter(|o| o.0).count();
    JudgementCandidates { ids: owed.into_iter().map(|(_, _, _, id)| id).collect(), fired_here }
}

// ------------------------------------------------ pinned notes to re-read
//
// THE GAP. A pinned (Always-bound) note is the owner's standing choice, so decay
// never hides it and the judgement list never asks about it. Measured on the
// owner's memory: 12 pinned notes were 59% of everything injected in a
// benchmark, 32 of 49 pinned notes had never been examined by anything, and
// nobody ever judged them. The evaluation therefore RE-READS a few of them each
// time - and what it asks is a re-read, never a verdict that could unpin one: the
// assistant confirms the note (a useful mark: still right, still needed at every
// start) or makes its text right or shorter (a revise). An unpin is never asked
// for, suggested or counted; a pinned note that should not be pinned is the
// owner's call, and the assistant is told to say so instead of doing it.

/// The most pinned notes one evaluation lists for a re-read.
pub const EVALUATION_REREAD_LIST: usize = 3;

/// A pinned note is listed again no sooner than this many days after it was last
/// listed, confirmed or rewritten.
pub const REREAD_MIN_DAYS: i64 = 30;

/// The unix time near a log position: the `served_at` of the nearest earlier
/// serving (an event carries no time of its own, so this is a lower bound).
pub fn time_near_seq(store: &EventStore, seq: i64) -> Option<i64> {
    for s in (seq.saturating_sub(400)..=seq).rev() {
        let Ok(Some(event)) = store.get_event_by_seq(s) else { continue };
        if event.kind != EventKind::ItemServed {
            continue;
        }
        if let Some(at) = serde_json::from_str::<crate::served::ItemServed>(&event.body)
            .ok()
            .and_then(|b| crate::served::unix_from_iso8601(&b.served_at))
        {
            return Some(at);
        }
    }
    None
}

/// The unix time near a log position when nothing earlier carries one: the
/// `served_at` of the nearest LATER serving. A write has no time of its own and
/// a fresh install writes its notes before anything is served, so there is no
/// earlier time to lean on; the first serving after it is the closest honest
/// stand-in (the first session starts right after the install).
pub fn time_after_seq(store: &EventStore, seq: i64) -> Option<i64> {
    for s in seq + 1..=seq + 400 {
        let Ok(Some(event)) = store.get_event_by_seq(s) else { break };
        if event.kind != EventKind::ItemServed {
            continue;
        }
        if let Some(at) = serde_json::from_str::<crate::served::ItemServed>(&event.body)
            .ok()
            .and_then(|b| crate::served::unix_from_iso8601(&b.served_at))
        {
            return Some(at);
        }
    }
    None
}

/// The pinned notes an evaluation of `project` starting at `started_unix` (log
/// position `started_seq`) lists for a re-read: at most
/// `EVALUATION_REREAD_LIST`, the ones reviewed longest ago first (never reviewed
/// first), and none that was reviewed in the last `REREAD_MIN_DAYS` days.
///
/// A note is a candidate when it is a live Rule or Orientation with an `Always`
/// binding that is served in this project (its own, or global), and was served
/// at least once (a note nobody saw fire cannot be confirmed). It was REVIEWED
/// at the newest of: an evaluation that listed it (the start record's own
/// time; a void or superseded evaluation does not count), an attested useful
/// or noise mark of it, and its own last write (a rewrite or a pin is a look
/// at it, dated by the nearest serving before it). FAILS OPEN to an empty list
/// on an unreadable log.
pub fn evaluation_reread_list(store: &EventStore, project: Option<&str>, started_unix: i64, started_seq: i64) -> Vec<String> {
    let live = live_items_for_listing(store);
    let candidates: Vec<(&String, &Item)> = live
        .iter()
        .filter(|(_, it)| it.kind.can_fire() && it.bindings.iter().any(|b| matches!(b, Binding::Always)))
        .filter(|(_, it)| project_applies_to(it.project.as_deref(), project))
        .map(|(id, it)| (id, it))
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let Ok(firings) = store.firings_and_verdicts() else { return Vec::new() };
    let served: HashSet<&str> = firings
        .iter()
        .filter(|(seq, kind, _, actor, _)| *seq <= started_seq && *kind == EventKind::ItemServed && actor == ASSISTANT_DELIVERY_ACTOR)
        .map(|(_, _, id, _, _)| id.as_str())
        .collect();

    // When each pinned note was last LISTED by an evaluation that was not
    // closed as void or superseded.
    let mut reviewed: HashMap<&str, i64> = HashMap::new();
    if let Ok(events) = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised], 0) {
        for start in starts_in(&events) {
            if start.frozen.void.is_some() || start.frozen.superseded.is_some() || start.seq > started_seq {
                continue;
            }
            for id in &start.frozen.reread {
                if let Some((known, _)) = candidates.iter().find(|(c, _)| *c == id) {
                    let at = reviewed.entry(known.as_str()).or_insert(0);
                    *at = (*at).max(start.frozen.started_unix);
                }
            }
        }
    }
    // An attested verdict of it.
    let attested = attested_write_seqs(store);
    if let Ok(marks) = store.events_of_kinds(&[EventKind::ItemMarkedUseful, EventKind::ItemMarkedNoise], 0) {
        for event in marks.iter().filter(|e| e.seq <= started_seq && attested.contains(&e.seq)) {
            let Some((known, _)) = candidates.iter().find(|(c, _)| **c == event.entity_id) else { continue };
            let at = serde_json::from_str::<serde_json::Value>(&event.body)
                .ok()
                .and_then(|v| v.get("marked_at").and_then(|a| a.as_str()).and_then(crate::served::unix_from_iso8601));
            if let Some(at) = at {
                let slot = reviewed.entry(known.as_str()).or_insert(0);
                *slot = (*slot).max(at);
            }
        }
    }

    let min_gap = REREAD_MIN_DAYS * 86_400;
    let mut due: Vec<(Option<i64>, String)> = Vec::new();
    for (id, _) in candidates {
        if !served.contains(id.as_str()) {
            continue;
        }
        // Its own last write: a rewrite (or a pin) is a look at it too.
        let written = store
            .get_events_by_entity(id)
            .ok()
            .and_then(|events| events.iter().filter(|e| e.seq <= started_seq && writes_the_item(e.kind)).map(|e| e.seq).max())
            .and_then(|seq| time_near_seq(store, seq).or_else(|| time_after_seq(store, seq)));
        let last =[reviewed.get(id.as_str()).copied(), written].into_iter().flatten().max();
        if last.is_some_and(|at| started_unix.saturating_sub(at) < min_gap) {
            continue;
        }
        due.push((last, id.clone()));
    }
    // Never reviewed first, then the one reviewed longest ago; ties by id.
    due.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    due.truncate(EVALUATION_REREAD_LIST);
    due.into_iter().map(|(_, id)| id).collect()
}

// ------------------------------------------------ pinned notes taken down
//
// The owner's rule: a pinned note comes down only when it is proven STALE, without
// use AND without a replacement. The tool server enforces it (`serve::unpin_gate`)
// for the unpin tool, for a revise that removes `Always` and for a retract of a
// pinned note. THE REAL PROTECTION IS TRANSPARENCY, not any one check: whatever a
// determined writer manages to get past a gate, EVERY note taken down through a
// tool call is listed here for the owner, whatever its reason, with how the tool
// server let it through - recorded in the event's own `att.unpin` field by the tool
// server, never read out of the writer's reason text.

/// One pinned note taken down through a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolUnpin {
    pub id: String,
    /// "unpinned" or "retracted".
    pub how: &'static str,
    pub stamp: UnpinStamp,
    /// The reason the writer gave (for the owner's words, the quoted message).
    pub because: String,
    pub seq: i64,
}

/// Every pinned note taken down through a tool call at a log position after
/// `after_seq` (up to `until_seq`): a revise that dropped `Always`, or a retract of
/// a note that was pinned, carrying the tool server's `att.unpin` stamp. An older
/// write with no stamp is not listed. FAILS OPEN to none.
pub fn tool_unpins(store: &EventStore, after_seq: i64, until_seq: i64) -> Vec<ToolUnpin> {
    let Ok(events) = store.events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised, EventKind::FactRetracted], 0) else {
        return Vec::new();
    };
    let mut pinned: HashMap<&str, bool> = HashMap::new();
    let mut out = Vec::new();
    for event in &events {
        let (how, now) = if event.kind == EventKind::FactRetracted {
            ("retracted", false)
        } else {
            let Ok(item) = parse_body(&event.body) else { continue };
            ("unpinned", item.bindings.iter().any(|b| matches!(b, Binding::Always)))
        };
        let was = pinned.insert(event.entity_id.as_str(), now).unwrap_or(false);
        if !(was && !now) || event.seq <= after_seq || event.seq > until_seq {
            continue;
        }
        let Some(stamp) = att_of(&event.body).and_then(|a| a.unpin) else { continue };
        let because = if how == "retracted" { tombstone_reason(&event.body) } else { because_reason(&event.body).unwrap_or_default() };
        out.push(ToolUnpin { id: event.entity_id.clone(), how, stamp, because, seq: event.seq });
    }
    out
}

/// The line the owner reads for one of them, in doctor and in the machine section.
pub fn unpin_line(u: &ToolUnpin) -> String {
    let id = plain(&u.id);
    let reason = plain(&u.because);
    match (u.stamp.witnessed, u.stamp.kind.as_str()) {
        (_, UNPIN_FOLDED) => format!(
            "{} folded into {}: {id}, {reason}",
            u.how,
            plain(u.stamp.into.as_deref().unwrap_or("another pinned note"))
        ),
        (true, _) => format!("{} on the owner's own words: {id}, \"{reason}\"", u.how),
        (false, UNPIN_CHECK_FAILED) => {
            format!("{} without the owner's own words, proven out of date (its check failed): {id}, {reason}", u.how)
        }
        (false, _) => format!("{} without the owner's own words, no check and no recent use: {id}, {reason}", u.how),
    }
}

// ------------------------------------------------ that the evaluating session read a note

/// The entity a session's note reads are recorded on.
pub fn note_read_entity(session_id: &str) -> String {
    format!("note-read:{session_id}")
}

/// One `get` of a note that THOR read in a session's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRead {
    pub id: String,
    pub tool_use_id: String,
    /// When the transcript line was written, unix seconds.
    pub at: i64,
}

/// Record that the transcript of `session_id` holds a `get` of `read.id`, once per
/// `tool_use_id`: ONE `gate_stood_aside` by the attester on `note_read_entity`.
pub fn record_note_read(store: &mut EventStore, session_id: &str, actor: SystemActor, read: &NoteRead) -> Result<Option<Event>, WriteError> {
    if actor.name() != ATTESTER_ACTOR {
        return Err(WriteError::Refused(Refusal {
            problem: format!("a note read is recorded by THOR's attester only, not by '{}'", actor.name()),
            fix: "let the Stop hook record it (serve::attest::record_note_reads)".to_string(),
        }));
    }
    let entity = note_read_entity(session_id);
    let events = store.get_events_by_entity(&entity).map_err(|e| WriteError::Store(e.into()))?;
    if note_reads_in(&events).iter().any(|r| r.tool_use_id == read.tool_use_id) {
        return Ok(None);
    }
    let name = fence(store, actor.into(), &entity)?;
    let body = serde_json::json!({ "note_read": { "id": read.id, "tool_use_id": read.tool_use_id, "at": read.at } }).to_string();
    store
        .append_event(session_id, session_id, name, EventKind::GateStoodAside, &entity, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// Every note read the attester recorded in `events` (one entity's events).
pub fn note_reads_in(events: &[Event]) -> Vec<NoteRead> {
    events
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR)
        .filter_map(|e| serde_json::from_str::<serde_json::Value>(&e.body).ok())
        .filter_map(|body| {
            let r = body.get("note_read")?;
            Some(NoteRead {
                id: r.get("id")?.as_str()?.to_string(),
                tool_use_id: r.get("tool_use_id")?.as_str()?.to_string(),
                at: r.get("at")?.as_i64()?,
            })
        })
        .collect()
}

/// The re-read half of one evaluation's filing, split by state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvaluationReread {
    /// Still owed: no useful mark that follows a read of the note, and no rewrite
    /// of its text, by an attested THOR call of the evaluating session since the
    /// start.
    pub owed: Vec<String>,
    /// Confirmed (a useful mark after reading it with `get`) or rewritten (a revise
    /// that changed its text) by an attested THOR call of the evaluating session,
    /// taken down on the owner's own words, or changed by another session's
    /// attested call.
    pub settled: Vec<String>,
    /// Of the owed ones: confirmed or rewritten by a THOR call of the evaluating
    /// session that is not verified yet, as (id, log seq).
    pub unverified: Vec<(String, i64)>,
    /// Of the owed ones: unpinned by the evaluating session WITHOUT the owner's own
    /// words. An unpin of that kind is never an outcome - they stay owed until the
    /// note is pinned again and confirmed or rewritten.
    pub unpinned: Vec<String>,
    /// Of the owed ones: given a useful mark, but the evaluating session never
    /// read the note with `get` after the evaluation started (a rubber stamp).
    pub unread: Vec<String>,
}

/// What `start`'s frozen re-read list still owes. A listed note is SETTLED by one
/// of three things, each read from the RECORDED verification of the write
/// (`recorded_write_verdicts`): a revise that changed its TEXT, or a useful mark
/// that follows a read of the note (the session called `get` for that id after the
/// evaluation started, recorded from its transcript by `record_note_read`), both
/// by an attested THOR call of the evaluating session and only while the note is
/// still pinned; or the note taken down on the OWNER'S OWN WORDS (a stamped unpin
/// the hook witnessed). A noise mark never reaches the log for a pinned note, a
/// tag or a reason settles nothing, and an unpin without the owner's words is no
/// outcome: it leaves the note owed. A listed note that is gone, or that someone
/// else unpinned, is no longer this report's to settle.
pub fn evaluation_reread_owed(store: &EventStore, start: &EvaluationStart) -> EvaluationReread {
    let session = start.frozen.session.as_str();
    let started_seq = start.frozen.started_seq;
    let live = live_items_for_listing(store);
    let live_by_id: HashMap<&str, &Item> = live.iter().map(|(id, it)| (id.as_str(), it)).collect();
    let reads = store.get_events_by_entity(&note_read_entity(session)).map(|e| note_reads_in(&e)).unwrap_or_default();
    let read_since_start = |id: &str| reads.iter().any(|r| r.id == id && r.at >= start.frozen.started_unix);
    let mut result = EvaluationReread::default();
    for id in &start.frozen.reread {
        let Ok(events) = store.get_events_by_entity(id) else {
            result.owed.push(id.clone());
            continue;
        };
        let Some(now) = live_by_id.get(id.as_str()) else { continue };
        let Some(at_start) = item_before(&events, started_seq + 1) else { continue };
        if !at_start.bindings.iter().any(|b| matches!(b, Binding::Always)) {
            continue;
        }
        let verified = recorded_write_verdicts(&events);
        let after = |e: &&Event| e.seq > started_seq;
        let pinned_now = now.bindings.iter().any(|b| matches!(b, Binding::Always));
        if !pinned_now {
            let ours: Vec<&Event> = events
                .iter()
                .filter(after)
                .filter(|e| changes_an_item(e.kind))
                .filter(|e| attested_for_session(&verified, e.seq, session) || write_door(e, &verified, session) == WriteDoor::Pending)
                .collect();
            let on_owner_words = ours.iter().any(|e| att_of(&e.body).and_then(|a| a.unpin).is_some_and(|u| u.witnessed));
            if on_owner_words {
                result.settled.push(id.clone());
            } else if !ours.is_empty() {
                result.unpinned.push(id.clone());
                result.owed.push(id.clone());
            }
            continue;
        }
        let confirmed: Vec<&Event> = events.iter().filter(after).filter(|e| e.kind == EventKind::ItemMarkedUseful).collect();
        let rewritten: Vec<&Event> = events
            .iter()
            .filter(after)
            .filter(|e| e.kind == EventKind::FactRevised)
            .filter(|e| item_before(&events, e.seq + 1).is_some_and(|after_it| after_it.text != at_start.text))
            .collect();
        let rewrote = rewritten.iter().any(|e| attested_for_session(&verified, e.seq, session));
        let marked = confirmed.iter().any(|e| attested_for_session(&verified, e.seq, session));
        if rewrote || (marked && read_since_start(id)) || credited_in(&events, started_seq, session).is_some() {
            result.settled.push(id.clone());
        } else {
            if marked {
                result.unread.push(id.clone());
            }
            if let Some(e) = confirmed
                .iter()
                .chain(rewritten.iter())
                .rev()
                .find(|e| write_door(e, &verified, session) == WriteDoor::Pending)
            {
                result.unverified.push((id.clone(), e.seq));
            }
            result.owed.push(id.clone());
        }
    }
    result
}

/// For each item id: the filing seq of the NEWEST counting evaluation report
/// of `project`, filed at or before `until_seq`, that skipped it with a
/// `not-judgeable` tag. Empty without a project.
pub(super) fn skip_seqs(store: &EventStore, project: Option<&str>, until_seq: i64) -> HashMap<String, i64> {
    let mut out: HashMap<String, i64> = HashMap::new();
    let Some(project) = project else { return out };
    for (_, v) in evaluation_validations(store) {
        if !v.valid || v.project.as_deref() != Some(project) || v.report_seq > until_seq || !validation_still_counts(store, &v) {
            continue;
        }
        let Ok(report) = show(store, &v.report) else { continue };
        for tag in &report.tags {
            let Some(rest) = tag.strip_prefix(NOT_JUDGEABLE_TAG_PREFIX) else { continue };
            // The id is everything before the last colon that leaves a long
            // enough reason (ids may contain colons).
            for (at, _) in rest.match_indices(':') {
                let id = &rest[..at];
                if not_judgeable_reason(std::slice::from_ref(tag), id).is_some() {
                    let seq = out.entry(id.to_string()).or_insert(0);
                    *seq = (*seq).max(v.report_seq);
                    break;
                }
            }
        }
    }
    out
}

/// The set one evaluation must settle, split by state. `report_tags` are the
/// tags of the report being filed - only its `not-judgeable` entries are
/// read. An unreadable log gives an empty result; the filing gate reads the log first and
/// refuses on one (`check_evaluation_report_filing`).
///
/// THE LIST is the one the evaluation's start record froze
/// (`Frozen::judgement`): what fired in the evaluating session before it
/// started. before the list was frozen: a session
/// filed its report eight times and was refused eight times, each time on a
/// different, growing list (14, 6, 13, 4, 4, 1, 5, 4) - the evaluation's own
/// writes and parallel sessions kept pushing items over the threshold - and
/// it ended up marking sixty items useful, some it had never seen fire.
///
/// WHAT SETTLES AN ITEM ON IT, each read from the RECORDED
/// verification of a write (`recorded_write_verdicts`), never from who the
/// log says wrote it:
/// - a verdict (`mark`) after the start whose verification says it came
///   through an attested THOR call of the evaluating session (its subagents
///   included). A verdict from another session, or one outside an attested
///   call (a `serve mark` from a shell, a side-door client), settles nothing;
/// - the item gone from the rule track since the start - retracted, archived,
///   or revised into a Report (folding a duplicate into another item is
///   legitimate work) - when the write that took it off is attested for the
///   evaluating session. The same change through any other door settles
///   nothing: the item stays owed, and the report can still skip it with a
///   reason (`not-judgeable`);
/// - a `not-judgeable:<id>:<reason>` tag on the report skips it for this
///   filing (the item stays owed store-wide).
///
/// A PINNED item is skipped: neither owed nor settled (mark refuses a pinned
/// item, so a verdict could never be given).
pub fn evaluation_judgement_owed(store: &EventStore, start: &EvaluationStart, report_tags: &[String]) -> EvaluationJudgement {
    let project = Some(start.frozen.project.as_str());
    let session = start.frozen.session.as_str();
    let started_seq = start.frozen.started_seq;
    let list = start.frozen.judgement.clone();
    let live = live_items_for_listing(store);
    let live_by_id: HashMap<&str, &Item> = live.iter().map(|(id, it)| (id.as_str(), it)).collect();
    let mut result = EvaluationJudgement::default();
    for id in list {
        let Ok(events) = store.get_events_by_entity(&id) else {
            result.owed.push(id);
            continue;
        };
        let verified = recorded_write_verdicts(&events);
        let after = |e: &&Event| e.seq > started_seq;
        // Archived, or revised into a Report, since the start: its head then
        // is a Report while the one it had at the start was not.
        let kind_at_start = events
            .iter()
            .filter(|e| e.seq <= started_seq && writes_the_item(e.kind))
            .filter_map(|e| parse_body(&e.body).ok())
            .next_back()
            .map(|item| item.kind);
        let gone = match live_by_id.get(id.as_str()) {
            None => true,
            Some(item) => item.kind == Kind::Report && kind_at_start.is_some_and(|k| k != Kind::Report),
        };
        if gone {
            // Gone since the start: settled only when the write that took it
            // off the rule track is the evaluating session's own attested call.
            let last_write = events
                .iter()
                .filter(after)
                .filter(|e| writes_the_item(e.kind) || e.kind == EventKind::FactRetracted)
                .max_by_key(|e| e.seq);
            if last_write.is_some_and(|e| attested_for_session(&verified, e.seq, session)) {
                result.settled.push(id);
            } else if let Some((other, _)) = credited_in(&events, started_seq, session) {
                result.credited.push((id.clone(), other));
                result.settled.push(id);
            } else if not_judgeable_reason(report_tags, &id).is_some() {
                result.skipped.push(id);
            } else {
                if let Some(e) = last_write.filter(|e| write_door(e, &verified, session) == WriteDoor::Pending) {
                    result.unverified.push((id.clone(), e.seq));
                }
                result.owed.push(id);
            }
            continue;
        }
        let item = live_by_id[id.as_str()];
        if item.bindings.iter().any(|b| matches!(b, Binding::Always)) || !project_applies_to(item.project.as_deref(), project) {
            continue;
        }
        let marks: Vec<&Event> = events
            .iter()
            .filter(after)
            .filter(|e| matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise))
            .collect();
        let judged = marks.iter().any(|e| attested_for_session(&verified, e.seq, session));
        if judged {
            result.settled.push(id);
        } else if let Some((other, _)) = credited_in(&events, started_seq, session) {
            // Changed by another session's attested THOR call: the
            // item this session saw fire is not the item that stands now, so
            // it is that session's, never a void of this evaluation.
            result.credited.push((id.clone(), other));
            result.settled.push(id);
        } else if not_judgeable_reason(report_tags, &id).is_some() {
            result.skipped.push(id);
        } else {
            if let Some(e) = marks.iter().rev().find(|e| write_door(e, &verified, session) == WriteDoor::Pending) {
                result.unverified.push((id.clone(), e.seq));
            }
            result.owed.push(id);
        }
    }
    result
}

/// The highest creation seq among this project's own live evaluation
/// reports - `0` when it has none yet, so "since the previous report" reads
/// as "since the beginning of the log" for a project's first-ever
/// evaluation. EXACT-project match (never `project_applies_to`'s "or global"
/// rule: a report filed for one project must never silence another's debt).
/// It only orders the machine pass ("fired since the previous report") and
/// doctor's batch preview; whether a report COUNTS as the project's
/// evaluation is the Stop-time validator's answer
pub fn newest_evaluation_report_seq(store: &EventStore, project: Option<&str>) -> i64 {
    live_items_for_listing(store)
        .into_iter()
        .filter(|(_, item)| item.kind == Kind::Report)
        .filter(|(_, item)| item.project.as_deref() == project)
        .filter(|(_, item)| item.tags.iter().any(|t| t == EVALUATION_REPORT_TAG))
        .filter_map(|(id, _)| store.get_events_by_entity(&id).ok()?.first().map(|e| e.seq))
        .max()
        .unwrap_or(0)
}
