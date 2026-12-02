use super::*;

/// A `file:` URI for `path` with `immutable=1` (see `EventStore::open_read_only`).
/// Only the characters a URI gives a meaning of its own are escaped; on Windows
/// a backslash becomes a slash and an extended-length `\\?\` prefix is dropped,
/// because SQLite reads `file:///C:/...` as the local path `C:/...`.
fn immutable_uri(path: &Path) -> String {
    let mut raw = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            raw = rest.to_string();
        }
        raw = raw.replace('\\', "/");
    }
    let mut encoded = String::with_capacity(raw.len() + 16);
    for c in raw.chars() {
        match c {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            ' ' => encoded.push_str("%20"),
            _ => encoded.push(c),
        }
    }
    let prefix = if encoded.starts_with('/') {
        "file://"
    } else if path.is_absolute() {
        "file:///"
    } else {
        "file:"
    };
    format!("{prefix}{encoded}?immutable=1")
}

/// The size above which the write-ahead log of a store is checkpointed at open.
pub(crate) const WAL_CHECKPOINT_BYTES: u64 = 4 * 1024 * 1024;

/// Whether the `-wal` file beside `path` is over `WAL_CHECKPOINT_BYTES`.
pub(crate) fn wal_is_large(path: &Path) -> bool {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    std::fs::metadata(std::path::PathBuf::from(wal)).is_ok_and(|m| m.len() > WAL_CHECKPOINT_BYTES)
}

impl EventStore {
    pub fn new(path: &Path) -> SqlResult<Self> {
        let conn = Connection::open(path)?;
        // Serialize competing writers instead of erroring with SQLITE_BUSY.
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA journal_mode = WAL")?;
        conn.execute_batch("PRAGMA synchronous = FULL")?;
        // A bigger page cache than SQLite's 2MB default (negative = KiB, so
        // 20000 = ~20MB): this connection reads the SAME event-table pages
        // more than once in a single hook call (the heads projection join,
        // then the verdict read of the decay context), and the
        // default cache is smaller than the log on any real store, so the
        // second and third reads were paying for a disk fetch that the first
        // read had already done moments earlier. Read-only tuning: changes
        // nothing about what any query returns.
        conn.execute_batch("PRAGMA cache_size = -20000")?;
        // Cap how large the WAL is allowed to stay after a checkpoint fully
        // reclaims it (64 MiB - generous for this store's write volume, far
        // below the 3.4 GB one was measured to reach with no cap at all).
        // `journal_size_limit` is a per-connection setting, not one WAL mode
        // persists to the database file, so every constructor that can leave
        // a checkpoint to run sets it again rather than relying on an earlier
        // connection having done so.
        conn.execute_batch("PRAGMA journal_size_limit = 67108864")?;
        Self::init_schema(&conn)?;
        Self::sync_fts(&conn)?;
        Self::ensure_item_binding_projection(&conn)?;
        // Best-effort reclaim on every open: PASSIVE never blocks a reader or
        // writer and never turns a healthy open into a failed one (it just
        // checkpoints fewer frames, or none, under contention), so ordinary
        // use gets a chance to walk the WAL back down without a background
        // thread or timer. Errors are deliberately not propagated - a
        // checkpoint is a nicety, never a precondition for opening the store.
        // Only when the WAL has grown past what SQLite's own automatic checkpoint (1000 pages,
        // about 4 MiB) leaves behind: a smaller one is walked back by the next writer's commit
        // anyway, and the call is the dearest part of an open that has nothing to do.
        if wal_is_large(path) {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE)");
        }
        Ok(EventStore { conn, session_reads: Default::default() })
    }

    /// Open an EXISTING store to look at it: no create, no schema work, no FTS
    /// heal. `new` is the right constructor for anything that writes, but the
    /// inspection commands (doctor, fsck, status) went through it too, and it
    /// CREATES the file when it is missing. A typo in `--db` therefore produced a
    /// brand-new empty store that then looked like a healthy but empty THOR -
    /// the worst possible answer to "why is my memory not coming back". Skipping
    /// the FTS heal also lets fsck report a broken projection instead of quietly
    /// repairing it during its own open and then declaring itself OK; a normal
    /// command still heals it, because every writer keeps using `new`.
    /// Not the same as read-only: SQLite touches the -wal and -shm companions on
    /// any open. What this guarantees is narrower and is what matters - it never
    /// creates your store and never changes what is in it.
    pub fn open_existing(path: &Path) -> anyhow::Result<Self> {
        anyhow::ensure!(
            path.exists(),
            "no THOR store at {} - this command never creates one; check the path (--db) \
             or store your first memory to create it",
            path.display()
        );
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_secs(5))?;
        // Same cap `new()` sets, and the same reason: a per-connection
        // setting, not one WAL mode remembers on its own. Setting it changes
        // nothing about what is in the store - only how big its -wal
        // companion is allowed to stay the next time anything checkpoints -
        // so it holds within this constructor's own "never changes what is
        // in it" guarantee.
        conn.execute_batch("PRAGMA journal_size_limit = 67108864")?;
        Ok(EventStore { conn, session_reads: Default::default() })
    }

    /// Open an EXISTING store so that nothing in its directory changes: no
    /// create, no schema work, no checkpoint, and no write can succeed (the
    /// connection itself is read-only, so an append fails instead of landing).
    /// For a caller that promised to leave no trace (`serve hook --no-record`).
    ///
    /// WHY TWO SHAPES. A read-only SQLite connection to a WAL-mode store still
    /// creates the `-wal` and `-shm` companions when they are missing, and
    /// leaves them behind (on a closed copy: two new files
    /// after one read). So:
    /// - no `-wal` beside the store: nothing is writing to it right now and
    ///   every committed page is in the main file, so it is opened
    ///   `immutable` - read straight from the file, no companion created. The
    ///   price, stated rather than hidden: a writer that starts DURING this
    ///   read is not seen, and in the worst case the read fails, which a
    ///   hook caller treats as "nothing to say".
    /// - a `-wal` present: another connection is live (or one was copied along
    ///   with the store), so the companions already exist and are read
    ///   through normally. Every reader of a live WAL store takes its read
    ///   lock in the `-shm` index; that is SQLite's own coordination file,
    ///   not store content, and it is the one file a read can still touch.
    pub fn open_read_only(path: &Path) -> anyhow::Result<Self> {
        anyhow::ensure!(path.is_file(), "no THOR store at {} - a read-only open never creates one", path.display());
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let conn = if Path::new(&wal).exists() {
            Connection::open_with_flags(path, flags)?
        } else {
            Connection::open_with_flags(immutable_uri(path), flags)?
        };
        conn.busy_timeout(Duration::from_secs(5))?;
        Ok(EventStore { conn, session_reads: Default::default() })
    }

    pub fn in_memory() -> SqlResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA journal_mode = WAL")?;
        conn.execute_batch("PRAGMA synchronous = FULL")?;
        Self::init_schema(&conn)?;
        Self::sync_fts(&conn)?;
        Self::ensure_item_binding_projection(&conn)?;
        Ok(EventStore { conn, session_reads: Default::default() })
    }

    /// The file this store lives in, as SQLite reports it; `None` for an
    /// in-memory store. For a message that has to name the very memory this
    /// process has open, so a command it prints never lands in another one
    /// (`model::store::register_command_for`).
    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.conn.path().filter(|p| !p.is_empty()).map(std::path::PathBuf::from)
    }
}
