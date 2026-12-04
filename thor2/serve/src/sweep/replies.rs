use super::*;

/// How much of an entry's reminder must appear in the reason a reply was held for, to say the
/// guard said that reminder at the time: the start is enough, the rest may be cut or reworded.
const REMINDER_MATCH_CHARS: usize = 60;

/// One entry of the answer rulebook.
pub(crate) struct Entry {
    id: String,
    fp: String,
    single: String,
    reminder: String,
}

pub(crate) fn rulebook_entries(db: &Path) -> (Vec<Entry>, i64) {
    let path = crate::respond::default_rulebook_path(db);
    let mtime = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    let Some(parsed) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return (Vec::new(), mtime);
    };
    let entries = parsed
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|r| {
                    let id = r.get("id")?.as_str()?.to_string();
                    Some(Entry {
                        fp: fnv(&r.to_string()),
                        single: serde_json::to_string(&serde_json::json!([r])).ok()?,
                        reminder: r.get("reminder").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                        id,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (entries, mtime)
}

pub(crate) fn reply_key(row: &ReplyRow) -> String {
    fnv(&format!("{}\u{1}{}\u{1}{}\u{1}{}", row.t, row.s, row.reply.len(), row.reply.chars().take(120).collect::<String>()))
}

/// The lookups the hook gives the Response Guard, for a reply made in `cwd`.
pub(crate) struct Lookups {
    root: Option<PathBuf>,
    cwd: Option<PathBuf>,
    commits: std::cell::RefCell<HashMap<String, Option<HashSet<String>>>>,
}

impl Lookups {
    fn of(cwd: &str) -> Lookups {
        let cwd = (!cwd.is_empty()).then(|| PathBuf::from(cwd)).filter(|p| p.exists());
        let root = cwd.as_deref().and_then(|c| c.canonicalize().ok());
        Lookups { root, cwd, commits: Default::default() }
    }
}

pub(crate) fn judge_reply(single: &str, row: &ReplyRow, lookups: &Lookups) -> (Option<String>, Option<String>) {
    let line_exists = |cited: &str, line: u64| lookups.root.as_deref().is_some_and(|r| crate::evidence::cited_line_exists(r, cited, line));
    let real_commits = |candidates: &[String]| {
        let cwd = lookups.cwd.as_deref()?;
        let key = candidates.join(",");
        if let Some(known) = lookups.commits.borrow().get(&key) {
            return known.clone();
        }
        let found = crate::evidence::real_commits(cwd, candidates);
        lookups.commits.borrow_mut().insert(key, found.clone());
        found
    };
    let evidence = crate::respond::EvidenceLookup { line_exists: &line_exists, real_commits: &real_commits };
    let lookup = if lookups.root.is_some() { Some(&evidence) } else { None };
    let verdict = crate::respond::guard_verdict_in_turn(
        Some(single),
        &row.reply,
        &row.prompt,
        row.a && !row.o,
        lookup,
        &row.cmds,
    );
    (verdict.block_reason, verdict.warn_reason.or(verdict.next_prompt_reason))
}

pub(crate) fn sweep_replies(db: &Path, state: &mut ReplyState, deadline: Instant, now: i64, covered: &mut Covered) {
    let (entries, rulebook_mtime) = rulebook_entries(db);
    let replies = corpus::load_replies(db, now);
    state.rows = replies.len() as u64;
    state.cut_rows = replies.iter().filter(|r| r.cut).count() as u64;
    // Entries that changed (or are new) are tried over every reply; the rest
    // over the replies not tried yet.
    let first_run = state.fps.is_empty();
    let dirty: HashSet<String> = entries.iter().filter(|e| state.fps.get(&e.id) != Some(&e.fp)).map(|e| e.id.clone()).collect();
    for entry in &entries {
        if dirty.contains(&entry.id) {
            state.since.insert(entry.id.clone(), if first_run { rulebook_mtime } else { now });
        }
    }
    let live_ids: HashSet<&String> = entries.iter().map(|e| &e.id).collect();
    state.fps.retain(|id, _| live_ids.contains(id));
    state.since.retain(|id, _| live_ids.contains(id));
    for hit in state.hits.values_mut() {
        hit.fired.retain(|id, _| live_ids.contains(id) && !dirty.contains(id));
    }
    let mut keys_now: BTreeSet<String> = BTreeSet::new();
    let mut finished = true;
    let mut tried = 0u64;
    for row in &replies {
        let key = reply_key(row);
        keys_now.insert(key.clone());
        let fresh = !state.seen.contains(&key);
        if row.cut || (!fresh && dirty.is_empty()) {
            continue;
        }
        if tried.is_multiple_of(8) && Instant::now() >= deadline {
            finished = false;
            break;
        }
        tried += 1;
        let lookups = Lookups::of(&row.cwd);
        if fresh {
            // Tried again from the start: what an earlier pass said of this
            // reply is said again, or no longer.
            if let Some(hit) = state.hits.get_mut(&key) {
                hit.fired.clear();
                hit.said_then.clear();
            }
        }
        for entry in &entries {
            if !fresh && !dirty.contains(&entry.id) {
                continue;
            }
            let (block, warn) = judge_reply(&entry.single, row, &lookups);
            let how = match (block, warn) {
                (Some(_), _) => "block",
                (None, Some(_)) => "warn",
                _ => continue,
            };
            let hit = state.hits.entry(key.clone()).or_insert_with(|| ReplyHit {
                t: row.t,
                s: row.s.clone(),
                excerpt: excerpt(&row.reply, REPLY_EXCERPT),
                fired: BTreeMap::new(),
                said_then: Vec::new(),
                delivered_clean: !row.held && !row.warn && row.b == crate::BUILD_ID,
            });
            hit.fired.insert(entry.id.clone(), how.to_string());
            if !entry.reminder.is_empty() && row.why.contains(entry.reminder.chars().take(REMINDER_MATCH_CHARS).collect::<String>().as_str()) {
                hit.said_then.retain(|e| e != &entry.id);
                hit.said_then.push(entry.id.clone());
            }
        }
        state.seen.insert(key);
    }
    state.hits.retain(|_, h| !h.fired.is_empty());
    if finished {
        for entry in &entries {
            state.fps.insert(entry.id.clone(), entry.fp.clone());
        }
        state.seen.retain(|k| keys_now.contains(k));
    } else {
        // A changed entry is not done: its fingerprint stays as it was, so
        // the next run tries it again from the start.
        for entry in &entries {
            if !dirty.contains(&entry.id) {
                state.fps.insert(entry.id.clone(), entry.fp.clone());
            }
        }
    }
    covered.replies_replayed += tried;
    covered.complete &= finished;
}

/// The ids of the rules the LAST sweep flagged (would refuse real calls that
/// ran fine), from the state on disk - nothing is run. Empty when no sweep ever
/// ran. Read by the evaluation rhythm: a flagged rule is rot.
pub fn flagged_rule_ids(db: &Path, store: &EventStore) -> Vec<String> {
    build_report(store, &load_state(db)).flagged_rules().into_iter().map(|line| line.id.clone()).collect()
}
