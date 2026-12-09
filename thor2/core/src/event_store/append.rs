use super::*;

impl EventStore {
    // Each argument is a different input of one operation, passed as they are by about 386 call sites; grouping them would only rename them.
    #[allow(clippy::too_many_arguments)]
    pub fn append_event(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        kind: EventKind,
        entity_id: &str,
        parent_rev: Option<&str>,
        body: &str,
    ) -> anyhow::Result<Event> {
        // BEGIN IMMEDIATE takes the write lock FIRST; seq and prev_hash are
        // then read inside the transaction (see insert_event), so the read-
        // decide-write sequence is atomic against other writers.
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let event = insert_event(&tx, session_id, lineage_id, actor, kind, entity_id, parent_rev, body)?;
        tx.commit()?;
        Ok(event)
    }

    /// Append a fact_resolved event as a real multi-head CAS: the caller must
    /// cite the exact, full current head-set ({keep_rev} union discarded[]).
    /// The head-set is recomputed under the immediate write lock, so no head
    /// can appear between the check and the append. On mismatch nothing is
    /// written and a ResolveConflict carrying the fresh head-set is returned.
    pub fn append_resolve(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        entity_id: &str,
        keep_rev: &str,
        discarded: &[String],
    ) -> anyhow::Result<Event> {
        self.append_resolve_stamped(session_id, lineage_id, actor, entity_id, keep_rev, discarded, None)
    }

    /// `append_resolve`, with `att` - the JSON text of the tool server's
    /// stamp of the call that makes the resolve (`model::store::Att`) -
    /// spliced onto the body as the trailing key `"att"`. Every reader of a
    /// resolve body reads `keep_rev` and `discarded` by name, so the extra key
    /// changes nothing for them.
    // Each argument is a different input of one operation, passed as they are by its 3 call sites; grouping them would only rename them.
    #[allow(clippy::too_many_arguments)]
    pub fn append_resolve_stamped(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        entity_id: &str,
        keep_rev: &str,
        discarded: &[String],
        att: Option<&str>,
    ) -> anyhow::Result<Event> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // Per-entity load (idx_event_entity): the head fold only ever needs this
        // entity's events, so the whole log is never materialized under the lock.
        let events = query_events_by_entity(&tx, entity_id)?;
        let current: HashSet<String> = crate::cas::compute_head_sets(&events)
            .get(entity_id)
            .map(|head_set| head_set.heads.clone())
            .unwrap_or_default();

        let mut current_sorted: Vec<String> = current.iter().cloned().collect();
        current_sorted.sort();
        let conflict = |reason: &str| ResolveConflict {
            entity_id: entity_id.to_string(),
            reason: reason.to_string(),
            current_heads: current_sorted.clone(),
        };

        // A cite may be a unique prefix of a current head, as `history` prints it;
        // the body below always records the full hashes.
        let (keep_rev, discarded) = match crate::cas::expand_head_cites(&current, keep_rev, discarded) {
            Ok(full) => full,
            Err(reason) => return Err(conflict(&reason).into()),
        };
        let (keep_rev, discarded) = (keep_rev.as_str(), discarded.as_slice());
        if discarded.iter().any(|d| d == keep_rev) {
            return Err(conflict("keep_rev is also listed in discarded").into());
        }
        if !current.contains(keep_rev) {
            return Err(conflict("keep_rev is not a current head").into());
        }
        let mut cited: HashSet<String> = discarded.iter().cloned().collect();
        cited.insert(keep_rev.to_string());
        if cited != current {
            return Err(conflict("cited head-set does not match the current head-set").into());
        }

