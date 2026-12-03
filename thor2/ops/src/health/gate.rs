use super::*;

/// THOR's own records that share the gate's `gate_stood_aside` kind without
/// being a stand-aside: the attester's verification of every write and every
/// refusal at each Stop, the evaluation validator's record of a filing, and
/// the A4 cutoff record written by `retest`. None of them is the gate holding
/// off, so `gate_line` never counts one as a stand-aside.
pub(crate) const RECORDS_NOT_STAND_ASIDES: &[&str] = &[model::store::ATTESTER_ACTOR, model::store::EVAL_VALIDATOR_ACTOR, "retest"];

/// How often the gate actually did its job, read straight out of the log.
///
/// Everything else in this report counts what the store CONTAINS; this is the only line that
/// counts what the gate DID. Two counts sit side by side on purpose: a refusal is visible to
/// whoever it refused, a stand-aside is visible to nobody, so a gate that stood down too
/// easily would otherwise go unnoticed.
///
/// Reads history, so the numbers are lifetime totals for this store, not for
/// this session. That is the useful frame: "this memory has refused 40
/// writes" is the sentence that says whether 2.0 works.
pub fn gate_line(db: &Path) -> String {
    let mut text = gate_counts(db);
    text.push_str(&delivery_write_failures_line(db));
    text
}

/// What is missing from the log because a delivery record could not be written: a newline and a line
/// when any failed (or the counter cannot be read), nothing otherwise.
fn delivery_write_failures_line(db: &Path) -> String {
    match serve::deliver::write_failures(db) {
        Ok(failures) if failures.count == 0 => String::new(),
        Ok(failures) => format!(
            "\ndelivery records: {} could not be written to the log (the last at unix time {}) - the counts above miss them",
            failures.count, failures.last_unix
        ),
        Err(why) => format!("\ndelivery records: could not be checked, the failure counter could not be read ({why})"),
    }
}

fn gate_counts(db: &Path) -> String {
    let Ok(store) = open_store(db) else {
        return "gate: store unreadable, not checked".to_string();
    };
    let Ok(events) = all_events(&store, db) else {
        return "gate: log unreadable, not checked".to_string();
    };
    let mut refused = 0usize;
    let mut stood_aside = 0usize;
    let mut rules: std::collections::BTreeMap<String, usize> = Default::default();
    let mut sessions: std::collections::BTreeMap<String, usize> = Default::default();
    let mut actors: std::collections::BTreeMap<String, usize> = Default::default();
    // Rules broken during a turn by a script and left broken after THOR asked
    // twice to undo it (`serve::turn_violation`): the owner's call.
    let mut left_standing: std::collections::BTreeMap<String, usize> = Default::default();
    for event in events.iter() {
        match event.kind {
            thor_core::event_store::EventKind::GateRefused => {
                refused += 1;
                *rules.entry(event.entity_id.clone()).or_default() += 1;
                *sessions.entry(event.session_id.clone()).or_default() += 1;
                *actors.entry(event.actor.clone()).or_default() += 1;
            }
            thor_core::event_store::EventKind::GateStoodAside if !RECORDS_NOT_STAND_ASIDES.contains(&event.actor.as_str()) => {
                stood_aside += 1;
                if let Some(rule) = event.entity_id.strip_prefix("turn-violation:") {
                    *left_standing.entry(rule.to_string()).or_default() += 1;
                }
            }
            _ => {}
        }
    }
    if refused == 0 && stood_aside == 0 {
        return "gate: has never refused a write, and has never stood aside from one".to_string();
    }
    // WHICH rules, not just how many: a probe fired against the real store writes a refusal
    // that counts the same as a real one, and a total cannot be un-mixed afterwards. The ids
    // can - a throwaway probe id is obvious on sight, and a rule that has really stopped
    // something deserves to be named anyway.
    let mut named: Vec<(String, usize)> = rules.into_iter().collect();
    named.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    // And HOW CONCENTRATED, because that is the shape a probe run has: a
    // dozen refusals in one sitting is somebody testing the gate, a dozen
    // spread over a dozen sessions is the gate doing its job. Nothing marks a
    // write as a probe, so this does not decide it - it shows the reader the
    // one thing that tells the two apart.
    let busiest = sessions.values().copied().max().unwrap_or(0);
    let mut out = vec![format!(
        "gate: {refused} refusals by {} distinct rules across {} session(s), the busiest of them accounting for {busiest} - a burst inside one session is what a probe run looks like, not what protection looks like. {stood_aside} stand-asides, lifetime (a stand-aside is the stale-rule nudge holding off for the rest of a session; no prohibition stands aside, so stand-asides in this total are only these nudges)",
        named.len(),
        sessions.len()
    )];
    // WHO tried the write, and shown only when that is more than one answer.
    // A refusal written by "hook" is a tool call the guard actually stopped; one written by a
    // CLI is somebody testing the gate against the real store, which inflates this line (probe
    // against a throwaway store instead). With one actor the list would say nothing, so it
    // appears with the second.
    if actors.len() > 1 {
        for (actor, count) in &actors {
            out.push(format!("  written by: {actor} ({count}x)"));
        }
    }
    for (id, count) in named.iter().take(NAMES_AT_MOST) {
        out.push(format!("  refused by: {id} ({count}x)"));
    }
    if named.len() > NAMES_AT_MOST {
        out.push(format!("  refused by: and {} more rule(s), not named here", named.len() - NAMES_AT_MOST));
    }
    for (rule, count) in left_standing.iter().take(NAMES_AT_MOST) {
        out.push(format!("  broken by a script and left broken after two holds: {rule} ({count}x) - the owner decides"));
    }
    out.join("\n")
}

