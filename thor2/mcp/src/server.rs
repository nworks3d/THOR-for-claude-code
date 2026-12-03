use super::*;

#[derive(Clone)]
pub struct ThorMcpServer {
    pub(crate) store: Arc<Mutex<EventStore>>,
    pub(crate) code: Option<CodeIndexPaths>,
    /// Where this store's vector sidecar lives, so `lookup` can search on
    /// meaning and not only on the letter. `None` for a store with no file of
    /// its own (every in-memory test store), and then `lookup` is literal.
    pub(crate) vectors: Option<std::path::PathBuf>,
    /// A loaded embedder, reused across `lookup` calls: loading the model from
    /// disk takes about a second (see `serve::embed::Embedder`), and this
    /// server lives as long as its session. `None` until the first `lookup`
    /// that reaches the semantic path loads it (see
    /// `serve::lookup::search_best_effort_cached`).
    #[cfg(feature = "semantic")]
    pub(crate) embedder_cache: Arc<Mutex<Option<serve::embed::Embedder>>>,
    /// The checkout this server was started in, if it is one. The write
    /// gate's neighbourhood toll needs somewhere to run a check against, and
    /// `None` simply means no toll - the same fail-open rule every other
    /// check in this system follows when its anchor does not resolve.
    pub(crate) root: Option<Arc<PathBuf>>,
    /// The linked worktree this server was started in, when it was started
    /// in one - `root` above is then its MAIN checkout (`serve::project::
    /// git_root` follows the worktree's pointer). Kept so `remember`/`revise`
    /// can refuse a check that holds only here (see
    /// `refuse_a_worktree_only_check`).
    pub(crate) worktree: Option<Arc<PathBuf>>,
    /// Replica divert mode: when set, `remember`, `revise` and `retract` do
    /// NOT write to this store. They append the call to the capture inbox at
    /// this path instead, for the authority to replay (see
    /// `thor_core::inbox` for why a replica may never append to its own log).
    /// `None` on the authority itself, which is every local session.
    pub(crate) inbox: Option<Arc<PathBuf>>,
    /// The second lane, in its own file. Everyday knowledge - recipes, books
    /// read, a training log - lives here and nowhere near the event store, so
    /// it can never take one of the four slots, never crowd a standing rule,
    /// and never turn up in the same list as a project. `None` means the two
    /// library tools say plainly that no library is configured; they never
    /// answer empty, which would read as "you have nothing filed".
    pub(crate) library: Option<Arc<PathBuf>>,
    /// The long library entries this server has already asked about, so the
    /// question is asked BEFORE the answer counts.
    ///
    /// A model that sees the escape hatch in the tool schema fills it in on its
    /// first attempt and never reads the refusal, so the first long entry is
    /// always refused and only a caller that comes back after reading that
    /// refusal can answer it.
    ///
    /// In memory on purpose: a restart costs one extra refusal, and nothing
    /// about this belongs in the log.
    pub(crate) asked_piles: Arc<Mutex<std::collections::HashSet<u64>>>,
    /// The verdict `mark` itself most recently wrote for each item id, this
    /// process only.
    ///
    /// Every verdict is stamped with one shared session name ("mcp") when the
    /// server has no session hint, so the store cannot always tell one Claude
    /// Code session's verdict from the next one's. This process can: it lives
    /// exactly as long as one session (stdio, one client). Without it a verdict
    /// replayed from a stale debt list repeats an identical noise verdict given
    /// earlier in the same session, and two noise marks retire an item from every
    /// injection surface.
    ///
    /// In memory on purpose, like `asked_piles`: never persisted, read by
    /// nothing but `mark`, and a restart forgets it.
    pub(crate) mark_history: Arc<Mutex<std::collections::HashMap<String, MarkRecord>>>,
    /// The real calls in the log (`serve::legit::Corpus`) every trial reads:
    /// loaded on the first write that runs one, then refreshed from the last
    /// seq it read (inside `serve::teeth::trial_for_write`) - never reloaded
    /// whole for each write.
    pub(crate) corpus: Arc<Mutex<Option<serve::legit::Corpus>>>,
    /// The session this server writes for: its own checkout and project, from
    /// the folder it was started in, and its Claude Code session id. Only the
    /// stdio server a session starts has one (`with_session`); a drain
    /// replaying a replica's queue and every in-process test run with none, so
    /// no write there is judged as if it came from inside a project.
    pub(crate) session: serve::teeth::SessionCtx,
    #[allow(dead_code)] // read only inside the #[tool_handler] macro expansion
    pub(crate) tool_router: ToolRouter<Self>,
}

