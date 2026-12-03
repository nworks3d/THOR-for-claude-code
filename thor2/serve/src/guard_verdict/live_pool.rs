use super::*;

/// The items of a pool as an owned list: moved out when nothing else holds the
/// pool (the hook's own call, which reads each pool afresh), copied when a
/// replay shares it.
pub(crate) fn owned(pool: std::rc::Rc<Vec<LiveItem>>) -> Vec<LiveItem> {
    std::rc::Rc::try_unwrap(pool).unwrap_or_else(|shared| (*shared).clone())
}

/// The checked rules as they were last read, with the state of the notes they were read from.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct KeptChecked {
    fingerprint: (i64, i64),
    items: Vec<model::item::Item>,
}

/// The two lists of places a candidate pool is read for (`live::candidates_for`).
pub(crate) type PoolKey = (Vec<String>, Vec<String>);

/// A candidate pool, shared between the calls of a replay.
pub(crate) type Pool = std::rc::Rc<Vec<LiveItem>>;

/// The store's live items for one decision, and the projects they are filed
/// under - each read from the store the first time it is asked, and never
/// again: the project scope of a call and its `requires` arm share one read
/// (one per hook call, or one for a whole replay of many calls).
pub struct Live<'a> {
    pub(crate) store: &'a EventStore,
    items: std::cell::OnceCell<Vec<LiveItem>>,
    /// The live items that carry a check (`Live::checked`).
    checked: std::cell::OnceCell<Vec<LiveItem>>,
    projects: std::cell::OnceCell<HashSet<String>>,
    /// Each known project's registered remotes, normalised, to the project.
    remote_owners: std::cell::OnceCell<HashMap<String, String>>,
    /// A replay of many calls against one store that does not change: each
    /// candidate pool (`live::candidates_for`) is read and parsed once, not
    /// once per call, and no staleness pool is copied out.
    replay: bool,
    /// A replay cache keyed by the two lists a pool is read for.
    pools: std::cell::RefCell<HashMap<PoolKey, Pool>>,
    always: std::cell::RefCell<HashMap<Option<String>, Pool>>,
    /// Why the store could not be read, once a read of it failed. A read that fails hands the
    /// arms an empty pool, and an empty pool must never pass for "no rules": `read_failure` is
    /// what turns it into a refusal (`judged_in`).
    failure: std::cell::RefCell<Option<String>>,
}

impl<'a> Live<'a> {
    pub fn of(store: &'a EventStore) -> Self {
        Live {
            store,
            items: std::cell::OnceCell::new(),
            checked: std::cell::OnceCell::new(),
            projects: std::cell::OnceCell::new(),
            remote_owners: std::cell::OnceCell::new(),
            replay: false,
            pools: Default::default(),
            always: Default::default(),
            failure: Default::default(),
        }
    }

    /// `read`'s items, or none and the reason noted when the store could not be read.
    fn kept_or_noted(&self, read: anyhow::Result<Vec<LiveItem>>) -> Vec<LiveItem> {
        read.unwrap_or_else(|error| {
            self.failure.borrow_mut().get_or_insert_with(|| format!("{error:#}"));
            Vec::new()
        })
    }

    /// Why the memory could not be read, when any read this decision made failed, or when the
    /// log's tip cannot be asked at all. `None`: every read worked.
    pub fn read_failure(&self) -> Option<String> {
        if let Err(error) = self.store.log_tip() {
            self.failure.borrow_mut().get_or_insert_with(|| format!("the memory log could not be read ({error})"));
        }
        self.failure.borrow().clone()
    }

    /// `of`, for a replay of many calls against a store that does not change
    /// while it runs (`sweep`). The decisions are the same; only the reading of
    /// the store is shared between calls.
    pub fn for_replay(store: &'a EventStore) -> Self {
        Live { replay: true, ..Live::of(store) }
    }

    pub(crate) fn keeps_pools(&self) -> bool {
        !self.replay
    }

    /// `live::candidates_for` for `input`, read once per pool. A pool depends on the kinds of
    /// place an input names, never on their values (`live::candidate_pool_key`), and a `Live`
    /// judges one store that does not change under it, so the same pool is never read twice.
    /// Without that, a hook call would read the pool again for EVERY file a command writes,
    /// milliseconds each on a large memory, so a command of hundreds of writes would take seconds.
    pub(crate) fn candidates(&self, input: &ServeInput) -> std::rc::Rc<Vec<LiveItem>> {
        let key = live::candidate_pool_key(input);
        if let Some(known) = self.pools.borrow().get(&key) {
            return known.clone();
        }
        let pool = std::rc::Rc::new(self.kept_or_noted(live::candidates_for(self.store, input)));
        self.pools.borrow_mut().insert(key, pool.clone());
        pool
    }

