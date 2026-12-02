use super::*;

#[tool_router(router = mark_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Code lane: judges an item you were served or looked up. Default records that it HELPED, which clears noise recorded before it (a later noise mark still counts - the newest verdict wins). Pass noise:true for the opposite. A verdict is about a PLACE: the file, directory, command, tool or moment the item is bound to where it last fired in this session, or the one you name in `place` (one of the places `get` shows). Two noise marks at the SAME place (since the last useful mark there, or since the last change to its text, check or bindings) silence the item at that place only - it is still served elsewhere; marks at three different places, or two marks with no place, silence it everywhere. The item stays fully findable via lookup, and a rule whose check can refuse is never silenced this way. A useful mark at a place clears that place's noise only; one with no place clears all. A second call THIS SESSION for the same id with the same verdict writes nothing and says so, unless the earlier one was set aside by the Stop (not an attested THOR call), in which case it is written again and the reply says why, or unless the item fired in 10 more sessions since, in which case it is owed again and written; a different verdict is written and the earlier one is named in the reply. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused when the item is not live (retracted or archived) - there is nothing to judge. A pinned (Always-bound) item is the owner's standing choice: a useful mark on it is recorded (a re-read found it still right and still needed at every start; it stays pinned), but a noise mark is refused with nothing written - correct its text with revise, or tell the owner it may not belong pinned; never unpin it yourself. Replies with the verdict recorded and its event sequence, or the refusal text.", annotations(title = "Record a verdict", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn mark(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<MarkArgs>) -> String {
        refuse_a_secret!(raw);
        // A repeat of the SAME verdict on the SAME id, from THIS process, is
        // caught before anything else runs - before even a replica's own
        // queue - see `mark_history`'s own doc comment for why a process
        // boundary is the only session boundary this server can observe.
        // Nothing is written and nothing is queued: the store (or the drain,
        // for a replica) never sees a second identical judgement to count.
        //
        // EXCEPT WHEN THE ITEM WAS OWED AGAIN,. Measured
        // (Printer-stuff eval 1): six items judged earlier in a long session
        // fired 40+ more times since, doctor listed them as owed again, and
        // this refusal had no way to pay that debt down in the same session
        // - the project's own debt count stayed put no matter how many more
        // times the item fired. So this refusal is no longer unconditional:
        // it holds here, immediately, ONLY for a replica repeat (`prev.seq:
        // None` - `capture` below never hands this process a real event seq
        // to count firings against, so there is nothing here that could ever
        // decide "owed again" for one). An AUTHORITY repeat (`prev.seq:
        // Some`) is deferred into `self.blocking` below instead, where the
        // real store can count `item_served` events since that seq - see the
        // matching check inside the closure for the rest of this reasoning.
        let previous = self.mark_history.lock().unwrap_or_else(|p| p.into_inner()).get(&args.id).copied();
        if let Some(prev) = previous {
            if prev.noise == args.noise && prev.seq.is_none() {
                return format!(
                    "already judged {} this session{}; not counted again",
                    prev.verdict_word(),
                    prev.seq_suffix()
                );
            }
        }
        if let Some(queued) = self.capture("mark", &args) {
            // Replica mode keeps queuing exactly as before - the reply below
            // is unchanged for a first verdict on this id. What changes is
            // bookkeeping only: recording what was queued (with no real
            // event seq to name - the drain has not run yet) so a REPEAT
            // within this same session is caught above next time, the same
            // way an authority write is.
            self.mark_history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(args.id.clone(), MarkRecord { noise: args.noise, seq: None });
            return match previous {
                Some(prev) => format!(
                    "{queued} - this session's earlier {}{} stands in history; the later verdict is the one \
                     that stands",
                    prev.verdict_word(),
                    prev.seq_suffix()
                ),
                None => queued,
            };
        }
        let stamp = self.stamp("mark", meta, raw);
        let mark_history = self.mark_history.clone();
        let id_for_history = args.id.clone();
        let noise = args.noise;
        self.blocking(move |s| {
            // THE AUTHORITY HALF OF THE "OWED AGAIN" CHECK (see the doc
            // comment above this function's own early, replica-only refusal
            // for the reasoning). `previous.seq` is `Some` here, never
            // `None`: a `None` (replica) repeat already returned before this
            // closure was ever built. Counted with `get_events_by_entity`
            // rather than `serve::usefulness::served_since_last_verdict`
            // (which folds the WHOLE log and resets on ANY verdict, not this
            // session's own earlier one specifically) because the question
            // here is narrower and exact: how many `item_served` events does
            // THIS id carry with a seq past THIS session's own earlier
            // verdict, regardless of what any other session judged before or
            // after it.
            let mut owed_again_note = String::new();
            if let Some(prev) = previous {
                // AN EARLIER VERDICT THE STOP SET ASIDE (it was not an
                // attested THOR call) counts for nothing, so giving it
                // again is not a repeat: write it afresh and say so.
                let set_aside = prev.seq.and_then(|seq| {
                    let events = s.events_of_kinds(&[thor_core::event_store::EventKind::GateStoodAside], 0).ok()?;
                    let verdict = model::store::recorded_write_verdicts(&events).remove(&seq)?;
                    (!verdict.attested).then_some(verdict.why)
                });
                let revised_since = prev.seq.is_some_and(|seq| {
                    let Ok(events) = s.get_events_by_entity(&args.id) else { return false };
                    events
                        .iter()
                        .filter(|e| e.seq > seq && e.kind == thor_core::event_store::EventKind::FactRevised)
                        .any(|e| revise_changed_the_rule(&events, e.seq))
                });
                let set_aside = match (set_aside, revised_since) {
                    (None, true) => Some("the item was revised after it, so it judged the old version".to_string()),
                    (other, _) => other,
                };
                if let Some(why) = set_aside {
                    owed_again_note = format!(
                        "this session's earlier {}{} was SET ASIDE and counted for nothing ({why}); this one is \
                         written afresh. ",
                        prev.verdict_word(),
                        prev.seq_suffix()
                    );
                } else if prev.noise == noise {
                    let prev_seq = prev.seq.unwrap_or_else(|| {
                        unreachable!("a seq:None repeat already returned before self.blocking")
                    });
                    // Once per session, like every judgement count.
                    let fired_since = s
                        .get_events_by_entity(&args.id)
                        .map(|events| {
                            events
                                .iter()
                                .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.seq > prev_seq)
                                .map(|e| e.session_id.as_str())
                                .collect::<std::collections::HashSet<_>>()
                                .len()
                        })
                        .unwrap_or(0);
                    if fired_since < serve::usefulness::JUDGEMENT_DEBT_AFTER {
                        return Err(format!(
                            "already judged {} this session{}; not counted again",
                            prev.verdict_word(),
                            prev.seq_suffix()
                        ));
                    }
                    owed_again_note = format!(
                        "judged {} again: it fired in {fired_since} more sessions since this session's earlier verdict \
                         (event seq {prev_seq}), so it was owed a fresh one; ",
                        prev.verdict_word()
                    );
                }
            }
            // A VERDICT ON SOMETHING THAT IS GONE IS NOT A VERDICT. Measured
            // Doctor named four items owed a judgement, all four
            // retracted, and marking one moved the counter to three. So the
            // debt could be paid with the dead, which makes the number
            // worthless - and the question itself ("did it belong where it
            // fired") has no honest answer for an item nobody serves any more.
            let live = serve::live::live_items(s);
            let Some(live_item) = live.iter().find(|li| li.id == args.id) else {
                return Err(format!(
                    "'{}' is not live - it was retracted or archived, so it fires nowhere and there is nothing \
                     to judge. Nothing was recorded. If it should fire again, that is a fresh remember; if you \
                     meant a different item, check the id in the block you were served.",
                    args.id
                ));
            };
            // A PINNED ITEM IS RE-READ, NEVER CALLED NOISE. A pin
            // is the owner's standing choice (`serve::decay::DecayContext::
            // is_stale` ignores every noise mark on an `Always`-bound item
            // outright), so a noise verdict could only be read by nothing, and
            // it would be a way to say "unpin this" without the owner. What the
            // evaluation asks of a pinned note is a RE-READ: a useful mark says
            // it is still right and still needed at every start, and a revise
            // makes its text right or shorter. A useful mark is therefore
            // recorded; a noise mark is refused, with the two honest exits.
            // Checked before any write, and before `mark_history` is touched.
            let pinned = serve::usefulness::is_pinned(&live_item.item.bindings);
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
            // A VERDICT ON SOMETHING THAT NEVER FIRED IS NOT A VERDICT
            // The question a mark answers is "did it belong
            // where it fired", and an item that has never been served
            // anywhere has no answer to give. Measured on a copy of a real
            // store: blind marks went through on items picked by name, which
            // turns the judgement debt into a count anyone can pay without
            // reading anything.
            let ever_served = s
                .get_events_by_entity(&args.id)
                .map(|events| events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemServed))
                .unwrap_or(false);
            if !ever_served {
                return Err(format!(
                    "'{}' has never fired anywhere - it was never served to a session, so there is no place it \
                     fired to judge. Nothing was recorded. Judge an item once it has actually come up; if you \
                     meant a different item, check the id in the block you were served.",
                    args.id
                ));
            }
            // THE PLACE THIS VERDICT IS ABOUT: the one the marker
            // named, which must be one of the places the item is bound to, else
            // the binding the item last fired through in THIS session. An item
            // that did not fire here (or fired with no place of its own)
            // records no place, and counts for everywhere, as a verdict always did.
            let place: Option<String> = match args.place.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                Some(named) => match serve::rank::resolve_place(&live_item.item, named) {
                    Ok(label) => Some(label),
                    Err(problem) => return Err(problem),
                },
                None => s
                    .get_events_by_entity(&args.id)
                    .ok()
                    .and_then(|events| {
                        events
                            .iter()
                            .rev()
                            .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.session_id == stamp.column())
                            .filter_map(|e| serde_json::from_str::<model::served::ItemServed>(&e.body).ok().and_then(|b| b.trigger))
                            .find_map(|trigger| serve::rank::places_of_trigger(&live_item.item, &trigger).into_iter().next())
                    }),
            };
            let now = serve::time::now_iso8601();
            let att = stamp.att();
            let written = if noise {
                serve::mark::record_noise_at(s, stamp.column(), LINEAGE_ID, ACTOR, &serve::mark::MarkVerdict { marked_at: &now, id: &args.id, att: Some(&att), place: place.as_deref() })
            } else {
                serve::mark::record_useful_at(s, stamp.column(), LINEAGE_ID, ACTOR, &serve::mark::MarkVerdict { marked_at: &now, id: &args.id, att: Some(&att), place: place.as_deref() })
            };
            match written {
                Ok(event) => {
                    mark_history
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(id_for_history, MarkRecord { noise, seq: Some(event.seq) });
                    let mut reply = mark_reply(&*s, &args.id, noise, place.as_deref(), pinned, serve::sweep::can_refuse(&live_item.item));
                    // The "stands in history" clause is about a DIFFERENT
                    // earlier verdict this session gave way to - never about
                    // the SAME verdict written again because it was owed
                    // again (`owed_again_note`, prepended below, already
                    // says everything that case needs said). Before the
                    // "owed again" repeat existed, reaching this line with
                    // `previous.is_some()` always meant a different verdict
                    // - the same-verdict case returned earlier, before any
                    // write - so this guard was implicit; now it has to be
                    // explicit.
                    if let Some(prev) = previous {
                        if prev.noise != noise && owed_again_note.is_empty() {
                            reply.push_str(&format!(
                                " - this session's earlier {}{} stands in history; the later verdict is the one \
                                 that stands",
                                prev.verdict_word(),
                                prev.seq_suffix()
                            ));
                        }
                    }
                    // Named last, the way every write tool's reply names it:
                    // the Stop reads it back to tie this call to its event.
                    Ok(format!("{owed_again_note}{reply} - {} (event seq {})", verdict_standing(&att), event.seq))
                }
                Err(e) => Err(format!("could not record the mark: {e}")),
            }
        })
        .await
    }
}
