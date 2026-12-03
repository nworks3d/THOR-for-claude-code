use super::*;

pub(crate) fn build_report(store: &EventStore, state: &State) -> Report {
    let (live, unreadable) = match crate::live::live_items(store) {
        Ok(live) => (live, None),
        Err(error) => (Vec::new(), Some(format!("the memory could not be read, so no rule is named ({error:#})"))),
    };
    let rules: HashMap<String, Item> = live.into_iter().map(|li| (li.id, li.item)).collect();
    let mut per_rule: BTreeMap<String, Vec<&Hit>> = BTreeMap::new();
    for hit in state.calls.hits.values() {
        for rule in &hit.rules {
            if rules.contains_key(rule) {
                per_rule.entry(rule.clone()).or_default().push(hit);
            }
        }
    }
    let mut calls: Vec<RuleLine> = Vec::new();
    for (id, hits) in per_rule {
        let item = &rules[&id];
        // A RULE THAT CHANGED SINCE IT WAS SWEPT IS NOT JUDGED ON WHAT IT WAS. The hits on file
        // are those of the rule as the sweep read it. Once a session narrows it, they would keep
        // flagging the rule (and keep its project on the daily check) until some later sweep
        // got to it, and nothing a session did could clear it.
        // The next sweep tries the changed rule again and says what it refuses now.
        if state.calls.fps.get(&id).is_some_and(|swept| *swept != fingerprint(item)) {
            continue;
        }
        let owner = is_owner_approval(item);
        let since = rule_changed_at(store, &id);
        let mut ran: Vec<&Hit> = Vec::new();
        let mut other: Vec<&Hit> = Vec::new();
        let mut refused_then = 0;
        let mut uncounted = 0;
        for hit in &hits {
            if hit.occ.iter().any(|o| o.r.contains(&id)) {
                refused_then += 1;
            }
            // A rule that waits for the owner's go lets a call through when he
            // gave it: that call running is the rule working.
            if !owner && ran_fine(hit, &id, since, &state.calls.active) {
                ran.push(hit);
            } else {
                if hit.occ.iter().any(|o| o.r.is_empty() && o.ok == Some(true)) {
                    uncounted += 1;
                }
                other.push(hit);
            }
        }
        let examples = ran
            .iter()
            .map(|h| (h, "ran fine"))
            .chain(other.iter().map(|h| (h, "would be refused")))
            .take(EXAMPLES_SHOWN)
            .map(|(h, how)| {
                let when = h.occ.last().map_or(String::new(), |o| format!(" ({})", crate::time::iso8601_from_unix(o.t).chars().take(10).collect::<String>()));
                format!("'{}'{when}, {how}", h.call)
            })
            .collect();
        calls.push(RuleLine { id, refuses: hits.len(), of: state.calls.rows, ran_fine: ran.len(), refused_then, owner_approval: owner, uncounted, changed: since, examples });
    }
    calls.sort_by(|a, b| b.ran_fine.cmp(&a.ran_fine).then(b.refuses.cmp(&a.refuses)).then(a.id.cmp(&b.id)));
    let answers = answer_lines(&state.replies);
    Report {
        calls,
        answers,
        rows: state.calls.rows,
        reply_rows: state.replies.rows,
        recording_off: false,
        state_error: unreadable,
        covered: Covered::default(),
        took_ms: 0,
    }
}

/// Whether one hit counts as "ran fine" for `rule` (see the module doc).
pub fn ran_fine(hit: &Hit, rule: &str, since: Option<i64>, active: &BTreeSet<String>) -> bool {
    // Only a call the hook judged with THIS build is comparable with a replay
    // by it: an older build may have decided differently, and an install
    // would otherwise flag every rule it made stricter for 30 days.
    let same_build = |o: &Occ| o.b == crate::BUILD_ID;
    // RAN UNCHANGED: refused under this rule, then the very same call ran.
    if let Some(at) = hit.occ.iter().position(|o| o.r.iter().any(|r| r == rule)) {
        if hit.occ[at + 1..].iter().any(|o| o.r.is_empty() && o.ok == Some(true) && same_build(o)) {
            return true;
        }
    }
    // LET THROUGH: not refused, ran, after the rule stood, a hook alive.
    let Some(since) = since else { return false };
    hit.occ.iter().any(|o| o.r.is_empty() && o.ok == Some(true) && same_build(o) && o.t >= since + GRACE_SECS && active.contains(&o.s))
}

