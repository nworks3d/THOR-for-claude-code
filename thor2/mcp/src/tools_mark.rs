use super::*;

#[tool_router(router = mark_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Code lane: judges an item you were served or looked up. Default records that it HELPED, which clears noise recorded before it (a later noise mark still counts - the newest verdict wins). Pass noise:true for the opposite. A verdict is about a PLACE: the file, directory, command, tool or moment the item is bound to where it last fired in this session, or the one you name in `place` (one of the places `get` shows). Two noise marks at the SAME place (since the last useful mark there, or since the last change to its text, check or bindings) silence the item at that place only - it is still served elsewhere; marks at three different places, or two marks with no place, silence it everywhere. The item stays fully findable via lookup, and a rule whose check can refuse is never silenced this way. A useful mark at a place clears that place's noise only; one with no place clears all. A second call THIS SESSION for the same id with the same verdict writes nothing and says so, unless the earlier one was set aside by the Stop (not an attested THOR call), in which case it is written again and the reply says why, or unless the item fired in 10 more sessions since, in which case it is owed again and written; a different verdict is written and the earlier one is named in the reply. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused when the item is not live (retracted or archived) - there is nothing to judge. A pinned (Always-bound) item is the owner's standing choice: a useful mark on it is recorded (a re-read found it still right and still needed at every start; it stays pinned), but a noise mark is refused with nothing written - correct its text with revise, or tell the owner it may not belong pinned; never unpin it yourself. Replies with the verdict recorded and its event sequence, or the refusal text.", annotations(title = "Record a verdict", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn mark(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<MarkArgs>) -> String {
        refuse_a_secret!(raw);
        // A repeat of the SAME verdict on the SAME id from THIS process is caught before anything
        // else runs, even before a replica's own queue: nothing is written or queued, so the
        // store (or the drain, for a replica) never sees a second identical judgement to count
        // (see `mark_history` for why a process is the session boundary this server can observe).
        //
        // That refusal holds here only for a replica repeat (`seq: None`): a replica never learns
        // a real event seq, so nothing here can decide that the item is owed a fresh verdict. An
        // authority repeat is judged inside the store closure below, where the firings since the
        // earlier verdict can be counted.
        let previous = self.mark_history.lock().unwrap_or_else(|p| p.into_inner()).get(&args.id).copied();
        if let Some(prev) = previous {
            if prev.noise == args.noise && prev.seq.is_none() {
                return prev.already_judged();
            }
        }
        if let Some(captured) = self.capture("mark", &args) {
            // Only a verdict that was really queued is remembered, so a repeat within this session
            // is caught next time the way an authority write is. A call that saved nothing leaves
            // no trace: the next try is a first one.
            let queued = match captured {
                Ok(queued) => queued,
                Err(text) => return failed(text),
            };
            self.mark_history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(args.id.clone(), MarkRecord { noise: args.noise, seq: None });
            return match previous {
                Some(prev) => format!("{queued}{}", prev.stands_in_history()),
                None => queued,
            };
        }
        let stamp = self.stamp("mark", meta, raw);
        let mark_history = self.mark_history.clone();
        self.blocking(move |s| record_verdict(s, &mark_history, previous, &stamp, args)).await
    }
}

/// Reads the whole history of one item, naming the item when the store cannot be read.
fn events_of(store: &EventStore, id: &str) -> Result<Vec<thor_core::event_store::Event>, String> {
    store.get_events_by_entity(id).map_err(|e| format!("could not read the history of '{id}' to judge this mark ({e}). Nothing was recorded."))
}

/// Why an earlier verdict of this session no longer stands, when it does not: the Stop set it
/// aside (it was not an attested THOR call), or the item was revised after it.
fn earlier_verdict_set_aside(
    store: &EventStore,
    events: &[thor_core::event_store::Event],
    prev_seq: i64,
) -> Result<Option<String>, String> {
    let stood_aside = store
        .events_of_kinds(&[thor_core::event_store::EventKind::GateStoodAside], 0)
        .map_err(|e| format!("could not read the Stop's records to judge this mark ({e}). Nothing was recorded."))?;
    let set_aside_by_stop =
        model::store::recorded_write_verdicts(&stood_aside).remove(&prev_seq).and_then(|verdict| (!verdict.attested).then_some(verdict.why));
    let revised_since = events
        .iter()
        .filter(|e| e.seq > prev_seq && e.kind == thor_core::event_store::EventKind::FactRevised)
        .any(|e| revise_changed_the_rule(events, e.seq));
    Ok(match (set_aside_by_stop, revised_since) {
        (None, true) => Some("the item was revised after it, so it judged the old version".to_string()),
        (other, _) => other,
    })
}

/// The sessions in which the item was served after `since_seq`: how often it fired again.
fn sessions_served_since(events: &[thor_core::event_store::Event], since_seq: i64) -> usize {
    events
        .iter()
        .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.seq > since_seq)
        .map(|e| e.session_id.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len()
}

/// The place a verdict is about: the one the caller named, which must be one of the places the
/// item is bound to, else the binding the item last fired through in THIS session. An item that
/// did not fire here (or fired with no place of its own) records no place and counts for
/// everywhere.
fn place_of_verdict(
    events: &[thor_core::event_store::Event],
    item: &Item,
    named: Option<&str>,
    session: &str,
) -> Result<Option<String>, String> {
    if let Some(named) = named.map(str::trim).filter(|p| !p.is_empty()) {
        return serve::rank::resolve_place(item, named).map(Some);
    }
    Ok(events
        .iter()
        .rev()
        .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.session_id == session)
        .filter_map(|e| serde_json::from_str::<model::served::ItemServed>(&e.body).ok().and_then(|b| b.trigger))
        .find_map(|trigger| serve::rank::places_of_trigger(item, &trigger).into_iter().next()))
}

