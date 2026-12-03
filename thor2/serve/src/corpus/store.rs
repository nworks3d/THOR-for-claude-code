use super::*;

/// Append one reply to the replies sidecar. Silent on any failure.
pub fn record_reply(db: &Path, row: &ReplyRow) {
    if !crate::plan::recording_on(db) {
        return;
    }
    let Ok(line) = serde_json::to_string(row) else { return };
    append(&replies_path(db), &[line], REPLIES_CAP_BYTES, row.t);
}

// ------------------------------------------------------------ the files

/// Append whole lines to `path`; when the file is then over its cap, cut it
/// back (`prune_file`). Best effort. A held store directory takes no write.
pub(crate) fn append(path: &Path, lines: &[String], cap: u64, now: i64) {
    if lines.is_empty() || crate::store_dir::is_held(path) {
        return;
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    let over_cap = {
        // Under the same lock as `prune_file`, so a prune's read-then-replace never swallows
        // a line appended in between.
        let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(path));
        let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) else { return };
        if file.write_all(text.as_bytes()).is_err() {
            return;
        }
        file.metadata().map(|m| m.len() > cap + cap / PRUNE_SLACK_DIVISOR).unwrap_or(false)
    };
    if over_cap {
        prune_file(path, cap, now);
    }
}

/// The time a corpus line carries (`t`), `None` for a line that is not one.
pub(crate) fn line_time(line: &str) -> Option<i64> {
    #[derive(Deserialize)]
    struct T {
        t: i64,
    }
    serde_json::from_str::<T>(line).ok().map(|t| t.t)
}

/// The id of a call line (`{"k":"c","id":"..."`), read off its start.
pub(crate) fn call_id_of(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("{\"k\":\"c\",\"id\":\"")?;
    rest.split_once('"').map(|(id, _)| id)
}

/// Cut `path` back: lines older than `KEEP_DAYS` go, then the oldest lines
/// until the file is at most 90 percent of `cap`. Written whole to a new file
/// and moved over, so a reader never sees half a file.
pub fn prune_file(path: &Path, cap: u64, now: i64) {
    if crate::store_dir::is_held(path) {
        return;
    }
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(path));
    let Ok(bytes) = std::fs::read(path) else { return };
    // A line that is not valid text is kept with its bad bytes replaced: stopping there would
    // drop every line after it.
    let text = String::from_utf8_lossy(&bytes);
    let from = now - KEEP_DAYS * 86_400;
    // A call that two transcripts both hold (a resumed session copies the
    // lines before it) is kept once.
    let mut seen: HashSet<&str> = HashSet::new();
    let mut kept: Vec<&str> = text
        .lines()
        .filter(|l| !l.is_empty() && line_time(l).is_some_and(|t| t >= from))
        .filter(|l| call_id_of(l).is_none_or(|id| seen.insert(id)))
        .collect();
    let target = (cap / 10 * 9) as usize;
    let mut size: usize = kept.iter().map(|l| l.len() + 1).sum();
    let mut drop_front = 0;
    while size > target && drop_front < kept.len() {
        size -= kept[drop_front].len() + 1;
        drop_front += 1;
    }
    kept.drain(..drop_front);
    let mut out = String::with_capacity(size);
    for line in &kept {
        out.push_str(line);
        out.push('\n');
    }
    // Written through `store_dir::write`: one temporary file per
    // writer and a rename, so two writers never share a temporary file and no reader sees half.
    let _ = crate::store_dir::write(path, out);
}

/// Keep both files to their window and cap (the sweep calls this).
pub fn prune(db: &Path, now: i64) {
    prune_file(&calls_path(db), CALLS_CAP_BYTES, now);
    prune_file(&replies_path(db), REPLIES_CAP_BYTES, now);
}

/// `prune` for a file that is only cut when it holds a line older than `KEEP_DAYS`, which the
/// first line tells (lines are appended in time order): reading one line costs nothing, so a
/// session start can ask it. A first line that is no corpus line counts as old.
pub fn prune_if_old(db: &Path, now: i64) {
    for (path, cap) in [(calls_path(db), CALLS_CAP_BYTES), (replies_path(db), REPLIES_CAP_BYTES)] {
        let Ok(file) = std::fs::File::open(&path) else { continue };
        let mut first = String::new();
        if std::io::BufRead::read_line(&mut std::io::BufReader::new(file), &mut first).unwrap_or(0) == 0 {
            continue;
        }
        if line_time(first.trim_end()).is_none_or(|t| t < now - KEEP_DAYS * 86_400) {
            prune_file(&path, cap, now);
        }
    }
}

/// Every call of the corpus, oldest first, each with the late results already
/// applied, a call written twice kept once. Calls older than `KEEP_DAYS` are
/// left out.
pub fn load_calls(db: &Path, now: i64) -> Vec<CallRow> {
    let mut out = Vec::new();
    for_each_call(db, now, |row| {
        out.push(row);
        true
    });
    out
}