impl ThorMcpServer {
    pub fn new(store: EventStore) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            code: None,
            vectors: None,
            #[cfg(feature = "semantic")]
            embedder_cache: Arc::new(Mutex::new(None)),
            root: None,
            worktree: None,
            inbox: None,
            library: None,
            asked_piles: Arc::new(Mutex::new(std::collections::HashSet::new())),
            mark_history: Arc::new(Mutex::new(std::collections::HashMap::new())),
            corpus: Arc::new(Mutex::new(None)),
            session: serve::teeth::SessionCtx::default(),
            tool_router: Self::tool_router(),
        }
    }

    /// Same server, with a code index wired up so `search_code` can answer.
    /// Without this the tool still exists and says plainly that no index is
    /// configured - it never returns an empty result that reads like "your
    /// code does not contain that".
    pub fn with_code_index(store: EventStore, code: CodeIndexPaths) -> Self {
        Self { code: Some(code), ..Self::new(store) }
    }

    /// Point `lookup` at this store's vector sidecar, so a question is answered
    /// on letter AND meaning like the command line's `search` does ("bbq
    /// recept" finds the barbecue recipes although no item holds that string).
    pub fn with_vectors(mut self, vectors: std::path::PathBuf) -> Self {
        self.vectors = Some(vectors);
        self
    }

    /// Point the two library tools at the library's own file: always a
    /// different file from this store, so nothing filed in one lane can be
    /// ranked against, crowded out by or listed beside anything in the other.
    pub fn with_library(mut self, library: PathBuf) -> Self {
        self.library = Some(Arc::new(library));
        self
    }

    /// Point the write gate's neighbourhood toll at a checkout: adding a
    /// fact to a target that already holds one whose own proof has gone
    /// false is then refused, naming what to settle (see
    /// `model::store::declare_in`). Without this the toll does not exist.
    pub fn with_root(mut self, root: PathBuf) -> Self {
        self.root = Some(Arc::new(root));
        self
    }

    /// Name the linked worktree this server was started in (see the
    /// `worktree` field).
    pub fn with_worktree(mut self, worktree: PathBuf) -> Self {
        self.worktree = Some(Arc::new(worktree));
        self
    }

    /// The stamp of one write call.
    pub(crate) fn stamp(&self, tool: &'static str, meta: Meta, raw: RawArgs) -> Stamp {
        Stamp { meta: meta.0, raw: raw.0, tool, session: self.session.session_id.clone() }
    }

    /// Name the session this server writes for (see the `session` field).
    pub fn with_session(mut self, session: serve::teeth::SessionCtx) -> Self {
        self.session = session;
        self
    }

    /// Put this server in replica DIVERT mode: `remember`, `revise` and
    /// `retract` are captured to `path` instead of written to the store.
    ///
    /// Only a replica ever does this. The authority's own server must never
    /// be given an inbox: it would then capture its own writes and wait
    /// forever for someone to drain them into itself.
    pub fn with_capture_inbox(mut self, path: PathBuf) -> Self {
        self.inbox = Some(Arc::new(path));
        self
    }

    /// In divert mode, capture `args` as a call to `tool` and return the
    /// reply the caller should see. `None` on the authority, where the write
    /// proceeds normally.
    ///
    /// `Ok` is the "queued" line. `Err` is a call that saved nothing - a
    /// read-only copy, an argument that cannot be serialized, an inbox that
    /// cannot be written - because the whole point of this path is that the
    /// thought is not lost, and a caller told "queued" for a line that never
    /// reached disk would have no reason to say it again.
    pub(crate) fn capture(&self, tool: &str, args: &impl Serialize) -> Option<Result<String, String>> {
        // A read-only copy has one writer, the main machine: every writing
        // tool (all of them pass through here first) answers with one plain
        // line instead of appending to the copy's log, which would fork the
        // chain a later pull cannot repair.
        if self.inbox.is_none() && self.is_read_only_copy() {
            return Some(Err(READ_ONLY_COPY_LINE.to_string()));
        }
        let path = self.inbox.as_ref()?;
        let value = match serde_json::to_value(args) {
            Ok(v) => v,
            Err(e) => {
                return Some(Err(format!(
                    "error: this connector queues writes for the main machine, and this one could \
                        not be serialized ({e}), so NOTHING was saved. Say it again in a session on \
                        the main machine."
                )))
            }
        };
        let op = InboxOp::new(tool, value);
        let capture_id = op.capture_id.clone();
        match inbox::append(path, &op) {
            Ok(()) => Some(Ok(format!(
                "queued for the main machine ({tool}, capture {capture_id}). This connector is a \
                    replica: it never writes to the log directly, so the item does not exist here yet \
                    and will not turn up in lookup here. It is applied on the next drain, and the \
                    write gate runs there - a refusal shows up in that drain's report, not here."
            ))),
            Err(e) => Some(Err(format!(
                "error: the write could NOT be queued ({e}), so nothing was saved anywhere. Do not \
                    assume it landed."
            ))),
        }
    }

    /// Whether the memory this server serves is a read-only copy of another
    /// machine's (the copy marker sits beside it, or `THOR_COPY=1`).
    pub(crate) fn is_read_only_copy(&self) -> bool {
        let path = self.store.lock().unwrap_or_else(|p| p.into_inner()).path();
        path.is_some_and(|db| thor_core::copy_mode::is_copy(&db))
    }

    /// Run a sync store closure off the async runtime so a slow store call
    /// never blocks the transport. A refusal is prose with the reason and the
    /// fix, never a swallowed failure and never a bare boolean (see
    /// `off_runtime` for how a failure reaches the client).
    pub(crate) fn blocking<F>(&self, f: F) -> impl std::future::Future<Output = String>
    where
        F: FnOnce(&mut EventStore) -> Result<String, String> + Send + 'static,
    {
        let store = self.store.clone();
        off_runtime(move || {
            let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut s)
        })
    }

    /// Every tool this server serves: the routers of the tool files, joined.
    pub(crate) fn tool_router() -> ToolRouter<Self> {
        Self::declare_tools()
            + Self::standing_tools()
            + Self::mark_tools()
            + Self::read_tools()
            + Self::library_tools()
            + Self::code_tools()
    }
}