pub(crate) fn answer_lines(state: &ReplyState) -> Vec<RuleLine> {
    let mut per_entry: BTreeMap<&String, Vec<&ReplyHit>> = BTreeMap::new();
    for hit in state.hits.values() {
        for id in hit.fired.keys() {
            per_entry.entry(id).or_default().push(hit);
        }
    }
    let mut out = Vec::new();
    for (id, hits) in per_entry {
        let since = state.since.get(id).copied();
        let said_then = hits.iter().filter(|h| h.said_then.contains(id)).count();
        let ran: Vec<&&ReplyHit> = hits
            .iter()
            .filter(|h| h.delivered_clean && since.is_some_and(|s| h.t >= s + GRACE_SECS))
            .collect();
        let examples = ran
            .iter()
            .map(|h| (**h, "went through"))
            .chain(hits.iter().filter(|h| !ran.iter().any(|r| std::ptr::eq(**r, **h))).map(|h| (*h, "would fire")))
            .take(EXAMPLES_SHOWN)
            .map(|(h, how)| format!("'{}' ({}), {how}", h.excerpt, crate::time::iso8601_from_unix(h.t).chars().take(10).collect::<String>()))
            .collect();
        out.push(RuleLine { id: id.clone(), refuses: hits.len(), of: state.rows, ran_fine: ran.len(), refused_then: said_then, owner_approval: false, uncounted: 0, changed: since, examples });
    }
    out.sort_by(|a, b| b.ran_fine.cmp(&a.ran_fine).then(b.refuses.cmp(&a.refuses)).then(a.id.cmp(&b.id)));
    out
}

// ------------------------------------------------------------------ surfaces

pub(crate) fn named(lines: &[&RuleLine]) -> String {
    let mut names: Vec<String> = lines.iter().take(NAMED_MAX).map(|l| l.id.clone()).collect();
    if lines.len() > NAMED_MAX {
        names.push(format!("and {} more", lines.len() - NAMED_MAX));
    }
    names.join(", ")
}

/// The lines `doctor` shows: silent when no rule would refuse a call that ran
/// fine.
pub fn doctor_lines(report: &Report) -> Vec<String> {
    let mut out = Vec::new();
    let rules = report.flagged_rules();
    if !rules.is_empty() {
        out.push(format!(
            "false-block sweep: {} rule(s) would refuse real calls that ran fine: {} (run serve sweep for detail)",
            rules.len(),
            named(&rules)
        ));
    }
    let answers = report.flagged_answers();
    if !answers.is_empty() {
        out.push(format!(
            "answer-guard sweep: {} entr(y/ies) would fire on real replies that went through: {} (run serve sweep for detail)",
            answers.len(),
            named(&answers)
        ));
    }
    out
}

/// What `serve sweep` prints.
pub fn detail_lines(report: &Report) -> Vec<String> {
    if report.recording_off && report.rows == 0 && report.reply_rows == 0 {
        return vec![
            "sweep: no data - recording of real calls and replies is switched off, so there is nothing to try the rules against. Switch it on with: install --set-recording on --db <your memory>".to_string(),
        ];
    }
    let mut out = Vec::new();
    if let Some(why) = &report.state_error {
        out.push(format!("sweep: this run's work was not kept ({why}); the lines below are the last saved state"));
    }
    out.push(format!(
        "sweep: {} real call(s) and {} real reply(ies) in the corpus; tried {} call(s) and {} reply(ies) this run in {} ms{}",
        report.rows,
        report.reply_rows,
        report.covered.calls_replayed,
        report.covered.replies_replayed,
        report.took_ms,
        if report.covered.complete { "" } else { "; the time ran out, the next run carries on" }
    ));
    let shown: Vec<&RuleLine> = report.calls.iter().collect();
    if shown.is_empty() {
        out.push("rules: none would refuse a real call of the last 30 days".to_string());
    }
    for line in shown {
        out.push(rule_line("rule", line));
    }
    for line in &report.answers {
        out.push(rule_line("answer-guard entry", line));
    }
    out
}

