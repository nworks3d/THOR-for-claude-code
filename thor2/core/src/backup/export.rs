use super::*;

/// The whole event log as one JSON line per event (no trailing newline), by seq.
fn export_lines(store: &EventStore) -> anyhow::Result<Vec<String>> {
    let mut events = store.get_all_events()?;
    events.sort_by_key(|e| e.seq);
    let mut lines = Vec::with_capacity(events.len());
    for e in &events {
        let rec = serde_json::json!({
            "seq": e.seq,
            "session_id": e.session_id,
            "lineage_id": e.lineage_id,
            "actor": e.actor,
            "kind": e.kind.as_str(),
            "entity_id": e.entity_id,
            "parent_rev": e.parent_rev,
            "body": e.body,
            "this_hash": e.this_hash,
        });
        lines.push(serde_json::to_string(&rec)?);
    }
    Ok(lines)
}

/// Write the whole event log as one JSON object per line, ordered by seq.
/// Returns the number of events written.
pub fn export_jsonl(store: &EventStore, out: &mut impl Write) -> anyhow::Result<usize> {
    let lines = export_lines(store)?;
    for line in &lines {
        writeln!(out, "{line}")?;
    }
    Ok(lines.len())
}

fn segment_name(index: usize) -> String {
    format!("events-{index:04}.jsonl")
}

fn is_segment_name(name: &str) -> bool {
    name.strip_prefix("events-")
        .and_then(|rest| rest.strip_suffix(".jsonl"))
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

/// Every segment file in `dir`, in order (`events-0001.jsonl`, ...).
pub fn segment_files(dir: &Path) -> anyhow::Result<Vec<std::path::PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if is_segment_name(&entry.file_name().to_string_lossy()) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// Export the log into `dir` as numbered segments, each at most
/// `segment_bytes` long, cut at event boundaries. The log only ever grows, so
/// every closed segment keeps the same bytes from run to run and only the
/// last one changes - git stores that as a tiny delta, and no file ever
/// reaches the size GitHub refuses. Removes a single-file `events.jsonl` and
/// any stale segment, so a leftover file leaves the export tree in the same
/// commit that adds the segments. Returns the number of events written.
pub fn export_segments(store: &EventStore, dir: &Path, segment_bytes: usize) -> anyhow::Result<usize> {
    let lines = export_lines(store)?;
    let mut segments: Vec<String> = vec![String::new()];
    for line in &lines {
        let current = segments.last_mut().expect("at least one segment");
        if !current.is_empty() && current.len() + line.len() + 1 > segment_bytes {
            segments.push(String::new());
        }
        let current = segments.last_mut().expect("at least one segment");
        current.push_str(line);
        current.push('\n');
    }
    if lines.is_empty() {
        segments.clear();
    }
    let old = dir.join("events.jsonl");
    if old.exists() {
        std::fs::remove_file(&old)?;
    }
    let keep: Vec<String> = (1..=segments.len()).map(segment_name).collect();
    for existing in segment_files(dir)? {
        let name = existing.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !keep.contains(&name) {
            std::fs::remove_file(&existing)?;
        }
    }
    // What a run that was cut off in the middle of a write left behind (see `write_in_one_piece`)
    // must not be committed as if it were part of the backup.
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if is_write_leftover(&entry.file_name().to_string_lossy()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    for (name, text) in keep.iter().zip(&segments) {
        let path = dir.join(name);
        // Leave an identical closed segment alone: no rewrite, no new mtime.
        if std::fs::read(&path).map(|b| b == text.as_bytes()).unwrap_or(false) {
            continue;
        }
        write_in_one_piece(&path, text.as_bytes())?;
    }
    Ok(lines.len())
}

/// The temporary file `crate::file_write::write_in_one_piece` makes for a segment (`.events-0001.jsonl.<pid>.<n>.tmp`).
pub(crate) fn is_write_leftover(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.') else { return false };
    let Some((segment, tail)) = rest.split_once(".jsonl.") else { return false };
    is_segment_name(&format!("{segment}.jsonl")) && tail.ends_with(".tmp")
}
