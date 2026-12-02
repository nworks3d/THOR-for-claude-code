use super::*;

/// Where this session's watermark lives: the store's tip as it stood when the
/// session began, keyed by session id, in a sidecar beside the store - the
/// same shape and the same place as every other per-session marker this
/// binary keeps.
pub(crate) fn watermark_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, "session-watermark.json")
}

/// Record where the log stood when this session started, once. Called from the
/// SessionStart arm; best effort, like every sidecar here - a watermark that
/// cannot be written means the crowding debt stays quiet, never that a turn
/// breaks.
pub(crate) fn record_session_watermark(db_path: &Path, session_id: &str) {
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return };
    let Ok((tip, _)) = store.contiguous_tip() else { return };
    let path = watermark_path(db_path);
    // Read and rewritten under the file's lock: two sessions doing this at
    // the same moment each wrote the file from its own reading, and one entry was lost.
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&path));
    let mut marks: std::collections::BTreeMap<String, i64> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    // Never move a watermark that already exists: a session start that fires
    // twice (a resume, a compact) must not forgive what was written between.
    marks.entry(session_id.to_string()).or_insert(tip);
    if let Ok(text) = serde_json::to_string(&marks) {
        let _ = serve::store_dir::write(&path, text);
    }
}

/// Where the log stood when this session started, or `None` when no watermark
/// was ever recorded for it. `None` means silence, deliberately: a session
/// whose start was never seen (an older install, a hook that failed to write)
/// must not be handed every crowded fact in the store as though it made them.
pub(crate) fn session_watermark(db_path: &Path, session_id: &str) -> Option<i64> {
    let text = std::fs::read_to_string(watermark_path(db_path)).ok()?;
    let marks: std::collections::BTreeMap<String, i64> = serde_json::from_str(&text).ok()?;
    marks.get(session_id).copied()
}

///
/// Does this item ACTUALLY reach a block at one of its own bindings, as the
/// real ranker decides it?
///
/// Why: `model::store::capacity` counts rivals of the same
/// weight or heavier and calls the pool full at `MAX_ITEMS`. That is right for
/// a WRITE-time note: it is a warning, deliberately pessimistic, and the gate
/// itself refuses only when every rival is strictly HEAVIER - see `capacity`'s
/// own doc comment for why equal weight is a note and not a refusal. It is the
/// wrong test for a debt that holds the turn. Equal-weight rivals outrank
/// nothing; closeness and the promotion prior settle those ties at serve time,
/// so an item can sit third of four in the real block while the estimate still
/// calls its pool full.
///
/// a fact was folded out of a 24-claimant pool into the
/// shown four, `why` put it third of four, and the debt went on demanding an
/// answer about it every turn. That is the one shape of message this system is
/// least allowed to have - a report that no longer matches what is true. Worse,
/// the only way offered to silence it was the `crowded-on-purpose` tag, so
/// fixing the problem properly led straight to recording a decision that is
/// false.
///
/// So the estimate stays the TRIGGER and the real ranker becomes the JUDGE:
/// only an item that reaches no block at ANY of its bindings still owes an
/// answer.
pub(crate) fn reaches_a_block(store: &EventStore, id: &str, item: &model::item::Item) -> bool {
    use model::item::Binding;
    for binding in &item.bindings {
        // Pinned: `session_start` serves it whole at every session start, so it
        // never competes for a place and can never be crowded out of one.
        if matches!(binding, Binding::Always) {
            return true;
        }
        let mut input = ServeInput { project: item.project.clone(), ..Default::default() };
        match binding {
            Binding::Moment(action) => input.moments.push(*action),
            // A DIRECTORY binding reaches no automatic surface: a file touch
            // offers the path, never its parent, so `rank::select` drops it
            // before comparing anything (see `model::store::capacity`). Feeding
            // it back as a Dir target here would match it against itself and
            // report an item as reachable that a real session can never see.
            Binding::Target { kind: model::item::TargetKind::Dir, .. } => continue,
            Binding::Target { kind, value } => {
                input.targets.push((*kind, value.clone()));
                // The real surface carries the command or path as context and
                // `rank::closeness` reads it. The binding's own value is the
                // closest honest stand-in for the moment this item was written
                // for; leaving it empty would score every candidate alike and
                // measure a ranking nobody ever sees.
                input.context = value.clone();
            }
            Binding::Always => continue,
        }
        if serve::serve(store, &input).selection.shown.iter().any(|r| r.id == id) {
            return true;
        }
    }
    false
}

