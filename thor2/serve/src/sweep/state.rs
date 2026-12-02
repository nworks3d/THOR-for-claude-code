use super::*;

pub const STATE_FILE: &str = "sweep-state.json";
pub(crate) const STATE_VERSION: u32 = 1;
/// A full run again after this long, whatever else did not change.
pub(crate) const FULL_EVERY_SECS: i64 = 7 * 86_400;
/// A call counts as made "after the rule stood" this long after the rule last
/// changed - the change and the calls around it are not evidence.
pub const GRACE_SECS: i64 = 3_600;
/// The latest occurrences of one call that are kept.
pub(crate) const OCC_KEPT: usize = 12;
/// The examples a rule's line shows.
pub const EXAMPLES_SHOWN: usize = 3;
/// A call as an example, cut.
pub(crate) const CALL_EXCERPT: usize = 140;
/// A reply as an example, cut.
pub(crate) const REPLY_EXCERPT: usize = 160;
/// The most calls the write gate's note tries a rule on (the newest ones).
pub(crate) const NOTE_CANDIDATES_MAX: usize = 25_000;
/// The most rules the doctor line and the start note name.
pub const NAMED_MAX: usize = 6;

pub fn state_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, STATE_FILE)
}

/// FNV-1a, 64 bit, as 16 hex digits: stable across builds and platforms.
pub fn fnv(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

// ----------------------------------------------------------------- the rules

/// Whether `item` is a rule whose check can refuse a call: the sweep tries
/// exactly these. A superset of what `doctor` counts as a rule with teeth - it
/// also tries a `contains` check, which refuses a write that removes the
/// line it requires.
pub fn can_refuse(item: &Item) -> bool {
    item.kind.can_fire()
        && matches!(
            item.check,
            Some(Check::Absent { .. })
                | Some(Check::AbsentAll { .. })
                | Some(Check::Forbidden { .. })
                | Some(Check::Requires { .. })
                | Some(Check::Contains { .. })
        )
}

/// What a rule is, for "did it change since it was swept": its kind, text,
/// bindings, check, scope, severity and tags.
pub fn fingerprint(item: &Item) -> String {
    let parts = serde_json::json!([item.kind, item.text, item.bindings, item.check, item.project, item.severity, item.tags]);
    fnv(&parts.to_string())
}

pub(crate) fn is_owner_approval(item: &Item) -> bool {
    item.tags.iter().any(|t| t == model::store::OWNER_APPROVAL_TAG)
}

/// A necessary condition for a rule to refuse a call: some alternative of the
/// result has every one of its words in the call's lowercased text (the tool
/// name and the input). `None`: the rule can reach any call, so no row is left
/// out. Only a rule bound to commands alone is narrowed: a call that never
/// names the command's words is not reached by it.
pub fn needles(item: &Item) -> Option<Vec<Vec<String>>> {
    let mut alternatives: Vec<Vec<String>> = Vec::new();
    for binding in &item.bindings {
        let Binding::Target { kind: TargetKind::Command, value } = binding else { return None };
        let words: Vec<String> = value
            .split_whitespace()
            .filter_map(|w| {
                let token: String = w
                    .to_lowercase()
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
                    .max_by_key(|piece| piece.len())
                    .unwrap_or_default()
                    .trim_matches(['.', '-'])
                    .to_string();
                (!token.is_empty()).then_some(token)
            })
            .collect();
        if words.is_empty() {
            return None;
        }
        alternatives.push(words);
    }
    (!alternatives.is_empty()).then_some(alternatives)
}

pub(crate) fn reached_by_needles(needles: &[Vec<String>], haystack_lower: &str) -> bool {
    needles.iter().any(|words| words.iter().all(|w| haystack_lower.contains(w.as_str())))
}

// --------------------------------------------------------------------- state

/// One time a distinct call was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Occ {
    /// The last 8 characters of the tool call's id.
    pub id: String,
    pub t: i64,
    pub s: String,
    /// The rules THOR's hook refused it under at the time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub r: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// The build that recorded it (`CallRow::b`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub b: String,
}

/// A distinct call (tool, folder, input) that some rule would refuse now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub tool: String,
    /// The call as an example shows it.
    pub call: String,
    /// Every rule that would refuse it.
    pub rules: Vec<String>,
    /// How many times it was made.
    pub n: u32,
    /// The latest occurrences, oldest first.
    pub occ: Vec<Occ>,
    /// The pass over the corpus (`CallState::scan`) that judged it.
    #[serde(default)]
    pub g: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// Rules to replay over the rows before `done_id`, with the fingerprint
    /// each had when this was queued.
    pub rules: BTreeMap<String, String>,
    /// The id of the last row the replay got through.
    pub after: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CallState {
    /// The id of the last corpus call the main pass replayed.
    pub done_id: Option<String>,
    /// How many calls the corpus holds.
    pub rows: u64,
    /// Calls with a cut input, which are not replayed.
    pub cut_rows: u64,
    /// The fingerprint each refusing rule was last swept as.
    pub fps: BTreeMap<String, String>,
    pub pending: Option<Pending>,
    /// Which pass over the whole corpus this is; a hit judged in an earlier one
    /// is judged again when its call comes up (`Hit::g`).
    #[serde(default)]
    pub scan: u32,
    /// Sessions in which a hook was alive (it refused or attached something).
    pub active: BTreeSet<String>,
    pub hits: BTreeMap<String, Hit>,
}

