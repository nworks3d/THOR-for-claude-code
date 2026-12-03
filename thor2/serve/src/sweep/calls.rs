use super::*;

/// Calls take this share of the budget; replies take what is left.
const CALLS_SHARE_OF_BUDGET: f64 = 0.75;
/// The corpus is pruned once a day.
const PRUNE_EVERY_SECS: i64 = 86_400;

/// Run the sweep: replay what is new (and what a changed rule reaches), until
/// `opts.budget` is spent, keep the state, and report. The state file is held under its lock for
/// the whole run, so two runs never replay and save over each other. A run that cannot take the
/// state (locked by another run, unreadable, not writable) reports the state as it was on disk
/// and says why in `Report::state_error`.
pub fn run(db: &Path, store: &EventStore, opts: &Opts) -> Report {
    let started = Instant::now();
    let mut report = match crate::store_dir::update_json(&state_path(db), |state: &mut State| run_on(db, store, opts, state, started)) {
        Ok(report) => report,
        Err(e) => {
            let mut report = build_report(store, &load_state(db));
            report.state_error = Some(e.to_string());
            report
        }
    };
    report.took_ms = started.elapsed().as_millis();
    report.recording_off = !crate::plan::recording_on(db);
    report
}

fn run_on(db: &Path, store: &EventStore, opts: &Opts, state: &mut State, started: Instant) -> Report {
    let deadline = started + opts.budget;
    if state.v != STATE_VERSION {
        *state = State { v: STATE_VERSION, engine: crate::BUILD_ID.to_string(), full_at: opts.now, ..State::default() };
    } else if state.engine != crate::BUILD_ID || opts.full || opts.now - state.full_at > FULL_EVERY_SECS {
        // Everything is tried again - the engine may decide differently, a
        // project may have been registered - but what the sweep found stays
        // in sight until the new pass replaces it, row by row.
        state.engine = crate::BUILD_ID.to_string();
        state.full_at = opts.now;
        state.calls.done_id = None;
        state.calls.pending = None;
        state.calls.fps.clear();
        state.calls.scan += 1;
        state.replies.seen.clear();
        state.replies.fps.clear();
    }
    if opts.now - state.pruned_at > PRUNE_EVERY_SECS {
        corpus::prune(db, opts.now);
        state.pruned_at = opts.now;
    }
    let mut covered = Covered { complete: true, ..Covered::default() };
    let calls_deadline = started + opts.budget.mul_f64(CALLS_SHARE_OF_BUDGET);
    let rules = match refusing_rules_of(store) {
        Ok(rules) => rules,
        Err(error) => {
            let mut report = build_report(store, state);
            report.state_error = Some(format!("the memory could not be read, so nothing was replayed ({error:#})"));
            return report;
        }
    };
    sweep_calls(db, store, &rules, &mut state.calls, calls_deadline.min(deadline), opts.now, &mut covered);
    sweep_replies(db, &mut state.replies, deadline, opts.now, &mut covered);
    state.last_run = opts.now;
    let mut report = build_report(store, state);
    report.covered = covered;
    report
}

/// The calls half of a run: the rules that changed are replayed over the rows
/// they can reach, then the rows written since the last run are replayed
/// against the whole store.
pub(crate) fn sweep_calls(
    db: &Path,
    store: &EventStore,
    rules: &BTreeMap<String, (String, bool)>,
    state: &mut CallState,
    deadline: Instant,
    now: i64,
    covered: &mut Covered,
) {
    // Rules that are gone: their hits are forgotten with them, and the rows
    // they hid behind are looked at again.
    let removed: BTreeSet<String> = state.fps.keys().filter(|id| !rules.contains_key(*id)).cloned().collect();
    let dirty: BTreeMap<String, String> = rules
        .iter()
        .filter(|(id, (fp, _))| state.fps.get(*id) != Some(fp))
        .map(|(id, (fp, _))| (id.clone(), fp.clone()))
        .collect();
    if state.done_id.is_none() {
        // Nothing was swept yet: the main pass tries every row against every
        // rule as it stands, so nothing is dirty.
        state.fps = rules.iter().map(|(id, (fp, _))| (id.clone(), fp.clone())).collect();
    } else if state.pending.is_none() && (!dirty.is_empty() || !removed.is_empty()) {
        let mut queued = dirty;
        for id in removed {
            queued.insert(id, String::new());
        }
        state.pending = Some(Pending { rules: queued, after: None });
    }
    if state.pending.is_some() && !replay_pending(db, store, rules, state, deadline, now, covered) {
        covered.complete = false;
        return;
    }
    main_pass(db, store, state, deadline, now, covered);
}

/// How many rows one round of the replay takes from the file.
pub(crate) const ROUND_ROWS: usize = 12_000;

