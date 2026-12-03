use super::*;

/// How long a memory file that another program holds is tried again before it is
/// called a problem: a backup, a scanner or another THOR program has it for a
/// moment, and a check that cried PROBLEM at that moment taught people to ignore it.
pub const STORE_LOCK_PATIENCE: Duration = Duration::from_secs(2);

pub(crate) const STORE_LOCK_STEP: Duration = Duration::from_millis(100);

/// Why the memory file could not be read, in words that tell the three apart: a drive or
/// network place that does not answer and a file another program holds are no damage, and
/// the advice for them is not the advice for a file that is damaged or gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreTrouble {
    /// The drive or network place the file is on does not answer.
    Unreachable(String),
    /// Another program seems to be holding the file, and it stayed so for `STORE_LOCK_PATIENCE`.
    InUse(String),
    /// Anything else: not there, not a memory file, damaged.
    Other(String),
}

impl std::fmt::Display for StoreTrouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreTrouble::Unreachable(why) => write!(f, "could not be reached just now: {why}"),
            StoreTrouble::InUse(why) => write!(f, "could not be opened just now, another program seems to be holding it: {why}"),
            StoreTrouble::Other(why) => f.write_str(why),
        }
    }
}

/// Whether an error says that the file is held by another program for the moment (SQLite's
/// "database is locked", Windows' sharing violation, and the "unable to open database file"
/// SQLite answers with when a sharing violation stops it). Such an error is tried again.
pub(crate) fn looks_like_a_held_file(error_text: &str) -> bool {
    let text = error_text.to_lowercase();
    ["locked", "busy", "unable to open database file", "being used by another process", "os error 32", "os error 33"].iter().any(|sign| text.contains(sign))
}

/// The place `db` lives on: the drive (`Z:\`) or the network share (`\\nas\share\`) it is
/// under. `None` for a path that names none (a relative path, or a plain Unix path).
pub(crate) fn place_of(db: &Path) -> Option<PathBuf> {
    let root = db.ancestors().last()?;
    let names_a_place = root.components().any(|part| matches!(part, std::path::Component::Prefix(_)));
    names_a_place.then(|| root.to_path_buf())
}

/// Whether the drive or network place `db` is on does not answer at all: an unplugged drive,
/// a share that is switched off, a computer that is asleep.
pub(crate) fn place_is_missing(db: &Path) -> bool {
    place_of(db).is_some_and(|place| !place.exists())
}

/// A failed read: what to say, and whether it failed the way a file held for a moment fails.
pub(crate) struct ReadFailure {
    pub(crate) why: String,
    pub(crate) held: bool,
}

/// Try `attempt` again, up to `patience` in total, while it fails the way a file held for a
/// moment fails. Any other failure, and the last of the held ones, is the answer.
pub(crate) fn retry_while_held<T>(patience: Duration, step: Duration, mut attempt: impl FnMut() -> Result<T, ReadFailure>) -> Result<T, StoreTrouble> {
    let started = Instant::now();
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(failure) if failure.held => {
                if started.elapsed() >= patience {
                    return Err(StoreTrouble::InUse(failure.why));
                }
                std::thread::sleep(step);
            }
            Err(failure) => return Err(StoreTrouble::Other(failure.why)),
        }
    }
}

// ------------------------------------------------ one reading of the log per report
//
// A full doctor would otherwise open the memory file about forty-five times, fold its live items
// about twenty-five times and read the whole event log once for each line that needs it, and on a
// long log each of those takes seconds. The log is only ever appended to, so one open handle, one
// fold and one reading serve every line as long as nothing was appended in between.