/// A reply that some answer-rulebook entry fires on now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyHit {
    pub t: i64,
    pub s: String,
    pub excerpt: String,
    /// Entry id -> "block" or "warn".
    pub fired: BTreeMap<String, String>,
    /// The entries whose reminder the guard said at the time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said_then: Vec<String>,
    /// The guard neither held nor warned when this build delivered the reply.
    #[serde(default)]
    pub delivered_clean: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyState {
    pub rows: u64,
    pub cut_rows: u64,
    /// The fingerprint each entry was last swept as, and since when.
    pub fps: BTreeMap<String, String>,
    pub since: BTreeMap<String, i64>,
    /// The replies already tried, by key.
    pub seen: BTreeSet<String>,
    pub hits: BTreeMap<String, ReplyHit>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub v: u32,
    pub engine: String,
    pub full_at: i64,
    pub last_run: i64,
    pub pruned_at: i64,
    pub calls: CallState,
    pub replies: ReplyState,
}

pub fn load_state(db: &Path) -> State {
    std::fs::read_to_string(state_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn save_state(db: &Path, state: &State) {
    let path = state_path(db);
    if crate::store_dir::is_held(&path) {
        return;
    }
    if let Ok(text) = serde_json::to_string(state) {
        let _ = crate::store_dir::write(&path, text);
    }
}

// --------------------------------------------------------------- the judge

/// Where a call ran, as the hook would have resolved it.
pub(crate) struct Place {
    project: Option<String>,
    root: Option<PathBuf>,
    cwd: Option<PathBuf>,
}

/// The hook's pipeline over one store, shared across many calls.
pub struct Judge<'a> {
    store: &'a EventStore,
    live: Live<'a>,
    projects: Vec<String>,
    places: HashMap<String, Place>,
}

pub(crate) fn norm(s: &str) -> String {
    s.to_lowercase().replace(['_', ' ', '.'], "-")
}

impl<'a> Judge<'a> {
    pub fn new(store: &'a EventStore) -> Self {
        let live = Live::for_replay(store);
        let mut projects: Vec<String> = live.items().iter().filter_map(|li| li.item.project.clone()).collect();
        projects.sort();
        projects.dedup();
        Judge { store, live, projects, places: HashMap::new() }
    }

    fn place(&mut self, row: &CallRow) -> &Place {
        let key = format!("{}\u{1}{}\u{1}{}", row.cwd, row.p.as_deref().unwrap_or_default(), row.d.as_deref().unwrap_or_default());
        if !self.places.contains_key(&key) {
            let cwd = (!row.cwd.is_empty()).then(|| PathBuf::from(&row.cwd));
            let existing = cwd.as_deref().and_then(corpus::nearest_existing);
            let folder_project = existing.as_deref().and_then(crate::project::resolve_project);
            let mut session_project = folder_project.clone().or_else(|| row.p.clone());
            if session_project.is_none() {
                let dir = norm(row.d.as_deref().unwrap_or_default());
                let mut best: Option<&String> = None;
                for p in &self.projects {
                    if dir.contains(&format!("dev-{}", norm(p))) && best.is_none_or(|b| p.len() > b.len()) {
                        best = Some(p);
                    }
                }
                session_project = best.cloned();
            }
            let root = crate::project::guard_root(self.store, existing.as_deref(), folder_project.as_deref(), session_project.as_deref());
            self.places.insert(key.clone(), Place { project: session_project, root, cwd: existing });
        }
        &self.places[&key]
    }

    /// The rules the hook would refuse `row` under, as the store stands. The
    /// owner has said nothing (a rule that needs his go refuses).
    pub fn refusing_rules(&mut self, row: &CallRow) -> Vec<String> {
        let owner_said_nothing: &dyn Fn() -> Result<Vec<String>, String> = &|| Ok(Vec::new());
        let (project, root, cwd) = {
            let place = self.place(row);
            (place.project.clone(), place.root.clone(), place.cwd.clone())
        };
        let input = (!row.input.is_null()).then_some(&row.input);
        let judged = guard_verdict::pre_tool_in(
            &self.live,
            &row.tool,
            input,
            project.as_deref(),
            root.as_deref(),
            cwd.as_deref(),
            Some(owner_said_nothing),
        );
        let Some(verdict) = judged.verdict else { return Vec::new() };
        let mut rules: Vec<String> = crate::absent_guard::rule_ids_of(&verdict.reason).into_iter().map(str::to_string).collect();
        if rules.is_empty() {
            rules.extend(verdict.rule_id);
        }
        rules
    }
}
