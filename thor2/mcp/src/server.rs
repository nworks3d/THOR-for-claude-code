use super::*;

#[derive(Clone)]
pub struct ThorMcpServer {
    pub(crate) store: Arc<Mutex<EventStore>>,
    pub(crate) code: Option<CodeIndexPaths>,
    /// Where this store's vector sidecar lives, so `lookup` can search on
    /// meaning and not only on the letter. `None` for a store with no file of
    /// its own (every in-memory test store), and then `lookup` is literal -
    /// which is what those tests are asserting about anyway.
    pub(crate) vectors: Option<std::path::PathBuf>,
    /// A loaded embedder, reused across `lookup` calls instead of reloaded
    /// from disk on every one of them.
    ///
    /// Why: (GAP 1, found auditing this server,
    /// `serve::lookup::search_best_effort` loads the ONNX model
    /// from disk on every call (roughly a second, see `serve::embed::
    /// Embedder`'s own doc comment). That is fine for the CLI, which makes
    /// one call and exits, but this server is long-lived: every `lookup`
    /// call was paying the full load cost instead of paying it once for the
    /// life of the process. `None` until the first `lookup` that reaches the
    /// semantic path loads it; every later call reuses what is already here
    /// (see `serve::lookup::search_best_effort_cached`, the function this
    /// cache is threaded through).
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
    /// THE SECOND LANE, in its own file. Everyday knowledge - recipes, books
    /// read, a training log - lives here and nowhere near the event store, so
    /// it can never take one of the four slots, never crowd a standing rule,
    /// and never turn up in the same list as a project. `None` means the two
    /// library tools say plainly that no library is configured; they never
    /// answer empty, which would read as "you have nothing filed".
    pub(crate) library: Option<Arc<PathBuf>>,
    /// The long library entries this server has already asked about, so the
    /// question is asked BEFORE the answer counts.
    ///
    /// MEASURED the night this was added: documenting the escape hatch in the
    /// tool schema meant the cheapest model filled it in on its FIRST attempt
    /// and never saw the refusal at all - its reason enumerated four things
    /// while claiming to name one, and the pile went straight in. A door you
    /// can walk through without stopping is not a door. So the first long
    /// entry is always refused, and only a caller that comes back after
    /// reading that refusal can answer it.
    ///
    /// In memory on purpose: a restart costs one extra refusal, which is the
    /// cheapest possible failure mode, and nothing about this belongs in the
    /// log forever.
    pub(crate) asked_piles: Arc<Mutex<std::collections::HashSet<u64>>>,
    /// The verdict `mark` itself most recently wrote for each item id, this
    /// process only.
    ///
    /// Why: Every `item_marked_useful`/`item_marked_noise`
    /// event would be stamped with one shared session name ("mcp"), and a
    /// server with no session hint still is, so the STORE cannot
    /// always tell one Claude Code session's verdict from the next session's.
    /// This server process can:
    /// one process lives exactly as long as one session (stdio, one client).
    /// Measured: a verdict replayed from a stale debt list repeated an
    /// identical noise verdict already given earlier in the same session, and
    /// the item was retired by an accident of bookkeeping rather than a
    /// second, independent judgement - two noise marks retire an item from
    /// every injection surface, and the first one had already fired.
    ///
    /// In memory on purpose, same as `asked_piles` above: never persisted,
    /// never read by anything but `mark` itself, and a restart simply forgets
    /// it, which is the right amount of memory for "did THIS conversation
    /// already say this".
    pub(crate) mark_history: Arc<Mutex<std::collections::HashMap<String, MarkRecord>>>,
    /// The real calls in the log (`serve::legit::Corpus`) every trial reads:
    /// loaded on the first write that runs one, then refreshed from the last
    /// seq it read (inside `serve::teeth::trial_for_write`) - never reloaded
    /// whole for each write.
    pub(crate) corpus: Arc<Mutex<Option<serve::legit::Corpus>>>,
    /// The session this server writes for (K20, K8(c)): its own checkout and
    /// project, from the folder it was started in, and its Claude Code
    /// session id. Only the stdio server a session starts has one
    /// (`with_session`); a drain replaying a replica's queue and every
    /// in-process test run with none, so no write there is judged as if it
    /// came from inside a project.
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
        Self {
            store: Arc::new(Mutex::new(store)),
            code: Some(code),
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

    /// Point `lookup` at this store's vector sidecar.
    ///
    /// The defect this exists to close, found on the owner's first real day
    /// His own benchmark for the whole tool is "ask me about
    /// the BBQ recipes in my memory during a coding session". Asked through
    /// the agent for "bbq recept" it answered NOTHING, while the identical
    /// question on the command line answered fine. Two doors onto surface 4
    /// had drifted apart - the CLI called `search_best_effort` (letter AND
    /// meaning), this server called `search` (letter only), so a two-word
    /// question found nothing because no item contains that exact string.
    /// The agent is the door he actually uses.
    pub fn with_vectors(mut self, vectors: std::path::PathBuf) -> Self {
        self.vectors = Some(vectors);
        self
    }

    /// Point the two library tools at the library's own file.
    ///
    /// A DIFFERENT FILE, ALWAYS, and never this store's. The everyday lane and
    /// the code lane share no table, no index and no address space, so nothing
    /// filed in one can ever be ranked against, crowded out by, or listed
    /// beside anything in the other.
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
    /// A capture that cannot be written is reported as a FAILED write, not a
    /// queued one. The whole point of this path is that the thought is not
    /// lost, and a caller told "queued" for a line that never reached disk
    /// would have no reason to say it again.
    pub(crate) fn capture(&self, tool: &str, args: &impl Serialize) -> Option<String> {
        // A read-only copy has one writer, the main machine: every writing
        // tool (all of them pass through here first) answers with one plain
        // line instead of appending to the copy's log, which would fork the
        // chain a later pull cannot repair.
        if self.inbox.is_none() && self.is_read_only_copy() {
            return Some(READ_ONLY_COPY_LINE.to_string());
        }
        let path = self.inbox.as_ref()?;
        let value = match serde_json::to_value(args) {
            Ok(v) => v,
            Err(e) => {
                return Some(format!(
                    "error: this connector queues writes for the main machine, and this one could \
                     not be serialized ({e}), so NOTHING was saved. Say it again in a session on \
                     the main machine."
                ))
            }
        };
        let op = InboxOp::new(tool, value);
        let capture_id = op.capture_id.clone();
        match inbox::append(path, &op) {
            Ok(()) => Some(format!(
                "queued for the main machine ({tool}, capture {capture_id}). This connector is a \
                 replica: it never writes to the log directly, so the item does not exist here yet \
                 and will not turn up in lookup here. It is applied on the next drain, and the \
                 write gate runs there - a refusal shows up in that drain's report, not here."
            )),
            Err(e) => Some(format!(
                "error: the write could NOT be queued ({e}), so nothing was saved anywhere. Do not \
                 assume it landed."
            )),
        }
    }

    /// Whether the memory this server serves is a read-only copy of another
    /// machine's (the copy marker sits beside it, or `THOR_COPY=1`).
    pub(crate) fn is_read_only_copy(&self) -> bool {
        let path = self.store.lock().unwrap_or_else(|p| p.into_inner()).path();
        path.is_some_and(|db| thor_core::copy_mode::is_copy(&db))
    }

    /// Run a sync store closure off the async runtime so a slow store call
    /// never blocks the transport. `Ok`/`Err` both become the tool's plain
    /// text reply - a refusal is prose with the reason and the fix, never a
    /// swallowed failure and never a bare boolean.
    pub(crate) fn blocking<F>(&self, f: F) -> impl std::future::Future<Output = String>
    where
        F: FnOnce(&mut EventStore) -> Result<String, String> + Send + 'static,
    {
        let store = self.store.clone();
        async move {
            match tokio::task::spawn_blocking(move || {
                let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
                f(&mut s)
            })
            .await
            {
                Ok(Ok(text)) => text,
                // The call failed: the text says why, and the client is told it failed
                // (`CALL_FAILED`), whatever word the text opens with.
                Ok(Err(text)) => {
                    let _ = CALL_FAILED.try_with(|failed| failed.set(true));
                    text
                }
                Err(join_err) => format!(
                    "error: an internal task failed ({join_err}); check with get or status before \
                     retrying any write - do not assume it landed, and do not assume it did not"
                ),
            }
        }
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
