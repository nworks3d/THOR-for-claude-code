use super::*;

// -------------------------------------------------------------------- mark

/// Record that `id` actually helped. A human-facing, deliberate write (R5's
/// "write and declare" side): a real failure is reported plainly, never
/// swallowed the way `hook`'s delivery telemetry is.
pub(crate) fn cmd_sweep(db_path: &Path, full: bool, backfill: bool, budget_secs: u64, json: bool, only: Option<&str>) {
    let store = match EventStore::open_read_only(db_path) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("could not open the store at {}: {e}", db_path.display());
            std::process::exit(1);
        }
    };
    let started = std::time::Instant::now();
    let budget = std::time::Duration::from_secs(budget_secs);
    let mut lines: Vec<String> = Vec::new();
    if backfill {
        match serve::claude_dirs::projects_dir() {
            Some(root) => {
                let done = serve::corpus::backfill(db_path, &root, budget.mul_f64(0.5), time::now_unix());
                lines.push(format!(
                    "backfill: read {} of {} transcript file(s) of the last {} days in {} ms, {} call(s) and {} reply(ies) recorded{}",
                    done.files_read,
                    done.files_total,
                    serve::corpus::KEEP_DAYS,
                    started.elapsed().as_millis(),
                    done.calls,
                    done.replies,
                    if done.complete { "" } else { " - the time ran out; run it again to finish" }
                ));
            }
            None => lines.push("backfill: no folder of Claude Code transcripts was found (USERPROFILE and HOME are not set)".to_string()),
        }
    }
    let mut opts = serve::sweep::Opts::new(budget.saturating_sub(started.elapsed()));
    opts.full = full;
    let mut report = serve::sweep::run(db_path, &store, &opts);
    if let Some(only) = only {
        report.calls.retain(|l| l.id == only);
        report.answers.retain(|l| l.id == only);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&serve::sweep::report_json(&report)).unwrap_or_default());
        return;
    }
    lines.extend(serve::sweep::detail_lines(&report));
    lines.extend(serve::route_probe::lines_for(db_path, &store, time::now_unix(), budget.min(std::time::Duration::from_secs(20)), true));
    println!("{}", lines.join("\n"));
}

pub(crate) fn cmd_mark(db_path: &Path, id: &str, noise: bool, place: Option<&str>) {
    let mut store = open_store_or_die(db_path);
    let now = time::now_iso8601();
    let place = match place.map(str::trim).filter(|p| !p.is_empty()) {
        None => None,
        Some(named) => match model::store::show(&store, id).map_err(|e| e.to_string()).and_then(|item| serve::rank::resolve_place(&item, named)) {
            Ok(label) => Some(label),
            Err(problem) => {
                eprintln!("could not record the mark for {id}: {problem}");
                std::process::exit(2);
            }
        },
    };
    let written = if noise {
        mark::record_noise_at(&mut store, "cli", "cli", "cli", &mark::MarkVerdict { marked_at: &now, id, att: None, place: place.as_deref() })
    } else {
        mark::record_useful_at(&mut store, "cli", "cli", "cli", &mark::MarkVerdict { marked_at: &now, id, att: None, place: place.as_deref() })
    };
    // A verdict typed here is written, and counts for decay, but it clears no
    // judgement debt: only a verdict made through THOR's own `mark` tool in a
    // Claude Code session - one the session's Stop can verify - does.
    let debt = "written from the command line, so it clears no judgement debt - to clear that, judge it with THOR's \
                mark tool inside the Claude Code session it fired in";
    match written {
        Ok(_) if noise => println!(
            "marked noise: {id} ({}+ of these, with no mark of usefulness, retires it from the injection surfaces; it stays findable via search) - {debt}",
            serve::decay::NOISE_MARKS_BEFORE_STALE
        ),
        Ok(_) => println!("marked useful: {id} (clears the noise recorded before it; a later noise mark still counts) - {debt}"),
        Err(e) => {
            eprintln!("could not record the mark for {id}: {e}");
            std::process::exit(1);
        }
    }
}