    /// The Always pool as `session_project` sees it (`in_session_project`).
    pub(crate) fn always_in(&self, session_project: Option<&str>) -> std::rc::Rc<Vec<LiveItem>> {
        let key = session_project.map(str::to_string);
        if self.replay {
            if let Some(known) = self.always.borrow().get(&key) {
                return known.clone();
            }
        }
        let pool = std::rc::Rc::new(in_session_project(self.kept_or_noted(live::always_candidates(self.store)), session_project));
        if self.replay {
            self.always.borrow_mut().insert(key, pool.clone());
        }
        pool
    }

    /// The known project whose registered working copy shares a remote with
    /// the repository that holds `dir`: a second clone of a project's repository
    /// in a folder of another name is still that project. Remotes are read from
    /// the git config files alone (`checkout::remote_urls`), spelled alike
    /// whatever the scheme, `.git` suffix or case (`checkout::normalise_remote`),
    /// and the registry is read once per `Live`. `None` when `dir` is no
    /// repository, has no remote, shares none, or anything is unreadable - the
    /// answer a repository of no known project already gets.
    pub fn project_of_remote(&self, dir: &Path) -> Option<String> {
        let owners = self.remote_owners.get_or_init(|| {
            let mut known: Vec<&String> = self.projects.get_or_init(|| self.known_projects()).iter().collect();
            known.sort();
            let mut owners = HashMap::new();
            for project in known {
                let Some((root, _)) = model::store::registered_root_raw(self.store, project) else { continue };
                for url in model::checkout::remote_urls(&root) {
                    if let Some(remote) = model::checkout::normalise_remote(&url) {
                        owners.entry(remote).or_insert_with(|| project.clone());
                    }
                }
            }
            owners
        });
        if owners.is_empty() {
            return None;
        }
        let top = model::checkout::git_root(dir)?;
        model::checkout::remote_urls(&top)
            .iter()
            .filter_map(|url| model::checkout::normalise_remote(url))
            .find_map(|remote| owners.get(&remote).cloned())
    }

    fn known_projects(&self) -> HashSet<String> {
        self.items().iter().filter_map(|li| li.item.project.clone()).collect()
    }

    /// Every live item of the store (`live::live_items`).
    pub fn items(&self) -> &[LiveItem] {
        self.items.get_or_init(|| self.kept_or_noted(live::live_items(self.store)))
    }

    /// The live items that can refuse a call at all: the ones that fire and carry a check. The
    /// two arms that walk "every" item (`tool_in`, `requires_in`) look at no other, so this is
    /// what they are handed.
    ///
    /// KEPT BETWEEN HOOK CALLS. Reading every live item costs a parse of the whole memory at
    /// every tool call (a large part of the time of a call with nothing to judge), for a list that only a few hundred items are on and that
    /// changes only when a note is created, revised, retracted or resolved. It is kept beside
    /// the memory under the fingerprint of its notes (`<memory file>.checked-rules.json`, one
    /// of the memory's own files, behind the same wall) and read again from the store only
    /// when that fingerprint has moved. A replay (`for_replay`), a store with no file of its
    /// own and a store whose projection is not current read the store; a run that
    /// must leave the folder as it is reads a kept list and writes none (`store_dir::write`).
    pub fn checked(&self) -> &[LiveItem] {
        self.checked.get_or_init(|| {
            let carries_a_check = |li: &LiveItem| li.item.kind.can_fire() && li.item.check.is_some();
            let from_store = || self.items().iter().filter(|li| carries_a_check(li)).cloned().collect::<Vec<_>>();
            let kept_at = match (self.replay, self.store.path()) {
                (false, Some(db)) => thor_core::sidecar::named_after(&db, ".checked-rules.json"),
                _ => return from_store(),
            };
            let Some(fingerprint) = self.store.kept_heads_fingerprint() else {
                return from_store();
            };
            let kept: Option<KeptChecked> = std::fs::read_to_string(&kept_at).ok().and_then(|text| serde_json::from_str(&text).ok());
            if let Some(kept) = kept.filter(|k| k.fingerprint == fingerprint) {
                return kept.items.into_iter().map(|item| LiveItem { id: item.id.clone(), item }).collect();
            }
            let items = from_store();
            let keep = KeptChecked { fingerprint, items: items.iter().map(|li| li.item.clone()).collect() };
            if let Ok(text) = serde_json::to_string(&keep) {
                let _ = crate::store_dir::write(&kept_at, text);
            }
            items
        })
    }

    /// Whether a live item of the store is filed under `project` - a project
    /// this memory knows (a project record written by install counts, being
    /// one).
    pub fn knows_project(&self, project: &str) -> bool {
        self.projects.get_or_init(|| self.known_projects()).contains(project)
    }
}