thread_local! {
    /// The reading the lines of one report share (`share_one_reading_of_the_log`). Per thread, so
    /// two reports running side by side - the tests do - never see each other's.
    static LOG_READING: std::cell::RefCell<LogReading> = std::cell::RefCell::new(LogReading::default());
    /// How often this thread really read the whole log: what the tests count.
    #[cfg(test)]
    pub(crate) static WHOLE_LOG_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often this thread really scanned the checkouts for decay: what the tests count.
    #[cfg(test)]
    pub(crate) static DECAY_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
pub(crate) struct LogReading {
    /// Reports being put together on this thread. At 0 nothing is shared: every line reads the log itself.
    pub(crate) open: usize,
    /// The newest reading: the memory file it came from, the log's newest sequence number when it
    /// was read, and every event.
    pub(crate) latest: Option<(PathBuf, i64, Arc<Vec<Event>>)>,
    /// The memory file's one open handle for the lines of a report.
    pub(crate) store: Option<(PathBuf, Rc<EventStore>)>,
    /// The live items folded from the log: the memory file, the log's newest sequence number
    /// when they were folded, and the items.
    pub(crate) items: Option<(PathBuf, i64, Rc<Vec<serve::live::LiveItem>>)>,
    /// How often each item was served and which got a verdict, folded from the event kinds: the
    /// memory file, the log's newest sequence number when they were folded, and the fold.
    pub(crate) judged: Option<(PathBuf, i64, Rc<ServedAndJudged>)>,
    /// The decay of every project under one `--checkouts` folder (`decay_check`).
    pub(crate) decay: Option<(PathBuf, Option<PathBuf>, Rc<DecayCheck>)>,
}

/// Held while one report, or one whole doctor run, is put together: every line that needs the
/// whole event log shares ONE reading of it. Dropped, the reading is forgotten. Holding it
/// changes nothing a line prints. It belongs to the thread that took it (the reading lives in a
/// thread-local), so it cannot be sent to another one.
#[must_use = "the log is read once only while this is held"]
pub struct OneReadingOfTheLog {
    /// What makes it belong to one thread.
    pub(crate) _thread: std::marker::PhantomData<*const ()>,
    /// The lines of a report ask the same refusals whether a session judged its own: one answer each.
    pub(crate) _proofs: serve::attest::SelfProofsKept,
}

/// Start sharing one reading of the event log on this thread, until the returned guard is dropped.
/// `report`, `eval_report` and `plain_summary_with` hold one for themselves; doctor holds one
/// around all three, so the short version and the report share a reading as well.
pub fn share_one_reading_of_the_log() -> OneReadingOfTheLog {
    LOG_READING.with(|r| r.borrow_mut().open += 1);
    OneReadingOfTheLog { _thread: std::marker::PhantomData, _proofs: serve::attest::keep_self_proofs() }
}

impl Drop for OneReadingOfTheLog {
    fn drop(&mut self) {
        LOG_READING.with(|r| {
            let mut r = r.borrow_mut();
            r.open -= 1;
            if r.open == 0 {
                r.latest = None;
                r.store = None;
                r.items = None;
                r.judged = None;
                r.decay = None;
            }
        });
    }
}

/// The memory file at `db`, opened for reading: inside a report the lines share one handle, outside
/// one every call opens its own. The error is the reason, ready for a "not checked" line.
pub(crate) fn open_store(db: &Path) -> Result<Rc<EventStore>, String> {
    let shared = LOG_READING.with(|r| match &r.borrow().store {
        Some((path, store)) if path == db => Some(store.clone()),
        _ => None,
    });
    if let Some(store) = shared {
        return Ok(store);
    }
    let store = Rc::new(EventStore::open_existing(db).map_err(|e| format!("{e:#}"))?);
    LOG_READING.with(|r| {
        let mut r = r.borrow_mut();
        if r.open > 0 {
            r.store = Some((db.to_path_buf(), store.clone()));
        }
    });
    Ok(store)
}

/// The decay of every project under `checkouts` (`decay_check`): inside a report the first ask
/// computes it with `compute` and the later ones get that answer.
pub(crate) fn shared_decay(db: &Path, checkouts: Option<&Path>, compute: impl FnOnce() -> DecayCheck) -> Rc<DecayCheck> {
    let shared = LOG_READING.with(|r| match &r.borrow().decay {
        Some((path, root, found)) if path == db && root.as_deref() == checkouts => Some(found.clone()),
        _ => None,
    });
    if let Some(found) = shared {
        return found;
    }
    let found = Rc::new(compute());
    LOG_READING.with(|r| {
        let mut r = r.borrow_mut();
        if r.open > 0 {
            r.decay = Some((db.to_path_buf(), checkouts.map(Path::to_path_buf), found.clone()));
        }
    });
    found
}

/// The live items of `store`, which is the memory at `db`: inside a report the first ask folds
/// them and the later ones get that fold while the log's newest sequence number has not moved.
pub(crate) fn live_items_of(store: &EventStore, db: &Path) -> Result<Rc<Vec<serve::live::LiveItem>>, String> {
    let Ok(tip) = store.log_tip() else {
        return serve::live::live_items(store).map(Rc::new).map_err(|e| format!("{e:#}"));
    };
    let shared = LOG_READING.with(|r| match &r.borrow().items {
        Some((path, seq, items)) if path == db && *seq == tip => Some(items.clone()),
        _ => None,
    });
    if let Some(items) = shared {
        return Ok(items);
    }
    let items = Rc::new(serve::live::live_items(store).map_err(|e| format!("{e:#}"))?);
    LOG_READING.with(|r| {
        let mut r = r.borrow_mut();
        if r.open > 0 {
            r.items = Some((db.to_path_buf(), tip, items.clone()));
        }
    });
    Ok(items)
}

/// How often each item was served, and which items got a verdict (useful or noise).
pub(crate) type ServedAndJudged = (std::collections::HashMap<String, usize>, std::collections::HashSet<String>);

/// `served_and_judged` of `store`, which is the memory at `db`: inside a report the first ask
/// folds the event kinds and the later ones get that fold while the log's newest sequence number
/// has not moved.
pub(crate) fn served_and_judged_of(store: &EventStore, db: &Path) -> anyhow::Result<Rc<ServedAndJudged>> {
    let tip = store.log_tip()?;
    let shared = LOG_READING.with(|r| match &r.borrow().judged {
        Some((path, seq, folded)) if path == db && *seq == tip => Some(folded.clone()),
        _ => None,
    });
    if let Some(folded) = shared {
        return Ok(folded);
    }
    let folded = Rc::new(super::judgement::served_and_judged(store)?);
    LOG_READING.with(|r| {
        let mut r = r.borrow_mut();
        if r.open > 0 {
            r.judged = Some((db.to_path_buf(), tip, folded.clone()));
        }
    });
    Ok(folded)
}

/// The line for a check that could not run because the memory could not be read: never an empty
/// result, which would read as "nothing found".
pub(crate) fn not_checked(label: &str, why: &str) -> String {
    format!("{label}: could not be checked, the memory could not be read ({why})")
}

/// The line for a check that could not run for a reason of the machine (a program that failed
/// or took too long), never an empty result.
pub(crate) fn could_not_check(label: &str, why: &str) -> String {
    format!("{label}: could not be checked ({why})")
}

/// Every event of the log of `store`, which is the memory at `db`.
///
/// Outside a report this is `get_all_events`. Inside one, the first ask reads
/// the log and the later ones get that same reading while the log's newest sequence number has
/// not moved. An event is only ever appended (`EventStore::cache_fingerprint` is built on that),
/// so a log that grew meanwhile is read again: no line is ever handed a log older than the one on
/// disk. The number is taken BEFORE the reading, so an append between the two only costs a second
/// reading, never a stale one.
pub(crate) fn all_events(store: &EventStore, db: &Path) -> Result<Arc<Vec<Event>>, String> {
    if LOG_READING.with(|r| r.borrow().open == 0) {
        return read_the_whole_log(store).map(Arc::new);
    }
    let newest = store.log_tip().map_err(|e| e.to_string())?;
    let shared = LOG_READING.with(|r| match &r.borrow().latest {
        Some((path, seq, events)) if path == db && *seq == newest => Some(events.clone()),
        _ => None,
    });
    if let Some(events) = shared {
        return Ok(events);
    }
    let events = Arc::new(read_the_whole_log(store)?);
    LOG_READING.with(|r| r.borrow_mut().latest = Some((db.to_path_buf(), newest, events.clone())));
    Ok(events)
}

pub(crate) fn read_the_whole_log(store: &EventStore) -> Result<Vec<Event>, String> {
    #[cfg(test)]
    WHOLE_LOG_READS.with(|n| n.set(n.get() + 1));
    store.get_all_events().map_err(|e| e.to_string())
}

/// Open `db` and read every event, or say why that could not be done (no "memory
/// store: " prefix - the caller adds whatever prefix fits it). The one place that decides
/// what "the store is not available" means: shared by `store_line` (which turns a failure
/// here into the first health line), `plain_summary` and `gate_verdict` (which fails OPEN on
/// exactly the same cases - missing, or present but unreadable).
///
/// A file another program holds is tried again for `STORE_LOCK_PATIENCE` first, and a
/// file on a drive or network place that does not answer is not "not found" but "could
/// not be reached just now": nothing is damaged in either case.
pub(crate) fn open_and_read(db: &Path) -> Result<Arc<Vec<Event>>, StoreTrouble> {
    open_and_read_with(db, STORE_LOCK_PATIENCE, STORE_LOCK_STEP)
}

pub(crate) fn open_and_read_with(db: &Path, patience: Duration, step: Duration) -> Result<Arc<Vec<Event>>, StoreTrouble> {
    if !db.exists() {
        return Err(if place_is_missing(db) {
            StoreTrouble::Unreachable(format!("{} is on a drive or network place that does not answer", db.display()))
        } else {
            StoreTrouble::Other(format!("not found at {}", db.display()))
        });
    }
    retry_while_held(patience, step, || {
        let store = open_store(db).map_err(|e| ReadFailure {
            why: format!("found at {}, but could not be opened ({e})", db.display()),
            held: looks_like_a_held_file(&e),
        })?;
        all_events(&store, db).map_err(|e| ReadFailure {
            why: format!("found at {} but could not be read ({e})", db.display()),
            held: looks_like_a_held_file(&e),
        })
    })
}

/// Whether the event log's hash chain, and the independent differential
/// fold, both hold. The one place that decides "is the chain broken",
/// shared by `store_line`'s prose and `gate_verdict`'s pass/fail check, so
/// the two can never disagree about what counts as intact.
pub(crate) fn chain_intact(events: &[Event]) -> bool {
    verify_chain_integrity(events).is_ok() && DifferentialAuditor::verify_consistency(events).is_ok()
}

/// Component 1+2: does the store exist, how many events, is the chain
/// (hash continuity + the independent differential fold) intact.
pub fn store_line(db: &Path) -> String {
    let events = match open_and_read(db) {
        Ok(e) => e,
        Err(msg) => return format!("memory store: {msg}"),
    };
    if chain_intact(&events) {
        format!("memory store: {} events, chain intact", events.len())
    } else {
        let reason = verify_chain_integrity(&events)
            .err()
            .or_else(|| DifferentialAuditor::verify_consistency(&events).err())
            .unwrap_or_else(|| "unknown".to_string());
        format!("memory store: {} events, CHAIN BROKEN ({reason})", events.len())
    }
}

/// The ids of the items that have more than one current version (a split item).
/// Every live read skips such an item, so a split rule fires nowhere, and an
/// older memory can hold some.
pub fn split_item_ids(events: &[Event]) -> Vec<String> {
    let mut ids: Vec<String> =
        thor_core::cas::compute_head_sets(events).into_iter().filter(|(_, set)| set.heads.len() > 1).map(|(id, _)| id).collect();
    ids.sort();
    ids
}

/// What a split item means and the one next step, naming at most ten ids.
pub(crate) fn split_items_words(ids: &[String]) -> String {
    let shown: Vec<String> = ids.iter().take(10).map(|id| format!("'{id}'")).collect();
    let more = if ids.len() > 10 { format!(" and {} more", ids.len() - 10) } else { String::new() };
    format!(
        "{} note(s) exist in two versions at once, so THOR skips them and a rule among them does not fire: {}{more}. Next step: ask your assistant to settle them (read each one's `history`, then `resolve` keeping the right version).",
        ids.len(),
        shown.join(", ")
    )
}

/// The long report's line for split items; silent when there are none.
pub fn split_items_line(db: &Path) -> Option<String> {
    let events = open_and_read(db).ok()?;
    let ids = split_item_ids(&events);
    (!ids.is_empty()).then(|| format!("split items: {}", split_items_words(&ids)))
}

/// Component 3: is a code index configured, and if so, at which commit
/// (plus how far the working copy has drifted from it).
pub fn code_index_line(index_db: Option<&Path>, repo: Option<&Path>) -> String {
    match (index_db, repo) {
        (Some(index_db), Some(repo)) => {
            if !index_db.exists() {
                return format!("code index: not found at {}", index_db.display());
            }
            match serve::lookup::code_index_status(index_db, repo) {
                Ok(p) => code_index_words(&p),
                Err(e) => format!("code index: could not be checked ({e})"),
            }
        }
        (None, None) => "code index: not checked (name one with --index-db and --repo to check it)".to_string(),
        _ => "code index: not checked (pass both --index-db and --repo to check one)".to_string(),
    }
}

/// What the code index's status says, in one line. The same COMMIT is not the same FILES, so
/// uncommitted changes are named, and a number that could not be read is said so, never
/// read as "no drift".
pub(crate) fn code_index_words(p: &serve::lookup::CodeProvenance) -> String {
    let indexed = short(&p.indexed_commit);
    let mut line = match (&p.current_commit, p.uncommitted_changed) {
        (Err(e), _) => format!("code index: at commit {indexed}, but the repository could not be read ({e})"),
        (Ok(current), changed) if *current == p.indexed_commit => match changed {
            Some(0) => format!("code index: at commit {indexed}, matches the working copy"),
            Some(n) => format!("code index: at commit {indexed}, but {n} file(s) in the working copy are uncommitted - their line numbers are stale"),
            None => format!("code index: at commit {indexed}, but the working copy could not be checked for uncommitted changes"),
        },
        (Ok(current), _) => {
            let differ = p.files_differ.map(|n| n.to_string()).unwrap_or_else(|| "an unknown number of".to_string());
            format!("code index: at commit {indexed}, working copy is at {} ({differ} file(s) differ)", short(current))
        }
    };
    if let Some(note) = serve::lookup::other_checkout_line(p) {
        line.push_str(" - ");
        line.push_str(&note);
    }
    line
}

/// Component 4: is a replica configured, and does it run level with us.
pub fn replica_line(db: &Path, replica: Option<(&str, &str)>) -> String {
    let Some((base, token)) = replica else {
        return "replica: not checked (name a copy with --to to check it)".to_string();
    };
    let store = match open_store(db) {
        Ok(s) => s,
        Err(e) => return format!("replica: configured at {base}, but the local store could not be opened ({e})"),
    };
    let (local_seq, _) = match store.contiguous_tip() {
        Ok(t) => t,
        Err(e) => return format!("replica: configured at {base}, but the local tip could not be read ({e})"),
    };
    match crate::transport::remote_cursor(base, token) {
        Ok(remote) => {
            let lag = local_seq - remote.contiguous_seq;
            if lag == 0 {
                format!("replica: {base}, in sync ({local_seq} events on both sides)")
            } else if lag > 0 {
                format!("replica: {base}, BEHIND by {lag} event(s) ({} of {local_seq})", remote.contiguous_seq)
            } else {
                format!("replica: {base}, AHEAD of us by {} event(s) - not a plain replica of this store", -lag)
            }
        }
        Err(e) => format!("replica: {base}, UNREACHABLE ({e})"),
    }
}

/// The write-ahead log's own sidecar path: SQLite spells it `<db>-wal`,
/// literally appended to the whole file name (never `.with_extension`, which
/// would replace `.db` instead of extending it).
pub(crate) fn wal_sidecar_path(db: &Path) -> std::path::PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push("-wal");
    std::path::PathBuf::from(name)
}