/// The authority's half of `mark`: judge the call against the store and write the verdict.
fn record_verdict(
    s: &mut EventStore,
    mark_history: &Mutex<std::collections::HashMap<String, MarkRecord>>,
    previous: Option<MarkRecord>,
    stamp: &Stamp,
    args: MarkArgs,
) -> Result<String, String> {
    let noise = args.noise;
    let events = events_of(s, &args.id)?;
    let mut owed_again_note = String::new();
    if let Some(prev) = previous {
        if let Some(prev_seq) = prev.seq {
            // An earlier verdict the Stop set aside counts for nothing, so giving it again is
            // not a repeat: it is written afresh and the reply says so.
            if let Some(why) = earlier_verdict_set_aside(s, &events, prev_seq)? {
                owed_again_note = format!(
                    "this session's earlier {}{} was SET ASIDE and counted for nothing ({why}); this one is \
                     written afresh. ",
                    prev.verdict_word(),
                    prev.seq_suffix()
                );
            } else if prev.noise == noise {
                // A repeat is owed a fresh verdict once the item fired in enough more sessions.
                let fired_since = sessions_served_since(&events, prev_seq);
                if fired_since < serve::usefulness::JUDGEMENT_DEBT_AFTER {
                    return Err(prev.already_judged());
                }
                owed_again_note = format!(
                    "judged {} again: it fired in {fired_since} more sessions since this session's earlier verdict \
                     (event seq {prev_seq}), so it was owed a fresh one; ",
                    prev.verdict_word()
                );
            }
        } else if prev.noise == noise {
            return Err(prev.already_judged());
        }
    }
    // A verdict on something that is gone is not a verdict: the question ("did it belong where
    // it fired") has no honest answer for an item nobody serves any more, and a debt that can be
    // paid with the dead is a number that means nothing.
    let item = match model::store::show(s, &args.id) {
        Ok(item) => item,
        Err(model::store::ReadError::Store(e)) => return Err(format!("could not read '{}' to judge this mark ({e}). Nothing was recorded.", args.id)),
        Err(_) => {
            return Err(format!(
                "'{}' is not live - it was retracted or archived, so it fires nowhere and there is nothing \
                 to judge. Nothing was recorded. If it should fire again, that is a fresh remember; if you \
                 meant a different item, check the id in the block you were served.",
                args.id
            ))
        }
    };
    // A pinned item is re-read, never called noise: a pin is the owner's standing choice (noise
    // marks on an `Always`-bound item are ignored by `serve::decay::DecayContext::is_stale`), so a
    // noise verdict could only be a way to say "unpin this" without the owner. The evaluation
    // asks a pinned note for a re-read: a useful mark says it is still right and still needed at
    // every start, and a revise makes its text right or shorter. Checked before any write.
    let pinned = serve::usefulness::is_pinned(&item.bindings);
    if pinned && noise {
        return Err(format!(
            "pinned: '{}' is served at every session start by the owner's choice, so it is never called noise. \
             If what it says is no longer fully right, correct it with mcp__thor__revise (its text, made right \
             or shorter). If you think it should not be pinned any more, tell the owner and let them decide - \
             do not unpin it yourself. If it is still right and still needed at every start, \
             mcp__thor__mark(id: \"{}\") records that. Nothing was recorded",
            args.id, args.id
        ));
    }
    // A verdict on something that never fired is not a verdict: the question is "did it belong
    // where it fired", and an item never served anywhere has no answer to give. Without this
    // check a debt can be paid by marking items picked by name, unread.
    if !events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemServed) {
        return Err(format!(
            "'{}' has never fired anywhere - it was never served to a session, so there is no place it \
             fired to judge. Nothing was recorded. Judge an item once it has actually come up; if you \
             meant a different item, check the id in the block you were served.",
            args.id
        ));
    }
    let place = place_of_verdict(&events, &item, args.place.as_deref(), stamp.column())?;
    let now = serve::time::now_iso8601();
    let att = stamp.att();
    let verdict = serve::mark::MarkVerdict { marked_at: &now, id: &args.id, att: Some(&att), place: place.as_deref() };
    let written = if noise {
        serve::mark::record_noise_at(s, stamp.column(), LINEAGE_ID, ACTOR, &verdict)
    } else {
        serve::mark::record_useful_at(s, stamp.column(), LINEAGE_ID, ACTOR, &verdict)
    };
    let event = written.map_err(|e| format!("could not record the mark: {e}"))?;
    mark_history.lock().unwrap_or_else(|p| p.into_inner()).insert(args.id.clone(), MarkRecord { noise, seq: Some(event.seq) });
    let mut reply = mark_reply(s, &args.id, noise, place.as_deref(), pinned, serve::sweep::can_refuse(&item));
    // The "stands in history" clause is about a DIFFERENT earlier verdict this session gave way
    // to - never about the same verdict written again because it was owed again (the note above
    // already says everything that case needs said).
    if let Some(prev) = previous {
        if prev.noise != noise && owed_again_note.is_empty() {
            reply.push_str(&prev.stands_in_history());
        }
    }
    // Named last, the way every write tool's reply names it: the Stop reads it back to tie this
    // call to its event.
    Ok(format!("{owed_again_note}{reply} - {} (event seq {})", verdict_standing(&att), event.seq))
}