/// How far back the refusal outcomes line looks for real refusals.
pub(crate) const REFUSAL_OUTCOMES_DAYS: i64 = 30;

/// FALSE BLOCKS AS A NUMBER, from the log alone (`model::refusal_outcome`):
/// every real refusal
/// against the check in force when it happened, so a rule weakened since
/// still counts) in the last `REFUSAL_OUTCOMES_DAYS` days, and how many were
/// followed within `OUTCOME_WINDOW_DAYS` by a weakening or retract of the
/// refusing rule. A proxy, never a verdict: it feeds no ranking and no gate,
/// and a noise mark is listed but never counted (the refused agent can write
/// one). An event carries no time of its own, so a write is dated by the
/// newest served, refused or verified event before it. Silent with no
/// refusals; `full` lists each probable false block.
pub fn refusal_outcomes_line(db: &Path, full: bool) -> Vec<String> {
    refusal_outcomes_at(db, full, serve::time::now_unix())
}

pub(crate) fn refusal_outcomes_at(db: &Path, full: bool, now: i64) -> Vec<String> {
    use model::refusal_outcome::{fates, rate_words, Fate, OUTCOME_WINDOW_DAYS};
    use thor_core::event_store::EventKind;
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("refusal outcomes", &why)],
    };
    // Every refusal below asks the log about its session; one pass, not one per refusal.
    store.cache_session_reads();
    let events = match all_events(&store, db) {
        Ok(events) => events,
        Err(why) => return vec![not_checked("refusal outcomes", &why)],
    };
    let refused: std::collections::BTreeSet<&str> = events
        .iter()
        .filter(|e| e.kind == EventKind::GateRefused && e.actor == model::store::ASSISTANT_DELIVERY_ACTOR)
        .map(|e| e.entity_id.as_str())
        .collect();
    if refused.is_empty() {
        return Vec::new();
    }
    let mut at: std::collections::HashMap<i64, i64> = Default::default();
    let mut last: Option<i64> = None;
    for e in events.iter() {
        if matches!(e.kind, EventKind::ItemServed | EventKind::GateRefused | EventKind::GateStoodAside) {
            let body = serde_json::from_str::<serde_json::Value>(&e.body).unwrap_or(serde_json::Value::Null);
            let when = body.get("served_at").or_else(|| body.get("at")).and_then(|v| v.as_str());
            last = when.and_then(serve::time::unix_from_iso8601).or(last);
        }
        if let (Some(t), true) = (last, refused.contains(e.entity_id.as_str())) {
            at.insert(e.seq, t);
        }
    }
    let horizon = now - REFUSAL_OUTCOMES_DAYS * 86_400;
    let window = OUTCOME_WINDOW_DAYS * 86_400;
    let mut all = Vec::new();
    // Folding the live set to name the known projects is the slow part of
    // asking a command rule's refusals; do it once, and only if one is asked.
    let projects = std::cell::OnceCell::new();
    let known = || projects.get_or_init(|| serve::teeth::known_projects(&store)).clone();
    let mut unreadable = 0usize;
    for id in refused {
        let Ok(own) = store.get_events_by_entity(id) else {
            unreadable += 1;
            continue;
        };
        let verdicts = model::store::recorded_refusal_verdicts(&own);
        let is_real = |e: &thor_core::event_store::Event, item: &model::item::Item, since: i64| {
            at.get(&e.seq).is_none_or(|t| *t >= horizon)
                && serve::attest::is_field_refusal_known(&store, e, id, item, since, &verdicts, &known)
        };
        let follows = |refusal: &thor_core::event_store::Event, later: &thor_core::event_store::Event| {
            match (at.get(&refusal.seq), at.get(&later.seq)) {
                (Some(then), Some(after)) => after - then <= window,
                _ => true,
            }
        };
        all.extend(fates(id, &own, &is_real, &follows).into_iter().map(|f| {
            // The call that was refused, as the log kept it (redacted when
            // it was written) - what tells a wrong refusal from a right one.
            let call = own.iter().find(|e| e.seq == f.refusal_seq).and_then(model::store::refused_call_excerpt);
            (at.get(&f.refusal_seq).copied(), f, call)
        }));
    }
    let unreadable_line = (unreadable > 0)
        .then(|| format!("refusal outcomes: the history of {unreadable} refused rule(s) could not be read, so their refusals are not counted below"));
    if all.is_empty() {
        return unreadable_line.into_iter().collect();
    }
    let mut probable: Vec<_> = all.iter().filter(|(_, f, _)| f.probable_false_block()).map(|(_, f, call)| (f, call)).collect();
    // The rules that refused the most calls first, so the few that are listed
    // are the worst ones (blocks of one rule together, ties in log order).
    let mut per_rule: std::collections::HashMap<&str, (usize, usize)> = Default::default();
    for (place, (f, _)) in probable.iter().enumerate() {
        per_rule.entry(f.rule.as_str()).or_insert((0, place)).0 += 1;
    }
    probable.sort_by_key(|(f, _)| {
        let (count, first) = per_rule.get(f.rule.as_str()).copied().unwrap_or((0, 0));
        (std::cmp::Reverse(count), first)
    });
    let noisy = all.iter().filter(|(_, f, _)| f.fate == Fate::MarkedNoise).count();
    let young = all.iter().filter(|(t, _, _)| t.is_some_and(|t| now - t < window)).count();
    let mut line = format!(
        "refusal outcomes: {} real refusal(s) in the last {REFUSAL_OUTCOMES_DAYS} days, {} followed by weakening or retract of the \
         refusing rule within {OUTCOME_WINDOW_DAYS} days (probable false blocks), {}. A proxy read from the log: a rule can change for \
         other reasons, and one rule's refusals are counted one by one.",
        all.len(),
        probable.len(),
        rate_words(probable.len(), all.len())
    );
    if noisy > 0 {
        line.push_str(&format!(" {noisy} more were marked noise afterwards and are not counted."));
    }
    if young > 0 {
        line.push_str(&format!(" {young} refusal(s) are younger than the window and may still be followed."));
    }
    // Each probable false block is named (the rule, the call it refused, what
    // followed); a long list stops at `FALSE_BLOCKS_LISTED` unless --full.
    let shown = if full { probable.len() } else { probable.len().min(model::store::FALSE_BLOCKS_LISTED) };
    if probable.len() > shown {
        line.push_str(" --full lists them all, the rules that refused the most calls first.");
    }
    let mut out = vec![line];
    out.extend(unreadable_line);
    for (f, call) in probable.iter().take(shown) {
        let how = match &f.fate {
            Fate::Weakened(labels) => format!("weakened ({labels})"),
            _ => "retracted".to_string(),
        };
        let call = call.as_ref().map_or("a call whose text the log did not keep".to_string(), |c| format!("'{c}'"));
        // A probable false block always has a recorded fate (weakened or retracted), so a
        // missing sequence number is only possible for a damaged record: say so, not "seq 0".
        let fate_at = f.fate_seq.map_or("an unrecorded log position".to_string(), |seq| format!("log seq {seq}"));
        out.push(format!(
            "  probable false block: '{}' refused {call} at log seq {}, then {how} at {fate_at}",
            f.rule, f.refusal_seq
        ));
    }
    if probable.len() > shown {
        out.push(format!("  probable false block: and {} more, not listed here", probable.len() - shown));
    }
    out
}

/// How long a doctor run spends on the false-block sweep: the replay of what
/// is new in the record of real calls, and of what a changed rule reaches. A
/// run that is not finished says so nowhere (it is silent at zero) and carries
/// on at the next one; `serve sweep` has no such short limit.
pub(crate) const DOCTOR_SWEEP_SECS: u64 = 8;

/// The false-block sweep (`serve::sweep`): the rules that would refuse real
/// calls of the last 30 days that ran fine, and the answer-rulebook entries
/// that would fire on real replies that went through. Silent at zero, so a
/// store with nothing to report has no line. The sweep is incremental: this
/// is a short, bounded pass of it.
pub fn false_block_sweep_lines(db: &Path) -> Vec<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("false-block sweep", &why)],
    };
    let report = serve::sweep::run(db, &store, &serve::sweep::Opts::new(std::time::Duration::from_secs(DOCTOR_SWEEP_SECS)));
    // The route probe is not part of doctor: its findings are too noisy for a
    // report that runs at every evaluation. `serve sweep` still prints it.
    serve::sweep::doctor_lines(&report)
}
