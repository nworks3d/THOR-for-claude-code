use super::*;

#[tool_router(router = standing_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    /// A standing rule is an item bound `Always`, served in full at every session start; `pin` and
    /// `unpin` are how an agent adds or removes that binding during a session. Both go through
    /// `model::store`'s revise path, so the write gate still governs what may carry an `Always`
    /// binding (a Report or Chunk carrying any binding at all is refused there, as for
    /// `remember`), and both are tried like any revise: the binding is the rule's reach
    /// (`write_binding_change`).
    #[tool(description = "Code lane: adds the Always binding to an existing item, so it is served in full at every session start; every other binding and field stays untouched. A pinned item owes no verdict from that point on: it is never called noise (mark refuses that) and the weekly evaluation only has it re-read - confirmed with a useful mark or rewritten with revise - never unpinned; unpinning is the owner's call. Use revise instead when anything besides the binding needs to change. THE START BLOCK IS THE OWNER'S: a pin is refused, nothing written, unless `because` quotes the OWNER'S whole message between double quotes (ask him first, naming the note's id in your question). THE START BLOCK IS FOR RULES THAT HOLD IN EVERY CONVERSATION: pinning a rule that names a place (a file, directory, command, symbol, route or host) is refused unless `because` (at least 20 characters) says why it must hold in every conversation, and a pin that would not fit the full block is refused unless `because` quotes the OWNER'S whole message (an overflow pin, delivered at the first prompt instead). Remember and revise follow the same two rules whenever they add Always. Idempotent - pinning an already-pinned item changes nothing and is not an error. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, loudly, when the item's kind may carry no binding at all (a Report or Chunk). Replies 'pinned' with the event sequence, 'already pinned', or the refusal text.", annotations(title = "Pin an item", read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn pin(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<PinArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(captured) = self.capture("pin", &args) {
            return captured.map(|queued| with_note(queued, Some(REPLICA_PIN_NOTE))).unwrap_or_else(failed);
        }
        let stamp = self.stamp("pin", meta, raw);
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot pin: {e}"))?;
            if existing.bindings.contains(&Binding::Always) {
                return Ok(format!("already pinned: '{}' (Always binding already present)", existing.id));
            }
            let mut updated = existing.clone();
            updated.bindings.push(Binding::Always);
            settle_pin_exceptions(s, Some(&existing), &mut updated, args.because.as_deref(), session.session_id.as_deref())?;
            write_binding_change(s, &corpus, &session, &existing, &updated, args.because.as_deref(), "pinned", &stamp, None)
        })
        .await
    }

    #[tool(description = "Code lane: removes the Always binding from an existing item; every other binding and field stays untouched. THE OWNER'S RULE: a pinned note is the owner's standing choice and comes down only when it is proven out of date, has no use any more and cannot be replaced by a corrected text. `because` is required (one sentence, at least 20 characters, kept in the note's history). The unpin is REFUSED, with nothing written, while the note carries a check that holds right now, got a useful mark in the last 90 days, or was revised in the last 30 days; revise its text instead. When the owner himself asked for it, put his whole message in `because` between double quotes: THOR checks it against what he typed in his last two messages (the note's id must appear in that message or in the assistant message right before it), and then the unpin goes through. A revise that removes the pin and a retract of a pinned note pass the same gate. EVERY pinned note taken down through a tool call is listed for the owner, saying how it was let through. Use revise instead when anything besides the binding needs to change. Idempotent - unpinning an item with no Always binding changes nothing and is not an error. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, loudly, when removing Always would leave the item with no binding left to ever fire on - give it a Moment or Target binding first, or leave it pinned. Replies 'unpinned' with the event sequence, 'already unpinned', or the refusal text.", annotations(title = "Unpin an item", read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn unpin(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<UnpinArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(captured) = self.capture("unpin", &args) {
            return captured.map(|queued| with_note(queued, Some(REPLICA_TAKEDOWN_NOTE))).unwrap_or_else(failed);
        }
        let stamp = self.stamp("unpin", meta, raw);
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        let root = self.root.clone();
        self.blocking(move |s| {
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot unpin: {e}"))?;
            if !existing.bindings.contains(&Binding::Always) {
                return Ok(format!("already unpinned: '{}' (no Always binding present)", existing.id));
            }
            // THE OWNER'S RULE (`serve::unpin_gate`): a reason first, then proof that the
            // note is out of date and unused - or the owner's own words, which only the
            // hook can check against the transcript and leaves a record of.
            let root = gate_root(root.as_deref().map(|p| p.as_path()))?;
            let (because, stamped) = serve::unpin_gate::judge(
                s,
                &existing,
                args.because.as_deref(),
                &root,
                session.session_id.as_deref(),
                serve::time::now_unix(),
                serve::unpin_gate::Takedown::Unpin,
            )?;
            let remaining: Vec<Binding> = existing.bindings.iter().filter(|b| **b != Binding::Always).cloned().collect();
            if remaining.is_empty() {
                return Err(format!(
                    "REFUSED: removing Always from '{}' would leave it with no binding at all - a Rule or \
                     Orientation with no binding can never fire, so this refuses rather than silently create an \
                     unfireable item. Give it another binding (a Moment or a Target) before unpinning, or leave it \
                     pinned.",
                    existing.id
                ));
            }
            let mut updated = existing.clone();
            updated.bindings = remaining;
            write_binding_change(s, &corpus, &session, &existing, &updated, Some(&because), "unpinned", &stamp, Some(stamped))
        })
        .await
    }

    #[tool(description = "Code lane: removes an item that is simply WRONG or no longer applies - it stops being live everywhere (session start, the moment of action, lookup), but nothing is deleted, and history still walks it. Use revise instead when the item merely changed. A reason is required; a blank one is refused. A rule marked costly or irreversible is refused on a reason that would fit any rule: the reason must name that rule's own command, file or moment, or quote what replaced it. A PINNED note is the owner's standing choice and passes the unpin rule: the reason must be at least 20 characters and the retract is refused while the note's own check holds, it got a useful mark in the last 90 days or it was revised in the last 30 days (rewrite its text with revise instead), unless the reason quotes, between double quotes, the owner's own whole message about that note. A rule whose check bites is refused unless the reason names, by id, a live item whose check covers it; the refusal prints the revise that carries the check over. On a replica this queues instead of writing ('queued for the main machine' is not an error). Bringing the fact back later is a fresh remember, never a revise of the tombstone. Replies 'retracted <id> (<reason>) (event seq N)', or the refusal text.", annotations(title = "Retract an item", read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn retract(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<RetractArgs>) -> String {
        refuse_a_secret!(raw);
        // THOR's own open point is never a writer's to close: it
        // closes itself at the first evaluation start after its subject
        // settles. Refused before anything is queued or written; the store's
        // fence is the authority, this is the plain first message.
        if model::store::is_machine_point_id(args.id.trim()) {
            return failed(format!(
                "{}. Nothing was written. What clears it is in its own text (get shows it): for a project with no \
                 registered working copy, the owner registers the folder; for a working tree that is mid-change, the \
                 change is committed or dropped. The next evaluation start then closes the point by itself.",
                model::store::MACHINE_POINT_REFUSAL
            ));
        }
        let replica_takedown = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| serve::unpin_gate::is_pinned(&existing.bindings))
        };
        let replica_loosen = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| model::store::is_owner_approval(&existing))
        };
        if let Some(captured) = self.capture("retract", &args) {
            let note = replica_note(replica_takedown, replica_loosen);
            return captured.map(|queued| with_note(queued, note)).unwrap_or_else(failed);
        }
        let stamp = self.stamp("retract", meta, raw);
        let root = self.root.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let mut att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            // A rule that needs the owner's go is retracted only on his own words.
            let owner_rule = model::store::show(s, &args.id).ok().is_some_and(|existing| model::store::is_owner_approval(&existing));
            if owner_rule {
                serve::unpin_gate::owner_rule_go(
                    s,
                    &args.id,
                    Some(&args.reason),
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    &["this retracts it".to_string()],
                    "reason",
                )?;
            }
            // A retract of a pinned note takes it down: the same gate as the unpin tool, and
            // its refusal says to rewrite the text or bring the owner's own words.
            if let Ok(existing) = model::store::show(s, &args.id) {
                if serve::unpin_gate::is_pinned(&existing.bindings) {
                    let root = gate_root(root.as_deref().map(|p| p.as_path()))?;
                    let (_, stamped) = serve::unpin_gate::judge(
                        s,
                        &existing,
                        Some(&args.reason),
                        &root,
                        session.session_id.as_deref(),
                        serve::time::now_unix(),
                        serve::unpin_gate::Takedown::Retract,
                    )?;
                    att.unpin = Some(stamped);
                }
            }
            let lost = model::store::show(s, &args.id).ok().and_then(|item| lost_check_warning(s, &item));
            // His quoted words are the decision: one call takes the rule down, whatever its check says.
            let retracted = if owner_rule {
                model::store::retract_on_owner_words(s, stamp.column(), LINEAGE_ID, ACTOR, &args.id, &args.reason, Some(&att))
            } else {
                model::store::retract(s, stamp.column(), LINEAGE_ID, ACTOR, &args.id, &args.reason, Some(&att))
            };
            match retracted {
                Ok(event) => Ok(format!(
                    "retracted {} ({}) (event seq {}){}",
                    args.id,
                    args.reason.trim(),
                    event.seq,
                    lost.map(|w| format!(" - {w}")).unwrap_or_default()
                )),
                Err(e) => Err(format!("refused: {e}")),
            }
        })
        .await
    }

    #[tool(description = "Code lane: settles an item with more than one current head - what get reports as DIVERGED, from two machines revising the same fact apart. Read history first; never guess which head is real. Name the surviving revision hash in keep and every other current head in discard (a full hash, or the unique prefix of at least 8 characters that history prints, such as da9ec589c623) - leaving one out fails rather than silently discarding it. On a replica this queues instead of writing ('queued for the main machine' is not an error). The head set is rechecked under the write lock, so a head that appears mid-decision fails the call loudly instead of being dropped. Replies 'resolved <id> onto <keep> (event seq N)', or the refusal text.", annotations(title = "Resolve a divergence", read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn resolve(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<ResolveArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(captured) = self.capture("resolve", &args) {
            return captured.unwrap_or_else(failed);
        }
        let stamp = self.stamp("resolve", meta, raw);
        let resolve_root = self.root.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let mut args = args;
            let att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            // Prefixes as `history` prints them become full hashes before the loosening
            // check below compares them; the write itself expands again under its lock.
            let events = s.get_events_by_entity(&args.id).map_err(|e| format!("could not resolve: {e}"))?;
            let heads = thor_core::cas::compute_head_sets(&events).remove(&args.id).map(|h| h.heads).unwrap_or_default();
            (args.keep, args.discard) = thor_core::cas::expand_head_cites(&heads, &args.keep, &args.discard)
                .map_err(|e| format!("could not resolve: {e}"))?;
            refuse_a_resolve_that_loosens(s, &args, resolve_root.as_deref().map(PathBuf::as_path), session.session_id.as_deref())?;
            match model::store::resolve(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &args.id,
                &args.keep,
                &args.discard,
                Some(&att),
            ) {
                Ok(event) => Ok(format!("resolved {} onto {} (event seq {})", args.id, args.keep, event.seq)),
                Err(e) => Err(format!("could not resolve: {e}")),
            }
        })
        .await
    }
}
