use super::*;

/// How long one Stop may spend reading transcripts for the list.
pub const TIME_BOX: Duration = Duration::from_secs(10);

/// How many bytes at the start of a file, and right before the saved offset,
/// are hashed to notice a file that was rewritten instead of appended to.
pub(crate) const GUARD_BYTES: u64 = 4096;

pub(crate) const USER_NEEDLE: &[u8] = b"\"user\"";
pub(crate) const QUEUED_NEEDLE: &[u8] = b"\"queued_command\"";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileProgress {
    /// Bytes read, up to the end of the last whole line.
    pub offset: u64,
    head: u64,
    tail: u64,
    /// Messages of the whole lines read: after the window start, any end, not
    /// yet de-duplicated.
    pub items: Vec<Said>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub since_ms: i64,
    pub files: BTreeMap<String, FileProgress>,
}

pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// The hashes of the first and of the last `GUARD_BYTES` bytes before `offset`.
pub(crate) fn guard(file: &Path, offset: u64) -> Option<(u64, u64)> {
    let mut handle = std::fs::File::open(file).ok()?;
    let span = offset.min(GUARD_BYTES) as usize;
    let mut head = vec![0u8; span];
    handle.read_exact(&mut head).ok()?;
    let mut tail = vec![0u8; span];
    handle.seek(SeekFrom::Start(offset - span as u64)).ok()?;
    handle.read_exact(&mut tail).ok()?;
    Some((fnv(&head), fnv(&tail)))
}

/// One line as a message, when it is one inside the window start. The same
/// steps as `collect_in_full` takes per line, minus the window's end.
pub(crate) fn said_of_line(line: &str, since_ms: i64) -> Option<Said> {
    let text = owner_prompt(line)?;
    let at_ms = serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v.get("timestamp").and_then(|t| t.as_str()).and_then(ms_of_timestamp))?;
    if at_ms <= since_ms {
        return None;
    }
    let said = tidy(&text);
    (said.chars().count() >= MIN_CHARS).then_some(Said { at_ms, text: said })
}

pub(crate) enum FileRead {
    /// All of it read: the progress up to the last whole line, and what a last
    /// line without a line end holds (never kept: the file may still be writing it).
    Done { state: FileProgress, open_line: Vec<Said> },
    /// The deadline came first: the progress so far.
    TimedOut(FileProgress),
    Unreadable,
}

pub(crate) fn read_file(file: &Path, prior: Option<&FileProgress>, since_ms: i64, deadline: Option<Instant>) -> FileRead {
    let Ok(mut handle) = std::fs::File::open(file) else { return FileRead::Unreadable };
    let Ok(len) = handle.metadata().map(|m| m.len()) else { return FileRead::Unreadable };
    let mut state = match prior {
        Some(p) if p.offset <= len && guard(file, p.offset) == Some((p.head, p.tail)) => p.clone(),
        _ => FileProgress::default(),
    };
    if handle.seek(SeekFrom::Start(state.offset)).is_err() {
        return FileRead::Unreadable;
    }
    let finder = memchr::memmem::Finder::new(USER_NEEDLE);
    let queued = memchr::memmem::Finder::new(QUEUED_NEEDLE);
    let mut reader = std::io::BufReader::with_capacity(256 * 1024, handle.take(len - state.offset));
    let mut raw = Vec::new();
    let mut open_line = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) => return FileRead::Done { state, open_line },
            Ok(_) => {}
            Err(_) => return FileRead::Unreadable,
        }
        let whole = raw.ends_with(b"\n");
        let mut body: &[u8] = &raw;
        if whole {
            body = &body[..body.len() - 1];
        }
        if let Some(rest) = body.strip_suffix(b"\r") {
            body = rest;
        }
        let found = if finder.find(body).is_some() || queued.find(body).is_some() { said_of_line(&String::from_utf8_lossy(body), since_ms) } else { None };
        if whole {
            state.offset += raw.len() as u64;
            state.items.extend(found);
        } else {
            open_line.extend(found);
        }
        // Checked after a line was taken, so every call moves on by at least one.
        if whole && deadline.is_some_and(|d| Instant::now() >= d) {
            return FileRead::TimedOut(state);
        }
    }
}