/// Stream the calls of the corpus in file order, with late results applied.
/// `visit` returns `false` to stop. A line that does not read is skipped.
pub fn for_each_call(db: &Path, now: i64, visit: impl FnMut(CallRow) -> bool) {
    for_each_call_after(db, now, None, visit);
}

/// What `for_each_call_after` passed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scanned {
    /// The call `after` named was found (or none was named).
    pub found: bool,
    /// The calls passed over without being read, `after` included.
    pub skipped: u64,
}

/// `for_each_call` for the rows after the call `after` names: every row up to
/// and including it is passed over without being parsed, which is what keeps a
/// sweep that has done most of the corpus cheap. When `after` is named and is
/// not in the file (it was cut away), nothing is visited and `found` is false.
pub fn for_each_call_after(db: &Path, now: i64, after: Option<&str>, visit: impl FnMut(CallRow) -> bool) -> Scanned {
    for_each_call_patched(db, now, &patches_of(&calls_path(db)), after, visit)
}

/// The calls of the last `KEEP_DAYS` days whose raw line `wanted` says yes to,
/// and how many calls the corpus holds in all - in ONE pass over the file, and
/// the others are not even parsed. For a reader that knows a cheap necessary
/// condition (the write gate's note on a rule bound to a command). Late results
/// are applied; a call written twice is kept once. At most the `limit` newest
/// are kept (the third answer says whether older ones were dropped), so a rule
/// that can reach any call cannot hold the whole corpus in memory.
pub fn select_calls(db: &Path, now: i64, limit: usize, wanted: &dyn Fn(&str) -> bool) -> (Vec<CallRow>, u64, bool) {
    let (picked, total, dropped, _) = select_calls_until(db, now, limit, wanted, None);
    (picked, total, dropped)
}

/// Where a scan with a deadline stopped: the bytes of the file it read, and
/// the size of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanStopped {
    pub read_bytes: u64,
    pub file_bytes: u64,
    /// The calls it had looked at when it stopped.
    pub calls_seen: u64,
}

impl ScanStopped {
    /// About how many calls the whole file holds, from the part that was read.
    pub fn calls_in_all(&self) -> u64 {
        if self.read_bytes == 0 {
            return self.calls_seen;
        }
        (self.calls_seen as u128 * self.file_bytes as u128 / self.read_bytes as u128) as u64
    }
}

/// `select_calls` that gives up at `deadline`: the fourth answer says where it
/// stopped, and the rows picked so far are still returned.
pub fn select_calls_until(
    db: &Path,
    now: i64,
    limit: usize,
    wanted: &dyn Fn(&str) -> bool,
    deadline: Option<Instant>,
) -> (Vec<CallRow>, u64, bool, Option<ScanStopped>) {
    let from = now - KEEP_DAYS * 86_400;
    let Ok(file) = std::fs::File::open(calls_path(db)) else { return (Vec::new(), 0, false, None) };
    let file_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut read_bytes = 0u64;
    let mut calls_seen = 0u64;
    let mut stopped: Option<ScanStopped> = None;
    let mut total = 0u64;
    let mut dropped = false;
    let mut picked: std::collections::VecDeque<CallRow> = std::collections::VecDeque::new();
    let mut patches: HashMap<String, CallRow> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut lines_read = 0u64;
    // A line that is not valid text is read with its bad bytes replaced and counted by its real
    // size: stopping there kept the reading at that line for good.
    for (line, len) in crate::attest::text_lines_with_len(std::io::BufReader::new(file)) {
        read_bytes += len;
        lines_read += 1;
        if lines_read.is_multiple_of(u64::from(LINES_PER_CLOCK_CHECK)) && deadline.is_some_and(|d| Instant::now() >= d) {
            stopped = Some(ScanStopped { read_bytes, file_bytes, calls_seen });
            break;
        }
        if line.starts_with("{\"k\":\"r\"") {
            if let Ok(row) = serde_json::from_str::<CallRow>(&line) {
                match patches.get_mut(&row.id) {
                    Some(known) => apply(known, &row),
                    None => {
                        patches.insert(row.id.clone(), row);
                    }
                }
            }
            continue;
        }
        if !line.starts_with("{\"k\":\"c\"") {
            continue;
        }
        calls_seen += 1;
        if time_of_line(&line).is_none_or(|t| t >= from) {
            total += 1;
        }
        if !wanted(&line) {
            continue;
        }
        let Ok(row) = serde_json::from_str::<CallRow>(&line) else { continue };
        if row.t >= from && seen.insert(row.id.clone()) {
            picked.push_back(row);
            if picked.len() > limit {
                picked.pop_front();
                dropped = true;
            }
        }
    }
    let mut picked: Vec<CallRow> = picked.into();
    for row in &mut picked {
        if let Some(patch) = patches.get(&row.id) {
            apply(row, patch);
        }
    }
    (picked, total, dropped, stopped)
}