/// The next rows of the corpus after the call `after` names, at most `limit`,
/// ending at (and including) the call `stop_at` names when one is given.
pub(crate) fn next_rows(
    db: &Path,
    now: i64,
    patches: &HashMap<String, CallRow>,
    after: Option<&str>,
    limit: usize,
    stop_at: Option<&str>,
) -> (Vec<CallRow>, corpus::Scanned) {
    let mut rows: Vec<CallRow> = Vec::new();
    let scanned = corpus::for_each_call_patched(db, now, patches, after, |row| {
        let last = stop_at == Some(row.id.as_str());
        rows.push(row);
        !last && rows.len() < limit
    });
    (rows, scanned)
}

/// What the hook would refuse each row under, as the store stands: `None` for
/// a row the time ran out before. One thread: measured on 156,000 real calls,
/// six threads finished no sooner than one - the time goes into reading the
/// files a write is judged against, which the machine does one at a time.
pub(crate) fn replay_rows(store: &EventStore, rows: &[CallRow], deadline: Instant) -> Vec<Option<Vec<String>>> {
    let mut out: Vec<Option<Vec<String>>> = vec![None; rows.len()];
    let mut judge = Judge::new(store);
    for (i, row) in rows.iter().enumerate() {
        if i % 16 == 0 && Instant::now() >= deadline {
            break;
        }
        out[i] = Some(judge.refusing_rules(row));
    }
    out
}

/// Replay the rows a changed or removed rule can reach, up to the last row the
/// main pass has done, replacing what the sweep knew of each. `true` when it
/// got to the end; `false` when the time ran out, with the place it got to kept
/// in `state.pending` for the next run.
pub(crate) fn replay_pending(
    db: &Path,
    store: &EventStore,
    rules: &BTreeMap<String, (String, bool)>,
    state: &mut CallState,
    deadline: Instant,
    now: i64,
    covered: &mut Covered,
) -> bool {
    let Some(pending) = state.pending.clone() else { return true };
    // A log that cannot be read replays nothing; the pending replay stays for the next run.
    let Ok(live) = crate::live::live_items(store) else { return false };
    let items: HashMap<String, Item> = live.into_iter().map(|li| (li.id, li.item)).collect();
    let needs: Vec<Option<Vec<Vec<String>>>> = pending.rules.keys().filter_map(|id| items.get(id)).map(needles).collect();
    // A rule with no way to narrow it can reach any row.
    let reach_all = needs.iter().any(Option::is_none);
    let alternatives: Vec<Vec<String>> = needs.into_iter().flatten().flatten().collect();
    let touched: BTreeSet<&String> = pending.rules.keys().collect();
    let mut replayed: HashMap<String, bool> = HashMap::new();
    let mut after = pending.after.clone();
    let stop_at = state.done_id.clone();
    let mut reached_end = false;
    let patches = corpus::load_patches(db);
    while !reached_end {
        let (rows, scanned) = next_rows(db, now, &patches, after.as_deref(), ROUND_ROWS, stop_at.as_deref());
        if !scanned.found {
            // The row it stopped at was cut away from the corpus: start again.
            if let Some(p) = state.pending.as_mut() {
                p.after = None;
            }
            return replay_pending(db, store, rules, state, deadline, now, covered);
        }
        if rows.is_empty() {
            break;
        }
        reached_end = stop_at.as_deref() == rows.last().map(|r| r.id.as_str());
        // The rows to judge: one per call, those a changed rule can reach.
        let mut wanted: Vec<usize> = Vec::new();
        let mut keys: Vec<String> = Vec::with_capacity(rows.len());
        let mut reached: Vec<bool> = Vec::with_capacity(rows.len());
        let mut queued: HashSet<String> = HashSet::new();
        for (i, row) in rows.iter().enumerate() {
            let key = call_key(row);
            let known = replayed.contains_key(&key) || state.hits.get(&key).is_some_and(|h| h.rules.iter().any(|r| touched.contains(r)));
            let is_reached = !row.cut
                && (reach_all
                    || known
                    || (!alternatives.is_empty() && reached_by_needles(&alternatives, &format!("{} {}", row.tool, row.input).to_lowercase())));
            if is_reached && !replayed.contains_key(&key) && queued.insert(key.clone()) {
                wanted.push(i);
            }
            keys.push(key);
            reached.push(is_reached);
        }
        let judged_rows: Vec<CallRow> = wanted.iter().map(|&i| rows[i].clone()).collect();
        let verdicts = replay_rows(store, &judged_rows, deadline);
        let mut by_row: HashMap<usize, Option<Vec<String>>> = wanted.iter().copied().zip(verdicts).collect();
        let mut finished_round = true;
        for (i, row) in rows.iter().enumerate() {
            let key = &keys[i];
            if reached[i] && !replayed.contains_key(key) {
                match by_row.remove(&i).flatten() {
                    // No time was left for this row: the run stops before it.
                    None => {
                        finished_round = false;
                        break;
                    }
                    Some(now_refused) => {
                        // The first sight of this call in this replay: what the
                        // sweep knew of it is replaced by what the store says now.
                        state.hits.remove(key);
                        if !now_refused.is_empty() {
                            state.hits.insert(
                                key.clone(),
                                Hit { tool: row.tool.clone(), call: call_excerpt(row), rules: now_refused.clone(), n: 0, occ: Vec::new(), g: state.scan },
                            );
                        }
                        replayed.insert(key.clone(), !now_refused.is_empty());
                    }
                }
            }
            if !row.r.is_empty() || row.h {
                state.active.insert(row.s.clone());
            }
            if reached[i] && replayed.get(key).copied().unwrap_or(false) {
                if let Some(hit) = state.hits.get_mut(key) {
                    add_occ(hit, occ_of(row));
                }
            }
            after = Some(row.id.clone());
        }
        covered.rules_replayed = covered.rules_replayed.max(pending.rules.len());
        if !finished_round || Instant::now() >= deadline {
            if let Some(p) = state.pending.as_mut() {
                p.after = after;
            }
            return false;
        }
    }
    for (id, fp) in &pending.rules {
        if rules.contains_key(id) {
            state.fps.insert(id.clone(), fp.clone());
        }
    }
    state.fps.retain(|id, _| rules.contains_key(id));
    state.pending = None;
    true
}