/// `Command::Retest` - see that variant's own doc comment. Opens an existing
/// store only (never creates one), tries each rule, prints what it found, and
/// exits with the code the variant's doc comment names.
pub(crate) fn cmd_retest(db_path: &Path, id: Option<&str>, project: Option<&str>, all: bool, apply: bool, compare: bool, allow_demote: bool) {
    let mut store = match EventStore::open_existing(db_path) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("could not open the store at {}: {e}", db_path.display());
            std::process::exit(1);
        }
    };
    let corpus = serve::legit::Corpus::load(&store);
    if compare {
        let ids = match id {
            Some(id) => vec![id.to_string()],
            None => live_rule_ids(&store, project, all),
        };
        std::process::exit(compare_rules(&mut store, db_path, &ids, &corpus, apply, allow_demote));
    }
    if let Some(id) = id {
        std::process::exit(retest_one(&mut store, db_path, id, &corpus, apply));
    }
    let ids = live_rule_ids(&store, project, all);
    let (mut decided, mut tried) = (0usize, 0usize);
    let mut worst = 0;
    for id in &ids {
        if !matches!(model::store::current_verdict(&store, id), model::store::CurrentVerdict::Undecided { .. }) {
            decided += 1;
            continue;
        }
        tried += 1;
        let code = retest_one(&mut store, db_path, id, &corpus, apply);
        worst = worse_exit(worst, code);
        println!();
    }
    println!("tried {tried} rule(s) without a current verdict; {decided} already have one and were left as they are");
    std::process::exit(worst);
}

/// Every live rule and orientation: of `project` (exactly this key), or of
/// every project with `all`.
pub(crate) fn live_rule_ids(store: &EventStore, project: Option<&str>, all: bool) -> Vec<String> {
    let wanted = project.and_then(|p| model::normalize::normalize_project(Some(p)));
    read_or_die(serve::live::live_items(store))
        .into_iter()
        .filter(|li| li.item.kind.can_fire())
        .filter(|li| all || model::normalize::normalize_project(li.item.project.as_deref()) == wanted)
        .map(|li| li.id)
        .collect()
}

/// What a verdict a rule holds is called, in the words `retest` prints.
pub(crate) fn held_words(verdict: &model::store::CurrentVerdict) -> &'static str {
    match verdict {
        model::store::CurrentVerdict::RuleProven => "rule track, proven",
        model::store::CurrentVerdict::RuleWired => "rule track, wired",
        model::store::CurrentVerdict::Note => "note",
        model::store::CurrentVerdict::Undecided { .. } => "no verdict",
    }
}

/// What this build decided now, in one phrase, and why in one line.
pub(crate) fn decided_words(outcome: &serve::teeth::Maintenance, first_line: &str) -> (String, String) {
    match outcome {
        serve::teeth::Maintenance::Rule { proven: true, .. } => ("rule track, proven".to_string(), first_line.to_string()),
        serve::teeth::Maintenance::Rule { proven: false, .. } => ("rule track, wired".to_string(), first_line.to_string()),
        serve::teeth::Maintenance::Note { because } => ("note".to_string(), because.clone()),
        serve::teeth::Maintenance::Blocked(blocker) => ("blocked".to_string(), blocker.to_string()),
        serve::teeth::Maintenance::NeedsAgent(fix) => ("needs the agent".to_string(), fix.clone()),
    }
}

/// `retest --compare`: every rule in `ids` that already holds a verdict is
/// tried again with this build and compared with it, skipping none. Prints
/// only the rules whose class of verdict changed (bite, note, undecided), the
/// demotions loudly, and one summary. With `apply` it writes the changed
/// verdicts it can - promotions - and a demotion only with `allow_demote`.
/// Returns the exit code: 1 when a rule could not be tried, 5 when verdicts
/// that would change were not written, else 0.
pub(crate) fn compare_rules(store: &mut EventStore, db_path: &Path, ids: &[String], corpus: &serve::legit::Corpus, apply: bool, allow_demote: bool) -> i32 {
    use serve::teeth::Change;
    let rev = serve::teeth::matcher_rev();
    let (mut skipped, mut unchanged, mut errors, mut older, mut written) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut promoted, mut demoted, mut undecided): (Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let mut left = 0usize;
    let mut demotions_left: Vec<String> = Vec::new();
    for id in ids {
        let compared = match serve::teeth::compare(store, Some(db_path), id, corpus) {
            Ok(Some(compared)) => compared,
            Ok(None) => {
                skipped += 1;
                continue;
            }
            Err(why) => {
                println!("{id}: cannot be tried - {why}");
                errors += 1;
                continue;
            }
        };
        if compared.old_rev.as_deref() != Some(rev.as_str()) {
            older += 1;
        }
        if compared.change == Change::Unchanged {
            unchanged += 1;
            continue;
        }
        let first_line = compared.retest.lines.first().cloned().unwrap_or_default();
        let (now, why) = decided_words(&compared.retest.outcome, &first_line);
        let held = held_words(&compared.old);
        let decided_by = compared.old_rev.as_deref().map_or("a build that recorded no matcher".to_string(), |r| format!("matcher {r}"));
        match compared.change {
            Change::Promote => println!("PROMOTE {id}: {held} -> {now}"),
            Change::Demote => println!("DEMOTION {id}: {held} -> {now} - it bites in the store now and this build would take its tooth away"),
            _ => println!("UNDECIDED {id}: {held} -> {now} - this build cannot decide it"),
        }
        println!("  decided by {decided_by}; this build is matcher {rev}");
        println!("  why: {why}");
        let writable = matches!(compared.change, Change::Promote | Change::Demote) && compared.retest.write.is_some();
        let may_write = apply && writable && (compared.change != Change::Demote || allow_demote);
        if may_write {
            match serve::teeth::apply_as_retest(store, &compared.retest) {
                Ok(event) => {
                    println!("  written: fact_revised at log seq {} by '{}'", event.seq, event.actor);
                    written += 1;
                }
                Err(e) => {
                    println!("  not written: {e}");
                    left += 1;
                }
            }
        } else if compared.change == Change::Demote {
            println!("  NOT WRITTEN: a demotion needs --compare --apply --allow-demote, or the evaluation's batch decides it");
            demotions_left.push(id.clone());
            left += 1;
        } else {
            println!("  nothing written{}", if writable { " - run again with --compare --apply to write it" } else { "" });
            left += 1;
        }
        match compared.change {
            Change::Promote => promoted.push(id.clone()),
            Change::Demote => demoted.push(id.clone()),
            _ => undecided.push(id.clone()),
        }
        println!();
    }
    println!(
        "compared {} rule(s) that hold a verdict with this build (matcher {rev}): {} promote, {} DEMOTE, {} this build cannot decide, \
         {unchanged} unchanged; {older} of them were decided by an older matcher; {skipped} hold no verdict and were skipped, \
         {errors} could not be tried, {written} written. Information only: nothing is written without --apply.",
        ids.len() - skipped - errors,
        promoted.len(),
        demoted.len(),
        undecided.len()
    );
    if !demotions_left.is_empty() {
        println!("DEMOTIONS NOT WRITTEN ({}): {}", demotions_left.len(), demotions_left.join(", "));
    }
    if errors > 0 {
        1
    } else if left > 0 {
        5
    } else {
        0
    }
}