        let mut body = serde_json::json!({ "keep_rev": keep_rev, "discarded": discarded }).to_string();
        if let Some(att) = att {
            body = format!("{},\"att\":{att}}}", &body[..body.len() - 1]);
        }
        let event = insert_event(
            &tx,
            session_id,
            lineage_id,
            actor,
            EventKind::FactResolved,
            entity_id,
            None,
            &body,
        )?;
        tx.commit()?;
        Ok(event)
    }

    /// Append a revise/retract as a CHECKED mutation: the head-set is recomputed
    /// under the immediate write lock, and the event is only written when its
    /// parent is a current head - so a concurrent writer turns the call into a
    /// typed MutateConflict (carrying the fresh heads) instead of a silent
    /// DIVERGED branch. `parent_rev = None` auto-fills the single head; a
    /// diverged entity then rejects with "resolve first". This is the safe write
    /// path for agents (MCP): plain `append_event` stays the raw, branch-capable
    /// primitive.
    // Each argument is a different input of one operation, passed as they are by about 49 call sites; grouping them would only rename them.
    #[allow(clippy::too_many_arguments)]
    pub fn append_mutate_checked(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        kind: EventKind,
        entity_id: &str,
        parent_rev: Option<&str>,
        body: &str,
    ) -> anyhow::Result<Event> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // Head-set fold is per-entity, so only this entity's events are loaded
        // (idx_event_entity) - never the whole log while holding the write lock.
        let events = query_events_by_entity(&tx, entity_id)?;
        let current: HashSet<String> = crate::cas::compute_head_sets(&events)
            .get(entity_id)
            .map(|head_set| head_set.heads.clone())
            .unwrap_or_default();
        let mut current_sorted: Vec<String> = current.iter().cloned().collect();
        current_sorted.sort();
        let conflict = |reason: &str| MutateConflict {
            entity_id: entity_id.to_string(),
            reason: reason.to_string(),
            current_heads: current_sorted.clone(),
        };

        if current.is_empty() {
            return Err(conflict("unknown entity (no live head); store a new fact instead").into());
        }
        let parent = match parent_rev.filter(|p| !p.is_empty()) {
            Some(p) => {
                if !current.contains(p) {
                    return Err(conflict(
                        "parent_rev is not a current head (the fact changed since you read it)",
                    )
                    .into());
                }
                p.to_string()
            }
            None => {
                if current.len() > 1 {
                    return Err(conflict(
                        "entity is DIVERGED: resolve it first, or cite the exact parent_rev to mutate",
                    )
                    .into());
                }
                current_sorted[0].clone()
            }
        };

        // A TOMBSTONE IS NOT A PARENT TO BUILD ON. Liveness is decided
        // everywhere - recall, the guard's anchor pass, consolidate - by the KIND
        // of the current head, so a revise citing a retracted head would
        // fast-forward off the tombstone like any other head and the fact would
        // be live again with no word about it in the reply; a stale id from an
        // earlier session or a saved reference would be enough. Refusing is the
        // smaller rule and it matches the store's own doctrine (a retraction is
        // a decision, not a pause): the way back is to store the corrected fact
        // fresh, which leaves a create in the log.
        // ...but a RETRACT of an already-retracted fact is not a revival, it is
        // the same decision arriving twice, and the inbox drain is at-least-once
        // by design
        // made one replayed op fail its batch forever, so nothing the replica
        // captured afterwards ever reached the authority). It appends a second
        // tombstone, exactly as before, and the batch stays clean.
        if kind != EventKind::FactRetracted
            && events.iter().any(|e| e.this_hash == parent && e.kind == EventKind::FactRetracted)
        {
            return Err(conflict(
                "this fact was RETRACTED - a revise may not silently bring it back. Store the \
                 corrected fact fresh with remember (the retraction stays in history), or check \
                 with `history` whether you meant a different entity",
            )
            .into());
        }

        // Carry the fact's footer across a content-only REVISE. The footer is
        // the body's tail, not a field, so a caller who rewrites the body
        // without re-typing it silently drops the fact's type, tags, fires-when
        // vocabulary and the guard's anchors. Nothing errors and recall still
        // finds the fact, so the loss is invisible - it just stops firing at the
        // moment of action, which is the reason it was written. A new body that
        // brings its OWN footer wins (retyping stays a one-call operation).
        //
        // Revise only: a retract's body is the tombstone and a supersede points
        // elsewhere - neither should inherit the old metadata.
        let carried;
        let body = match kind {
            EventKind::FactRevised => {
                let prev = events.iter().find(|e| e.this_hash == parent);
                match prev.and_then(|p| crate::footer::carry_over(body, &p.body)) {
                    Some(b) => {
                        carried = b;
                        carried.as_str()
                    }
                    None => body,
                }
            }
            _ => body,
        };

        let event = insert_event(&tx, session_id, lineage_id, actor, kind, entity_id, Some(&parent), body)?;
        tx.commit()?;
        Ok(event)
    }

    /// Append a fact_created with its uniqueness checks under the SAME immediate
    /// write lock, so a concurrent writer process (another MCP server, a running
    /// `thor import`) cannot slip an equal fact between check and append:
    /// - the entity must not exist yet: a second parentless root would silently
    ///   ADD a contested head (create is never an upsert);
    /// - no live (non-retracted) head accepted by `is_dup` may exist; the caller
    ///   supplies the near-duplicate predicate over
    ///   (entity_id, effective_project, head_body).
    ///   On conflict nothing is written and a typed MutateConflict names the
    ///   blocking entity (reason "already exists" or "near-duplicate").
    pub fn append_created_unique<F>(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        entity_id: &str,
        body: &str,
        is_dup: F,
    ) -> anyhow::Result<Event>
    where
        F: Fn(&str, Option<&str>, &str) -> bool,
    {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // The dup scan needs every entity's live heads, so this one loads the
        // full log under the lock - creates are rare (a handful per session),
        // unlike the per-entity mutate path above.
        let events = query_all_events(&tx)?;
        let head_sets = crate::cas::compute_head_sets(&events);
        if let Some(head_set) = head_sets.get(entity_id) {
            let mut heads: Vec<String> = head_set.heads.iter().cloned().collect();
            heads.sort();
            return Err(MutateConflict {
                entity_id: entity_id.to_string(),
                reason: "entity already exists (create is never an upsert): revise it, or omit \
                         entity_id to mint a new one"
                    .to_string(),
                current_heads: heads,
            }
            .into());
        }
        let projects = crate::cas::compute_projects(&events);
        let by_hash: std::collections::HashMap<&str, &Event> =
            events.iter().map(|e| (e.this_hash.as_str(), e)).collect();
        for (id, head_set) in &head_sets {
            let project = projects.get(id).and_then(|p| p.as_deref());
            for rev in &head_set.heads {
                let Some(head_ev) = by_hash.get(rev.as_str()) else { continue };
                if matches!(head_ev.kind, EventKind::FactRetracted) {
                    continue; // a retracted head is not a live duplicate
                }
                if is_dup(id, project, &head_ev.body) {
                    return Err(MutateConflict {
                        entity_id: id.clone(),
                        reason: "near-duplicate of an existing live fact".to_string(),
                        current_heads: vec![rev.clone()],
                    }
                    .into());
                }
            }
        }

        let event =
            insert_event(&tx, session_id, lineage_id, actor, EventKind::FactCreated, entity_id, None, body)?;
        tx.commit()?;
        Ok(event)
    }

    /// Append a fact_created for an entity that has NO live head yet, under the
    /// same immediate write lock that reads the heads: a second `remember` of an
    /// id that already carries a live (not retracted) head would otherwise be
    /// stored as a SECOND head and diverge the item. An entity that is unknown,
    /// or whose every head is a retraction, is accepted as before (the
    /// installer stores a retracted note again and then resolves it). On
    /// conflict nothing is written and a typed MutateConflict names the heads.
    pub fn append_created_unless_live(
        &mut self,
        session_id: &str,
        lineage_id: &str,
        actor: &str,
        entity_id: &str,
        body: &str,
    ) -> anyhow::Result<Event> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let events = query_events_by_entity(&tx, entity_id)?;
        let head_sets = crate::cas::compute_head_sets(&events);
        // A new life after a retraction is chained on the retraction head, so
        // the item keeps exactly one head. With several retracted heads (an
        // item already diverged) nothing is chained: `resolve` settles that.
        let mut parent: Option<String> = None;
        if let Some(head_set) = head_sets.get(entity_id) {
            let live = events
                .iter()
                .any(|e| head_set.heads.contains(&e.this_hash) && !matches!(e.kind, EventKind::FactRetracted));
            if live {
                let mut heads: Vec<String> = head_set.heads.iter().cloned().collect();
                heads.sort();
                return Err(MutateConflict {
                    entity_id: entity_id.to_string(),
                    reason: "id already in use by a live item".to_string(),
                    current_heads: heads,
                }
                .into());
            }
            if head_set.heads.len() == 1 {
                parent = head_set.heads.iter().next().cloned();
            }
        }
        let event = insert_event(
            &tx,
            session_id,
            lineage_id,
            actor,
            EventKind::FactCreated,
            entity_id,
            parent.as_deref(),
            body,
        )?;
        tx.commit()?;
        Ok(event)
    }
}