/// The `t` of a call line, read off its start without parsing the line.
pub(crate) fn time_of_line(line: &str) -> Option<i64> {
    let (_, rest) = line.split_once(",\"t\":")?;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// How many calls of the last `KEEP_DAYS` days the corpus file holds (a call
/// written twice counts twice). The time is read off the line, not parsed.
pub fn count_calls(db: &Path, now: i64) -> u64 {
    let Ok(file) = std::fs::File::open(calls_path(db)) else { return 0 };
    let from = now - KEEP_DAYS * 86_400;
    crate::attest::text_lines(std::io::BufReader::new(file))
        .filter(|l| l.starts_with("{\"k\":\"c\""))
        .filter(|l| time_of_line(l).is_none_or(|t| t >= from))
        .count() as u64
}

/// The late results of the corpus, by call id - read once by a caller that
/// reads the file in several rounds.
pub fn load_patches(db: &Path) -> HashMap<String, CallRow> {
    patches_of(&calls_path(db))
}

/// `for_each_call_after`, with the late results already read.
pub fn for_each_call_patched(
    db: &Path,
    now: i64,
    patches: &HashMap<String, CallRow>,
    after: Option<&str>,
    mut visit: impl FnMut(CallRow) -> bool,
) -> Scanned {
    let path = calls_path(db);
    let from = now - KEEP_DAYS * 86_400;
    let mut scanned = Scanned { found: after.is_none(), skipped: 0 };
    let Ok(file) = std::fs::File::open(&path) else { return scanned };
    let needle = after.map(|id| format!("{{\"k\":\"c\",\"id\":{}", serde_json::Value::String(id.to_string())));
    let mut seen: HashSet<String> = HashSet::new();
    for line in crate::attest::text_lines(std::io::BufReader::new(file)) {
        if !line.starts_with("{\"k\":\"c\"") {
            continue;
        }
        if !scanned.found {
            scanned.skipped += 1;
            scanned.found = needle.as_deref().is_some_and(|n| line.starts_with(n) && line[n.len()..].starts_with(','));
            continue;
        }
        let Ok(mut row) = serde_json::from_str::<CallRow>(&line) else { continue };
        if row.t < from || !seen.insert(row.id.clone()) {
            continue;
        }
        if let Some(patch) = patches.get(&row.id) {
            apply(&mut row, patch);
        }
        if !visit(row) {
            return scanned;
        }
    }
    scanned
}

/// The late results of a calls file, by call id; several for one id are folded.
pub(crate) fn patches_of(path: &Path) -> HashMap<String, CallRow> {
    let mut out: HashMap<String, CallRow> = HashMap::new();
    let Ok(file) = std::fs::File::open(path) else { return out };
    for line in crate::attest::text_lines(std::io::BufReader::new(file)) {
        if !line.starts_with("{\"k\":\"r\"") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<CallRow>(&line) else { continue };
        match out.get_mut(&row.id) {
            Some(known) => apply(known, &row),
            None => {
                out.insert(row.id.clone(), row);
            }
        }
    }
    out
}

/// Put a late result onto a call (or onto an earlier late result).
pub(crate) fn apply(row: &mut CallRow, patch: &CallRow) {
    if patch.ok.is_some() {
        row.ok = patch.ok;
    }
    for rule in &patch.r {
        if !row.r.contains(rule) {
            row.r.push(rule.clone());
        }
    }
    row.oth |= patch.oth;
    row.h |= patch.h;
}

/// Every reply of the corpus, oldest first, within `KEEP_DAYS`.
pub fn load_replies(db: &Path, now: i64) -> Vec<ReplyRow> {
    let from = now - KEEP_DAYS * 86_400;
    let Ok(file) = std::fs::File::open(replies_path(db)) else { return Vec::new() };
    // A reply that a live Stop recorded and a back-fill read again is one
    // reply: the same session, the same text, within two minutes.
    let mut seen: HashMap<(String, String), Vec<i64>> = HashMap::new();
    crate::attest::text_lines(std::io::BufReader::new(file))
        .filter_map(|l| serde_json::from_str::<ReplyRow>(&l).ok())
        .filter(|r| r.t >= from)
        .filter(|r| {
            let times = seen.entry((r.s.clone(), crate::sweep::fnv(&r.reply))).or_default();
            let twin = times.iter().any(|t| (t - r.t).abs() <= TWIN_REPLY_SECS);
            if !twin {
                times.push(r.t);
            }
            !twin
        })
        .collect()
}