/// The main transcripts of `project` that can hold a message after `since_ms`
/// (a file nobody wrote to since the window opened holds nothing in it: the
/// window is by message time, and a line is written no later than the file's
/// last modification), and how many files could not be read for their folder.
#[doc(hidden)]
pub fn files_of(root: &Path, project: &str, since_ms: i64) -> (Vec<PathBuf>, usize) {
    let mut out = Vec::new();
    let mut unreadable = 0;
    let mut resolved: HashMap<String, bool> = HashMap::new();
    for file in main_transcripts(root) {
        let modified = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        if modified.is_some_and(|m| m < since_ms) {
            continue;
        }
        match session_of(&file, project, &mut resolved) {
            Ok(true) => out.push(file),
            Ok(false) => {}
            Err(_) => unreadable += 1,
        }
    }
    (out, unreadable)
}

/// Every message the owner typed in the main sessions of `project` after
/// `since_ms` and at or before `until_ms`: 20 characters or longer, identical
/// texts once (the oldest), secrets blanked, oldest first. A session belongs to
/// every project a working folder in its first lines or its tail resolves to
/// (`session_of`). Reads under `deadline`
/// and goes on from `progress`; `None` when the deadline came first (the
/// progress then holds what was read, and nothing of the list may be used).
pub fn collect_resumable(root: &Path, project: &str, since_ms: i64, until_ms: i64, deadline: Option<Instant>, progress: &mut Progress) -> Option<Collected> {
    if progress.since_ms != since_ms {
        *progress = Progress { since_ms, files: BTreeMap::new() };
    }
    let mut found: Vec<Said> = Vec::new();
    let (files, mut unreadable) = files_of(root, project, since_ms);
    let mut read: BTreeMap<String, FileProgress> = BTreeMap::new();
    let mut timed_out: Option<(String, FileProgress)> = None;
    for file in files {
        let key = file.to_string_lossy().to_string();
        match read_file(&file, progress.files.get(&key), since_ms, deadline) {
            FileRead::Unreadable => unreadable += 1,
            FileRead::Done { state, open_line } => {
                found.extend(state.items.iter().cloned());
                found.extend(open_line);
                read.insert(key, state);
            }
            FileRead::TimedOut(state) => {
                timed_out = Some((key, state));
                break;
            }
        }
    }
    if let Some((key, state)) = timed_out {
        // Keep what is known: files read in full, the file the deadline came
        // in, and the earlier progress of files not reached yet.
        let mut next = std::mem::take(&mut progress.files);
        for (key, mut state) in read.into_iter().chain(std::iter::once((key, state))) {
            match guard(Path::new(&key), state.offset) {
                Some((head, tail)) => {
                    state.head = head;
                    state.tail = tail;
                    next.insert(key, state);
                }
                None => {
                    next.remove(&key);
                }
            }
        }
        progress.files = next;
        return None;
    }
    found.retain(|s| s.at_ms <= until_ms);
    found.sort_by(|a, b| a.at_ms.cmp(&b.at_ms).then_with(|| a.text.cmp(&b.text)));
    let mut seen = std::collections::HashSet::new();
    found.retain(|s| seen.insert(s.text.clone()));
    Some(Collected { list: found, unreadable })
}

/// `collect_resumable` without a deadline and without earlier progress: the
/// whole list at once.
pub fn collect_in(root: &Path, project: &str, since_ms: i64, until_ms: i64) -> Collected {
    collect_resumable(root, project, since_ms, until_ms, None, &mut Progress::default()).expect("no deadline, so it finishes")
}
