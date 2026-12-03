use super::*;

impl EventStore {
    /// The log as it stood at `until_seq`: a new in-memory store holding a
    /// copy of every event with seq <= `until_seq`, row for row (the same
    /// seq, uuid, hashes and bodies - nothing is re-hashed or re-stamped),
    /// with the heads projection rebuilt over them. For a reader that has to
    /// recompute a decision exactly as the log allowed it at one past moment
    /// (the evaluation validator re-runs the filing gate at the filing's own
    /// log position). The recall index is not copied: nothing that reads a
    /// past log searches text. Writes to the copy never reach this store.
    pub fn truncated_copy(&self, until_seq: i64) -> anyhow::Result<EventStore> {
        let mut out = EventStore::in_memory()?;
        {
            let tx = out.conn.transaction()?;
            {
                let mut read =
                    self.conn.prepare(&format!("SELECT {EVENT_COLUMNS} FROM event WHERE seq <= ? ORDER BY seq"))?;
                let marks = ["?"; 12].join(", ");
                let mut write = tx.prepare(&format!("INSERT INTO event ({EVENT_COLUMNS}) VALUES ({marks})"))?;
                let mut rows = read.query([until_seq])?;
                while let Some(row) = rows.next()? {
                    let values = (0..12).map(|i| row.get::<_, rusqlite::types::Value>(i)).collect::<SqlResult<Vec<_>>>()?;
                    write.execute(rusqlite::params_from_iter(values))?;
                }
            }
            tx.commit()?;
        }
        out.rebuild_heads_projection()?;
        Ok(out)
    }

    /// Log-shipping receiver: ingest a shipped batch that must CONTINUE this
    /// store's chain. Events already present (seq <= our tip) are verified then
    /// skipped (idempotent re-ship); the next event must be exactly our tip+1 and,
    /// replayed onto our tail, reconstruct the shipped this_hash. That single
    /// equality proves prev_hash continuity AND fact-content integrity (the
    /// canonical quad: kind, entity_id, parent_rev, canonicalized body), because
    /// `this_hash = sha256(our_tail || canonical(event))` - a fork (our tail is
    /// not the authority's prefix) or an edit to any HASHED field diverges. NOT
    /// covered (see canonical_repr_parts - an accepted stance): provenance
    /// fields (actor/session/lineage) and whitespace-only body differences sit
    /// outside the hash, and ORIGIN authenticity comes from the transport's
    /// bearer token, not this check. A gap, a fork on shared history, or a tampered payload rejects
    /// the WHOLE batch atomically (nothing written - the tx rolls back) and
    /// returns our unchanged contiguous tip so the shipper resumes from there.
    /// Batch order is normalized by seq; the append reuses the exact same
    /// insert_event path (so the FTS projection stays in lockstep).
    pub fn ingest_batch(&mut self, recs: &[ShippedEvent]) -> anyhow::Result<IngestOutcome> {
        let mut ordered: Vec<&ShippedEvent> = recs.iter().collect();
        ordered.sort_by_key(|r| r.seq);

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // Tip BEFORE the batch. Every rejection reports THIS (the batch is atomic,
        // so on reject our tip is unchanged), letting the shipper resume exactly.
        let (pre_cseq, pre_tip) = contiguous_tip_conn(&tx)?;
        let reject = |reason: String, at_seq: i64| IngestOutcome::Rejected {
            reason,
            at_seq,
            contiguous_seq: pre_cseq,
            tip_hash: pre_tip.clone(),
        };

        let mut expected = next_seq(&tx)?; // our tip + 1
        let mut applied = 0usize;
        let mut skipped = 0usize;

        for r in &ordered {
            if r.seq < expected {
                // Already have this seq: idempotent re-ship, but verify it is the
                // SAME event (a fork on shared history must not be swallowed).
                match this_hash_at(&tx, r.seq)? {
                    Some(h) if h == r.this_hash => {
                        skipped += 1;
                        continue;
                    }
                    Some(_) => {
                        return Ok(reject(
                            format!("fork: shipped seq {} differs from the event already stored there", r.seq),
                            r.seq,
                        ))
                    }
                    None => {
                        return Ok(reject(
                            format!(
                                "seq {} is below our next-seq but missing from the log: the replica has a hole (external corruption) - run fsck and rebuild; shipping cannot heal it",
                                r.seq
                            ),
                            r.seq,
                        ))
                    }
                }
            }
            if r.seq > expected {
                return Ok(reject(format!("gap: expected seq {expected}, got {}", r.seq), r.seq));
            }
            // r.seq == expected: replay onto our tail and verify the hash.
            // An unknown kind is adversarial / version-skew input, NOT a store
            // error: classify it as a Rejected (carrying the resume cursor) like
            // every other bad-batch branch, never a bare Err - a bare Err has no
            // cursor and is indistinguishable from a transient DB failure.
            let kind = match EventKind::from_name(&r.kind) {
                Some(k) => k,
                None => {
                    return Ok(reject(
                        format!(
                            "unknown event kind '{}' at seq {} (receiver too old, or a corrupt/forged payload)",
                            r.kind, r.seq
                        ),
                        r.seq,
                    ))
                }
            };
            let ev = insert_event(
                &tx,
                &r.session_id,
                &r.lineage_id,
                &r.actor,
                kind,
                &r.entity_id,
                r.parent_rev.as_deref(),
                &r.body,
            )?;
            if ev.this_hash != r.this_hash {
                // Reconstruction diverged: fork or tampered payload. Return before
                // commit; the tx drops here, rolling back this and every earlier
                // insert in the batch (atomic all-or-nothing).
                return Ok(reject(
                    format!(
                        "continuity/integrity fail at seq {}: replayed hash does not match the shipped one",
                        r.seq
                    ),
                    r.seq,
                ));
            }
            applied += 1;
            expected += 1;
        }
        tx.commit()?;
        let (cseq, tip) = self.contiguous_tip()?;
        Ok(IngestOutcome::Applied { applied, skipped, contiguous_seq: cseq, tip_hash: tip })
    }

    /// The full check of the search index against the log (`verify_fts_projection`: counts, rows
    /// missing from the index, rows in it that name no event) and, when it finds drift, the heal.
    /// The open only looks at the newest rows (`sync_fts`), so a hole in the middle of the index
    /// is found here instead. Returns whether the index was out of step and was healed.
    pub fn heal_fts_in_full(&self) -> SqlResult<bool> {
        if verify_fts_projection(&self.conn).is_ok() {
            return Ok(false);
        }
        Self::sync_fts_full(&self.conn)?;
        if verify_fts_projection(&self.conn).is_err() {
            rebuild_fts(&self.conn).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        }
        Ok(true)
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// The raw connection, for tests that break the log on purpose.
    #[cfg(any(test, feature = "test-support"))]
    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}