/// The `-wal` sidecar's raw size in bytes, `None` when it does not exist.
/// Nothing but a `stat` - see `wal_line_from_size`'s doc comment for why
/// `report` has to call this before it opens any connection to `db`, rather
/// than leaving `wal_line_from_size` to read the file for itself.
pub(crate) fn wal_raw_size(db: &Path) -> Option<u64> {
    std::fs::metadata(wal_sidecar_path(db)).ok().map(|m| m.len())
}

/// Whether the write-ahead log has grown past anything a landing checkpoint
/// would ever leave behind, given an ALREADY-MEASURED `wal_size` - `None`
/// when there was nothing to measure or it has not grown past the bar, so
/// this stays silent for the ordinary case of a WAL that grows and shrinks
/// all the time by design.
///
/// It takes `wal_size` as a parameter instead of reading the file itself because the size must
/// be read BEFORE `report` calls `store_line`: that opens and closes the report's own
/// connection to `db`, and when it is the only connection on the store (a new user's first
/// `doctor` run) SQLite may checkpoint and shrink the WAL the moment it closes, and discards a
/// `-wal` file with an invalid header the moment any connection opens (which is what a
/// hand-built fixture looks like). A size read later would find the evidence gone. `report`
/// therefore measures first and hands the result in here.
///
/// BOTH CONDITIONS below, on purpose - bigger than the store AND at least 64
/// MB. The size comparison alone would flag a brand new, still-tiny store
/// the moment its WAL is merely bigger than an almost-empty database file: a
/// comparison that is honest about the RATIO and dishonest about the
/// STAKES. The 64 MB floor is what keeps silence the right answer for
/// exactly that case, so a fresh small store never nags.
pub(crate) fn wal_line_from_size(wal_size: Option<u64>, db: &Path) -> Option<String> {
    const MB: u64 = 1024 * 1024;
    const WAL_FLOOR_BYTES: u64 = 64 * MB;
    let wal_size = wal_size?;
    if wal_size < WAL_FLOOR_BYTES {
        return None;
    }
    let db_size = std::fs::metadata(db).ok()?.len();
    if wal_size <= db_size {
        return None;
    }
    Some(format!(
        "wal: the write-ahead log is {:.1} MB, bigger than the {:.1} MB store itself - a checkpoint is not \
         landing; a long-running reader or a repair loop is holding it open",
        wal_size as f64 / MB as f64,
        db_size as f64 / MB as f64
    ))
}

/// Same computation as `wal_line_from_size`, but measures the WAL itself
/// first - for a standalone caller that is not `report` and has not already
/// taken that measurement before opening a connection of its own. `report`
/// must NOT use this: see `wal_line_from_size`'s doc comment for why the
/// measurement has to happen before any connection to `db` is opened, which
/// this function has no way to guarantee on a caller's behalf.
pub fn wal_line(db: &Path) -> Option<String> {
    wal_line_from_size(wal_raw_size(db), db)
}

/// The first eight characters of a commit hash, for a line a person reads.
pub(crate) fn short(hash: &str) -> &str {
    &hash[..hash.len().min(8)]
}