/// Replay the rows written since the last main pass against the whole store.
pub(crate) fn main_pass(db: &Path, store: &EventStore, state: &mut CallState, deadline: Instant, now: i64, covered: &mut Covered) {
    let mut finished = true;
    let mut tried = 0u64;
    let mut cut = 0u64;
    let patches = corpus::load_patches(db);
    loop {
        let after = state.done_id.clone();
        let (rows, scanned) = next_rows(db, now, &patches, after.as_deref(), ROUND_ROWS, None);
        if !scanned.found {
            // The row the last pass stopped at was cut away from the corpus;
            // every row that is left is new to it.
            state.done_id = None;
            continue;
        }
        if rows.is_empty() {
            break;
        }
        // The rows to judge: one per call, none the sweep already knows.
        let mut wanted: Vec<usize> = Vec::new();
        let mut keys: Vec<String> = Vec::with_capacity(rows.len());
        let mut queued: HashSet<String> = HashSet::new();
        for (i, row) in rows.iter().enumerate() {
            let key = call_key(row);
            // A call some earlier pass judged is judged again in a new one.
            let known = state.hits.get(&key).is_some_and(|h| h.g == state.scan);
            if !row.cut && !known && queued.insert(key.clone()) {
                wanted.push(i);
            }
            keys.push(key);
        }
        let judged_rows: Vec<CallRow> = wanted.iter().map(|&i| rows[i].clone()).collect();
        let verdicts = replay_rows(store, &judged_rows, deadline);
        let mut by_row: HashMap<usize, Option<Vec<String>>> = wanted.iter().copied().zip(verdicts).collect();
        let mut stopped = false;
        for (i, row) in rows.iter().enumerate() {
            let key = &keys[i];
            if wanted.binary_search(&i).is_ok() {
                match by_row.remove(&i).flatten() {
                    None => {
                        stopped = true;
                        break;
                    }
                    Some(refused) => {
                        // What the sweep knew of this call is replaced by
                        // what the store says now.
                        state.hits.remove(key);
                        if !refused.is_empty() {
                            state.hits.insert(
                                key.clone(),
                                Hit { tool: row.tool.clone(), call: call_excerpt(row), rules: refused, n: 0, occ: Vec::new(), g: state.scan },
                            );
                        }
                    }
                }
            }
            if !row.r.is_empty() || row.h {
                state.active.insert(row.s.clone());
            }
            if let Some(hit) = state.hits.get_mut(key) {
                add_occ(hit, occ_of(row));
            }
            if row.cut {
                cut += 1;
            }
            tried += 1;
            state.done_id = Some(row.id.clone());
        }
        if stopped || Instant::now() >= deadline {
            finished = false;
            break;
        }
    }
    state.rows = corpus::count_calls(db, now);
    state.cut_rows += cut;
    covered.calls_replayed += tried;
    covered.complete &= finished;
    // What is older than the window goes.
    let from = now - corpus::KEEP_DAYS * 86_400;
    state.hits.retain(|_, hit| {
        hit.occ.retain(|o| o.t >= from);
        !hit.occ.is_empty()
    });
}
