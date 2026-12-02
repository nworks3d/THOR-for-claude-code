use super::*;

/// Replay an export into `store` from a path: a folder holding the segments,
/// one segment or legacy single file, or the old `events.jsonl` path (which
/// no longer exists once the export is segmented - the segments beside it are
/// read instead). Returns the number of events restored.
pub fn restore_path(store: &mut EventStore, path: &Path) -> anyhow::Result<usize> {
    let files: Vec<std::path::PathBuf> = if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or_else(|| Path::new(".")) };
        let segments = if dir.is_dir() { segment_files(dir)? } else { Vec::new() };
        if !segments.is_empty() {
            segments
        } else if path.is_dir() && dir.join("events.jsonl").is_file() {
            vec![dir.join("events.jsonl")]
        } else {
            anyhow::bail!(
                "no exported log found at {}: point --restore-from at the folder that holds events-0001.jsonl, events-0002.jsonl, ...",
                path.display()
            );
        }
    };
    let mut reader: Box<dyn std::io::Read> = Box::new(std::io::empty());
    for file in &files {
        let f = std::fs::File::open(file).map_err(|e| anyhow::anyhow!("cannot read {}: {e}", file.display()))?;
        reader = Box::new(std::io::Read::chain(reader, f));
    }
    restore_jsonl(store, std::io::BufReader::new(reader))
}

/// Replay an exported log into `store` (which MUST be empty) in seq order,
/// verifying replay-determinism: every reconstructed `this_hash` must equal the
/// recorded one. Returns the number of events restored. Fails if the store is
/// not empty, a line is malformed, a kind is unknown, or any hash diverges.
pub fn restore_jsonl(store: &mut EventStore, reader: impl BufRead) -> anyhow::Result<usize> {
    if !store.get_all_events()?.is_empty() {
        anyhow::bail!("restore target is not empty - restore only into a fresh store");
    }
    // Parse all lines, then sort by seq so an out-of-order file still replays
    // in chain order.
    let mut recs: Vec<(i64, Value)> = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line)?;
        let seq = v.get("seq").and_then(|x| x.as_i64()).ok_or_else(|| anyhow::anyhow!("record missing seq"))?;
        recs.push((seq, v));
    }
    recs.sort_by_key(|(seq, _)| *seq);

    let s = |v: &Value, k: &str| -> anyhow::Result<String> {
        Ok(v.get(k).and_then(|x| x.as_str()).ok_or_else(|| anyhow::anyhow!("record missing field {k}"))?.to_string())
    };
    for (seq, v) in &recs {
        let kind_str = s(v, "kind")?;
        let kind = EventKind::from_name(&kind_str).ok_or_else(|| anyhow::anyhow!("unknown kind {kind_str} at seq {seq}"))?;
        let parent = v.get("parent_rev").and_then(|x| x.as_str());
        let ev = store.append_event(
            &s(v, "session_id")?,
            &s(v, "lineage_id")?,
            &s(v, "actor")?,
            kind,
            &s(v, "entity_id")?,
            parent,
            &s(v, "body")?,
        )?;
        let recorded = s(v, "this_hash")?;
        if ev.this_hash != recorded {
            anyhow::bail!(
                "replay mismatch at seq {seq}: reconstructed {} != recorded {recorded} - the backup does not faithfully reconstruct the store",
                ev.this_hash
            );
        }
    }
    Ok(recs.len())
}
