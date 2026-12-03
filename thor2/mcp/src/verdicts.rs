use super::*;

/// What a mark reply may say about whether the verdict counts, from the
/// writer's own check at call time (`serve::attest::check_call_in_flight`).
/// A side door is certain to be set aside by the Stop, so the reply says so
/// and names the one thing to do. A call seen, or not on disk yet, is
/// confirmed only at the end of the turn, so the reply promises nothing more.
pub(crate) fn verdict_standing(att: &model::store::Att) -> String {
    if att.inflight.as_deref() == Some(model::store::INFLIGHT_SIDE_DOOR) {
        let why = att.side_door.as_deref().unwrap_or("it is not a call Claude Code made");
        return format!(
            "this verdict will NOT count ({why}); give it again by calling the THOR mark tool yourself in this session"
        );
    }
    "recorded; the end-of-turn check still has to confirm that it counts".to_string()
}

/// What a recorded verdict did, in plain words: where it applies and what one
/// more of it would do. Read back from the store, so it is what decay will see.
pub(crate) fn mark_reply(store: &EventStore, id: &str, noise: bool, place: Option<&str>, pinned: bool, can_refuse: bool) -> String {
    let tally = serve::decay::DecayContext::load(store).tally_of(id);
    let silenced_everywhere = tally.placeless >= serve::decay::NOISE_MARKS_BEFORE_STALE
        || tally.places.len() >= serve::decay::NOISE_PLACES_BEFORE_GLOBAL;
    if noise && can_refuse {
        let at = place.map(|p| format!(" at {p}")).unwrap_or_default();
        return format!(
            "marked noise: {id}{at} - recorded, but it changes nothing: this rule keeps coming, here and everywhere, because its check can refuse a call, and such a rule is never silenced by noise marks. \
             If it fires where it does not belong, narrow it with mcp__thor__revise on '{id}' (a narrower check literal or a more specific file, command or tool binding, with `because` saying why, at least 20 characters)"
        );
    }
    if noise {
        match place {
            Some(place) if silenced_everywhere => format!(
                "marked noise: {id} at {place} - with its other noise marks since the last useful mark it is no longer shown \
                 anywhere (noise at {} different places); it stays findable via lookup",
                tally.places.len()
            ),
            Some(place) if tally.at(place) >= serve::decay::NOISE_MARKS_BEFORE_STALE => format!(
                "marked noise: {id} at {place} - it is no longer shown for {place} (it stays shown everywhere else, and \
                 findable via lookup); a useful mark at {place}, or a change to its text, check or bindings, brings it back there"
            ),
            Some(place) => format!(
                "marked noise: {id} at {place} - one more noise mark for {place} silences it there; it is still shown \
                 everywhere else (noise at {} different places silences it everywhere)",
                serve::decay::NOISE_PLACES_BEFORE_GLOBAL
            ),
            None => format!(
                "marked noise: {id} (no place of its own: it fired nowhere this session that could be named, so this counts for \
                 everywhere - {}+ of these, with no mark of usefulness, retires it from the injection surfaces; it stays findable \
                 via lookup. Pass place: \"<one of its places>\" to mark one place only)",
                serve::decay::NOISE_MARKS_BEFORE_STALE
            ),
        }
    } else {
        let pinned_note = if pinned { " - a pinned note re-read and confirmed: it stays pinned" } else { "" };
        match place {
            Some(place) => format!(
                "marked useful: {id} at {place} (clears the noise recorded for {place} before it; the noise at other places stands){pinned_note}"
            ),
            None => format!(
                "marked useful: {id} (clears the noise recorded before it, at every place; a later noise mark still counts){pinned_note}"
            ),
        }
    }
}

/// One verdict `mark` itself has written for an item, kept only long enough
/// to catch an exact repeat from the SAME process - see `ThorMcpServer::
/// mark_history`'s own doc comment for why a process is the session boundary
/// this server can actually observe. `seq` is the real store event sequence
/// for an authority write, and `None` for a replica write (`capture` queues
/// it; there is no event here yet to number).
#[derive(Debug, Clone, Copy)]
pub(crate) struct MarkRecord {
    pub(crate) noise: bool,
    pub(crate) seq: Option<i64>,
}

impl MarkRecord {
    pub(crate) fn verdict_word(self) -> &'static str {
        if self.noise { "noise" } else { "useful" }
    }

    /// " (event seq N)" for an authority write, or nothing at all for a
    /// queued one that never got a real sequence number.
    pub(crate) fn seq_suffix(self) -> String {
        match self.seq {
            Some(n) => format!(" (event seq {n})"),
            None => String::new(),
        }
    }

    /// The answer to a repeat of this verdict: nothing is counted again.
    pub(crate) fn already_judged(self) -> String {
        format!("already judged {} this session{}; not counted again", self.verdict_word(), self.seq_suffix())
    }

    /// The clause a reply adds when a DIFFERENT verdict follows this one in the same session.
    pub(crate) fn stands_in_history(self) -> String {
        format!(
            " - this session's earlier {}{} stands in history; the later verdict is the one that stands",
            self.verdict_word(),
            self.seq_suffix()
        )
    }
}

/// Whether the rule itself differs: its text, check or bindings. A change to anything else does
/// not make an earlier verdict about the rule stale.
fn rule_differs(before: &model::item::Item, after: &model::item::Item) -> bool {
    before.text != after.text || before.check != after.check || before.bindings != after.bindings
}

/// The sentence a revise adds when this session had already judged the item
/// and the revise changed its text, check or bindings: that verdict judged the
/// version before the change (`usefulness::noise_since_last_change` counts
/// only verdicts since such a change), so it no longer stands for the new one.
pub(crate) fn verdict_set_aside_by_revise(
    store: &EventStore,
    session: &str,
    before: &model::item::Item,
    after: &model::item::Item,
    revise_seq: i64,
) -> Option<String> {
    if !rule_differs(before, after) {
        return None;
    }
    let events = store.get_events_by_entity(&after.id).ok()?;
    let earlier = events.iter().rev().find(|e| {
        e.seq < revise_seq
            && e.session_id == session
            && matches!(
                e.kind,
                thor_core::event_store::EventKind::ItemMarkedUseful | thor_core::event_store::EventKind::ItemMarkedNoise
            )
    })?;
    Some(format!(
        " - NOTE: your verdict on this item from this session (event seq {}) judged the version before this revise, \
         so it is set aside for the new version: give it again with mark if it should count (an evaluation's \
         judgement list needs a verdict on the item as it stands)",
        earlier.seq
    ))
}

/// Whether the `fact_revised` at `seq` changed the item's text, check or
/// bindings against the head just before it (`events`: the item's own events).
pub(crate) fn revise_changed_the_rule(events: &[thor_core::event_store::Event], seq: i64) -> bool {
    let parse = |e: &thor_core::event_store::Event| model::store::parse_body(&e.body).ok();
    let Some(now) = events.iter().find(|e| e.seq == seq).and_then(parse) else { return false };
    let Some(before) = events
        .iter()
        .rfind(|e| {
            e.seq < seq
                && matches!(e.kind, thor_core::event_store::EventKind::FactCreated | thor_core::event_store::EventKind::FactRevised)
        })
        .and_then(parse)
    else {
        return false;
    };
    rule_differs(&before, &now)
}