/// Whether a write above the watermark can be this session's own.
///
/// The watermark alone cannot tell, so two things are read off the event
/// itself. (1) A write by one of THOR's own actors (`RESERVED_ACTORS`: the
/// retest pass, repair, migration, the machine's notes) is never the
/// session's work, even when it ran from inside the session: measured
/// The install ran `serve retest --all --apply` from a session and
/// its 1586 revisions (session id "retest") were then named one per turn as
/// "stored this session". (2) A write stamped with a DIFFERENT real session id
/// is another session's. The two shared constants a write carries when it has
/// no session of its own ("mcp" from the tool server without a session hint,
/// "cli" from the command line) still read as ours, exactly as before: the
/// watermark and the project filter below stay the boundary for those.
pub(crate) fn written_by_a_session_write(event: &thor_core::event_store::Event, session_id: &str) -> bool {
    if model::store::RESERVED_ACTORS.contains(&event.actor.as_str()) {
        return false;
    }
    matches!(event.session_id.as_str(), "mcp" | "cli") || event.session_id == session_id
}

/// The crowded facts THIS session wrote and has not dealt with.
///
/// WHY THIS IS FORCED AND THE EVALUATION IS NOT. The write response already
/// says "this may well never be shown there" the moment somebody stores a fact
/// onto a full pool. Saying it was not enough: measured across two real
/// sessions, the note was reported and then left alone, and the fact stayed
/// invisible. A maintenance step that depends on somebody remembering is the
/// same shape as the useful-mark was before it was fixed - it works exactly as
/// often as people feel like it.
///
/// So this holds the turn, like the judgement debt does, and for the same
/// reason: it is the only thing that ever produced maintenance. It is asked
/// BEFORE that older debt because this answer decays - the person who wrote
/// the fact still knows what it was for, and tomorrow nobody does.
///
/// WHAT "THIS SESSION" MEANS HERE, AND WHY IT IS NOT THE SESSION ID. A first
/// version filtered events on `session_id` and was UNREACHABLE in real use:
/// every write through the tool server is stamped with the constant "mcp"
/// (`mcp::SESSION_ID`), never the caller's own session, so the Stop hook -
/// which does know the real one - matched nothing and the debt never fired.
/// Its unit tests passed because they handed the same id to both sides. Found
/// by a real session running the test end to end and reporting that a write
/// simply did not block. (the tool server stamps a write with
/// its `CLAUDE_CODE_SESSION_ID` when it has one - a hint fixed when the server
/// started, still "mcp" without one - so the watermark stays the boundary.)
///
/// So the boundary is a WATERMARK: the store's tip as it stood when this
/// session started (`session_watermark`). Anything written above it was
/// written during this session, whoever stamped it.
///
/// Beyond that watermark it holds no state. `capacity` is a pure function of
/// the store as it stands now, so the debt clears by construction the moment
/// the fact is folded away, re-anchored somewhere with room, or retracted.
///
/// It only ever asks about what THIS session made. A session that stores
/// nothing never sees it, and it never becomes a backlog nag about older mess.
/// THE THING THE OWNER ASKED FOR THREE DAYS RUNNING, and did not have until
/// The system finding, by itself, which facts deserve to reach the
/// gate.
#[cfg(test)]
pub(crate) fn crowding_debt(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    current_project: Option<&str>,
) -> Option<String> {
    crowding_debt_within(store, db_path, session_id, current_project, &serve::stop_budget::StopBudget::unlimited())
}