/// The report as `serve sweep --json` prints it.
pub fn report_json(report: &Report) -> Value {
    let lines = |lines: &[RuleLine]| -> Vec<Value> {
        lines
            .iter()
            .map(|l| {
                serde_json::json!({
                    "id": l.id, "refuses": l.refuses, "of": l.of, "ran_fine": l.ran_fine,
                    "refused_then": l.refused_then, "flagged": l.flagged(), "examples": l.examples,
                })
            })
            .collect()
    };
    serde_json::json!({
        "rows": report.rows, "reply_rows": report.reply_rows, "complete": report.covered.complete,
        "recording_off": report.recording_off, "state_error": report.state_error,
        "took_ms": report.took_ms as u64, "rules": lines(&report.calls), "answers": lines(&report.answers),
    })
}

pub(crate) fn rule_line(what: &str, line: &RuleLine) -> String {
    let mut out = format!(
        "{what} '{}': would {} {} of {} real, {} of them ran fine{}{}{}",
        line.id,
        if what == "rule" { "refuse" } else { "fire on" },
        line.refuses,
        line.of,
        line.ran_fine,
        if line.refused_then > 0 { format!(", {} also refused at the time", line.refused_then) } else { String::new() },
        match (line.uncounted, line.changed) {
            (0, _) => String::new(),
            (n, Some(t)) => format!(
                ", {n} more ran fine but before the rule last changed ({}) or with no live hook, not counted",
                crate::time::iso8601_from_unix(t).chars().take(10).collect::<String>()
            ),
            (n, None) => format!(", {n} more ran fine but the log cannot date the rule, not counted"),
        },
        if line.owner_approval { " (needs the owner's go, never flagged)" } else { "" },
    );
    for example in &line.examples {
        out.push_str(&format!("\n    e.g. {example}"));
    }
    out
}

/// Fill the frozen signals of an evaluation start with what the sweep found,
/// running the sweep first within `budget`.
pub fn for_evaluation(store: &EventStore, budget: Duration) -> (Vec<model::store::SweepHit>, usize, Covered) {
    let Some(db) = store.path() else { return (Vec::new(), 0, Covered::default()) };
    let report = run(&db, store, &Opts::new(budget));
    let mut hits: Vec<model::store::SweepHit> = Vec::new();
    for line in report.flagged_rules() {
        hits.push(sweep_hit("rule", line));
    }
    for line in report.flagged_answers() {
        hits.push(sweep_hit("answer", line));
    }
    let more = hits.len().saturating_sub(NAMED_MAX);
    hits.truncate(NAMED_MAX);
    (hits, more, report.covered)
}

pub(crate) fn sweep_hit(kind: &str, line: &RuleLine) -> model::store::SweepHit {
    model::store::SweepHit {
        rule: line.id.clone(),
        kind: kind.to_string(),
        refuses: line.refuses,
        of: line.of,
        ran_fine: line.ran_fine,
        example: line.examples.first().cloned().unwrap_or_default(),
    }
}