/// The worse of two `retest` exit codes: an error, then needs the agent, then
/// blocked, then a verdict.
pub(crate) fn worse_exit(a: i32, b: i32) -> i32 {
    let rank = |c: i32| match c {
        1 => 3,
        4 => 2,
        3 => 1,
        _ => 0,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

/// Retest one rule, print it, write it with `apply`; the exit code.
pub(crate) fn retest_one(store: &mut EventStore, db_path: &Path, id: &str, corpus: &serve::legit::Corpus, apply: bool) -> i32 {
    let retest = match serve::teeth::retest(store, Some(db_path), id, corpus) {
        Ok(retest) => retest,
        Err(why) => {
            println!("{id}: cannot be tried - {why}");
            return 1;
        }
    };
    println!("{id}:");
    match (&retest.root, retest.project.as_deref()) {
        (Ok(root), Some(project)) => println!("  root: {} (registered for '{project}')", root.display()),
        (Ok(root), None) => println!("  root: {}", root.display()),
        (Err(problem), Some(project)) => println!("  root: none - {problem} for '{project}'"),
        (Err(problem), None) => println!("  root: none - {problem}"),
    }
    for attempt in &retest.attempts {
        let outcome = match attempt.outcome {
            model::store::AttemptOutcome::Refused => "refused",
            model::store::AttemptOutcome::LetThrough => "let through",
        };
        println!("  tried {} (as a {} call): {outcome}", attempt.form, attempt.via);
    }
    for line in &retest.lines {
        println!("  {line}");
    }
    let (verdict, code) = match &retest.outcome {
        serve::teeth::Maintenance::Rule { proven: true, .. } => ("rule track, proven".to_string(), 0),
        serve::teeth::Maintenance::Rule { proven: false, .. } => ("rule track, wired".to_string(), 0),
        serve::teeth::Maintenance::Note { because } => (format!("note - {because}"), 0),
        serve::teeth::Maintenance::Blocked(blocker) => (format!("blocked: {blocker}; nothing written"), 3),
        serve::teeth::Maintenance::NeedsAgent(fix) => (format!("needs the agent - {fix}; nothing written"), 4),
    };
    println!("  verdict: {verdict}");
    if code != 0 {
        return code;
    }
    if retest.write.is_none() {
        println!("  nothing to write: it stays the note it is");
        return 0;
    }
    if !apply {
        println!("  nothing written - run this again with --apply to write this verdict");
        return 0;
    }
    match serve::teeth::apply_as_retest(store, &retest) {
        Ok(event) => {
            println!("  written: fact_revised at log seq {} by '{}'", event.seq, event.actor);
            0
        }
        Err(serve::teeth::ApplyError::NeedsAgent(fix)) => {
            println!("  needs the agent - {fix}; nothing written");
            4
        }
        Err(e) => {
            println!("  {e}");
            1
        }
    }
}