/// `crowding_debt` that examines only what is new since this session's last
/// look (`serve::crowding_seen`): the notes written above the stored log
/// position plus the notes still owed an answer. A note found fine is not
/// looked at again. When `budget` runs out part-way, the notes not yet looked at
/// are kept as owed and examined at the next Stop.
pub(crate) fn crowding_debt_within(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    current_project: Option<&str>,
    budget: &serve::stop_budget::StopBudget,
) -> Option<String> {
    use thor_core::event_store::EventKind;
    let watermark = session_watermark(db_path, session_id)?;
    let seen = serve::crowding_seen::load(db_path, session_id);
    let since = seen.as_ref().map_or(watermark, |s| s.seq.max(watermark));
    let events = store
        .events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised, EventKind::FactRetracted], since)
        .ok()?;
    let top = events.last().map_or(since, |e| e.seq.max(since));

    // Owed from earlier Stops first (they were written first), then written
    // since: a declare or a revise above the stored position.
    // Retractions are read too, because retracting IS one of the three ways out.
    let seen = seen.unwrap_or_default();
    // Notes of ANOTHER project, set aside at an earlier Stop: not read again while this session
    // stays in the project it was in then (`crowding_seen::Seen::elsewhere`). When its project
    // changed they are looked at again, first.
    let mut elsewhere: Vec<String> = Vec::new();
    let mut written: Vec<String> = Vec::new();
    match seen.elsewhere_for.as_deref() == current_project {
        true => elsewhere = seen.elsewhere,
        false => written = seen.elsewhere,
    }
    written.extend(seen.pending);
    let mut settled: std::collections::HashSet<String> = Default::default();
    for e in &events {
        if e.seq <= since {
            continue;
        }
        match e.kind {
            EventKind::FactCreated | EventKind::FactRevised => {
                if !written_by_a_session_write(e, session_id) {
                    continue;
                }
                if !written.contains(&e.entity_id) && !elsewhere.contains(&e.entity_id) {
                    written.push(e.entity_id.clone());
                }
            }
            EventKind::FactRetracted => {
                settled.insert(e.entity_id.clone());
            }
            _ => {}
        }
    }

    // Notes still owed an answer, in the order they were written: in debt, or
    // another project's, or not yet looked at.
    let mut owed: Vec<String> = Vec::new();
    let mut message: Option<String> = None;
    let mut queue = written.into_iter();
    while let Some(id) = queue.next() {
        if !budget.allow(db_path, "crowding check", true) {
            owed.push(id);
            owed.extend(queue.by_ref());
            break;
        }
        if settled.contains(&id) {
            continue;
        }
        let Ok(item) = model::store::show(store, &id) else { continue };
        // A fact scoped to a project this session is NOT working in was almost
        // certainly not written by this session. It cannot be told apart by the
        // event's own id - every tool-server write is stamped the constant
        // "mcp" (see this function's watermark note), so a second session
        // running concurrently against the SAME store lands its writes above
        // this session's watermark and they read as ours. The item's own scope
        // is the signal the id is not: a session in repo X gets nagged about a
        // crowded fact in repo Y that another session actually wrote. So the
        // nag is routed by project - this session hears only about facts in its
        // own project, or global ones (no project), which belong to everyone.
        // a business-repo fact nagged a THOR-dev session
        // twice. When this session's own project cannot be resolved, nothing is
        // filtered - the watermark stands alone, exactly as before.
        if let (Some(cur), Some(p)) = (current_project, item.project.as_deref()) {
            if cur != p {
                // Not this session's as long as it works in `cur`; kept, so a
                // session that moves to `p` is still asked - set aside, so it is
                // not read from the store again at every Stop until then.
                elsewhere.push(id);
                continue;
            }
        }
        // Exit 3 taken: the crowd was judged deserved. See the tag's own doc
        // comment for the day this exit existed in the message but nowhere in
        // the code, and the item kept coming back every turn.
        if item.tags.iter().any(|t| t == model::store::CROWDED_ON_PURPOSE_TAG) {
            continue;
        }
        // `full_reliable_anchor` (inside `capacity`) never refuses a binding
        // an item already stands on - see its own doc comment - and by the
        // time this reads `item` back with `show`, it already IS the live
        // occupant of every binding it carries. So `capacity` here always
        // falls through to a note rather than a refusal, exactly as before a
        // Path/Dir/Command anchor could ever be refused outright: a fresh
        // declare/revise cannot land a NEW one on a full anchor any more
        // (refused at the door instead), but a legacy or bypassed write that
        // already holds one is read correctly all the same.
        //
        // ONLY `Crowded` IS DEBT - `Capacity::Broad` (the all-directory case,
        // Never matches this pattern and falls straight to
        // `continue` below, exactly like `Capacity::Fine` always did. See
        // `Capacity::Broad`'s own doc comment for the measured case this
        // separated: a directory-only item's note is about BREADTH, not
        // about a rival pool being full, and reading it as "stored onto a
        // place that is already full" (this function's own message below)
        // was simply wrong for that shape - the place was never full.
        let Ok(model::store::Capacity::Crowded(note)) = model::store::capacity(store, &item) else {
            continue;
        };
        // The estimate above is the trigger, never the verdict: ask the real
        // ranker whether this item is actually kept out of every block it could
        // reach. See `reaches_a_block` for the day a fact that had just been
        // folded INTO the shown four kept being asked about anyway.
        if reaches_a_block(store, &id, &item) {
            continue;
        }
        let (place, names) = model::store::crowded_place(store, &item).unwrap_or_else(|| (note.clone(), Vec::new()));
        let text = crowded_hold_text(&id, &place, &names);
        owed.push(id);
        if message.is_none() {
            message = Some(text);
        }
    }
    elsewhere.retain(|id| !settled.contains(id));
    let seen = serve::crowding_seen::Seen { seq: top, pending: owed, elsewhere, elsewhere_for: current_project.map(str::to_string), at: 0 };
    serve::crowding_seen::save(db_path, session_id, seen, time::now_unix());
    message
}

/// The hold for a note stored onto a place that is already full: short, three
/// steps, the exact call for each, and the notes that hold the place.
pub(crate) fn crowded_hold_text(id: &str, place: &str, names: &[String]) -> String {
    let held_by = if names.is_empty() { String::new() } else { format!(", held by {}", names.join(", ")) };
    format!(
        "[THOR] '{id}' was stored this session onto a place that is already full ({place}{held_by}), so it will probably never be shown. \
         Before ending the turn do one of: \
         (1) move it: revise(id: '{id}', targets: [the exact file or command it is about]); \
         (2) fold it: revise one of those notes to say this too, then retract(id: '{id}', reason: 'folded into <id>'); \
         (3) keep it, only if all of them are rules that can refuse a call: revise(id: '{id}', tags: [its tags plus '{tag}'], because: 'why'). \
         Nothing is needed from the person.",
        tag = model::store::CROWDED_ON_PURPOSE_TAG
    )
}