/// The sweep result as the false-block proxy's blind spot closes it: rules
/// the sweep names, not already named by the proxy itself.
pub fn proxy_clause(hits: &[model::store::SweepHit], more: usize) -> Option<String> {
    if hits.is_empty() {
        return None;
    }
    let ids: Vec<&str> = hits.iter().map(|h| h.rule.as_str()).collect();
    Some(format!(
        "The proxy cannot see a false block that was walked around without weakening the rule: the false-block sweep \
         (item d of section 2) names {} rule(s) or answer-rulebook entr(y/ies) that would refuse or fire on real calls \
         or replies which ran fine: {}{}.",
        hits.len() + more,
        ids.join(", "),
        if more > 0 { format!(" and {more} more") } else { String::new() }
    ))
}

/// The line the write gate adds when a rule that can refuse is written: how
/// many real calls of the last 30 days it would refuse, with up to three.
/// Informs; never refuses. `None` for an item that cannot refuse.
pub fn would_refuse_note(store: &EventStore, item: &Item, budget: Duration) -> Option<String> {
    if !can_refuse(item) {
        return None;
    }
    let db = store.path()?;
    let now = crate::time::now_unix();
    let path = corpus::calls_path(&db);
    if !path.is_file() {
        return None;
    }
    let started = Instant::now();
    let needles = needles(item);
    // A call whose line does not name the rule's command words cannot be
    // reached by it: it is counted, never parsed.
    let wanted = |line: &str| needles.as_ref().is_none_or(|n| reached_by_needles(n, &line.to_lowercase()));
    let (mut candidates, rows, dropped) = corpus::select_calls(&db, now, NOTE_CANDIDATES_MAX, &wanted);
    if rows == 0 {
        return None;
    }
    // Newest first: if the time runs out, it is the oldest calls that are left.
    candidates.sort_by_key(|r| std::cmp::Reverse(r.t));
    let known = crate::teeth::known_projects(store);
    let alone = model::store::one_item_store_among(item, &known).ok()?;
    let mut judge = Judge::new(&alone);
    let mut found: BTreeMap<String, (CallRow, usize)> = BTreeMap::new();
    let mut cut_off = false;
    let mut tried = 0usize;
    for (n, row) in candidates.into_iter().enumerate() {
        if row.cut {
            continue;
        }
        if let Some(needles) = &needles {
            if !reached_by_needles(needles, &format!("{} {}", row.tool, row.input).to_lowercase()) {
                continue;
            }
        }
        if n % 32 == 0 && started.elapsed() >= budget {
            cut_off = true;
            break;
        }
        tried += 1;
        let key = call_key(&row);
        if let Some((_, count)) = found.get_mut(&key) {
            *count += 1;
        } else if judge.refusing_rules(&row).iter().any(|r| r == &item.id) {
            found.insert(key, (row, 1));
        }
    }
    let mut ordered: Vec<&(CallRow, usize)> = found.values().collect();
    let fine = |r: &CallRow| r.r.is_empty() && r.ok == Some(true);
    ordered.sort_by(|a, b| fine(&b.0).cmp(&fine(&a.0)).then(b.0.t.cmp(&a.0.t)));
    let ran = ordered.iter().filter(|(r, _)| fine(r)).count();
    // Everything the rule could reach was tried, or only the newest part of it.
    let mut text = if cut_off || dropped {
        format!(
            "real calls: this rule would refuse at least {} of {} real calls in the last 30 days ({} of them ran fine when they \
             were made); only the newest {} of the calls it could reach were tried, so there may be more",
            ordered.len(),
            rows,
            ran,
            tried
        )
    } else {
        format!(
            "real calls: this rule would refuse {} of {} real calls in the last 30 days ({} of them ran fine when they were made)",
            ordered.len(),
            rows,
            ran
        )
    };
    for (row, n) in ordered.iter().take(EXAMPLES_SHOWN) {
        let day: String = crate::time::iso8601_from_unix(row.t).chars().take(10).collect();
        text.push_str(&format!(
            "\n    e.g. '{}' ({day}{}{})",
            call_excerpt(row),
            if *n > 1 { format!(", made {n} times") } else { String::new() },
            if fine(row) { ", ran fine" } else if row.r.is_empty() { "" } else { ", refused at the time" }
        ));
    }
    Some(text)
}
