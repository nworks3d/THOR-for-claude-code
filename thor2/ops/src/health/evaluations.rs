use super::*;

/// "newest evaluation report '<id>' (valid, filed by session <S>)", with the
/// subagent that filed it when one did - the one wording doctor names a
/// report that counts by.
pub(crate) fn valid_report_words(valid: &model::store::EvaluationValidation) -> String {
    let agent = valid.agent.as_deref().map(|a| format!(", agent {a}")).unwrap_or_default();
    format!("newest evaluation report '{}' (valid, filed by session {}{agent})", valid.report, valid.session)
}

/// One line per evaluation report of `project` that is on file but does not
/// count, with the validator's reason, and per report no Stop has checked
/// yet - so a report that silences nothing is never silent itself.
pub(crate) fn report_problem_lines(store: &EventStore, project: &str) -> Vec<String> {
    serve::eval_filing::reports_of_project(store, project)
        .into_iter()
        .filter_map(|(id, _, validation)| match validation {
            Some(v) if v.valid => None,
            Some(v) => Some(format!(
                "  evaluation report '{id}' does not count as this project's evaluation: {}",
                serve::eval_filing::why_in_words(store, &v)
            )),
            None => Some(format!(
                "  evaluation report '{id}' is not checked yet - the next Stop of a main session checks its filing"
            )),
        })
        .collect()
}

/// THE EVALUATIONS OF THIS CHECKOUT'S PROJECT: the newest one
/// that counts, then the last five valid ones, each with how its verdicts
/// split - "eval-<id>: <u> useful, <n> noise, <s> skipped (<p>% useful)" -
/// and a flag on one whose five or more verdicts all went one way (a blind
/// pass looks exactly like that). Every report on file that does not count
/// is named with its reason, and the format-drift line when the newest
/// check found the transcript unreadable. Silent outside a project and
/// for a project with no report and no record at all.
pub fn evaluations_line(db: &Path, project: Option<&str>) -> Option<String> {
    let project = project?;
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("evaluations", &why)),
    };
    let mut valid: Vec<model::store::EvaluationValidation> = model::store::evaluation_validations(&store)
        .into_iter()
        .map(|(_, v)| v)
        .filter(|v| v.valid && v.project.as_deref() == Some(project))
        .collect();
    valid.sort_by_key(|v| std::cmp::Reverse(v.report_seq));
    let problems = report_problem_lines(&store, project);
    let drift = serve::eval_filing::drift_recorded(&store);
    if valid.is_empty() && problems.is_empty() && !drift {
        return None;
    }
    let mut out = vec![match serve::eval_filing::newest_valid_evaluation(&store, Some(project)) {
        Some(newest) => format!(
            "evaluations: {} - the last {} valid evaluation(s) of '{project}', newest first:",
            valid_report_words(&newest),
            valid.len().min(5)
        ),
        None => format!(
            "evaluations: no evaluation report of '{project}' counts - a report counts only once THOR checked its filing \
             call against the session's transcript and the log"
        ),
    }];
    for v in valid.iter().take(REPORTS_LISTED) {
        let flag = if serve::eval_filing::went_one_way(v) {
            " - every verdict went one way - a blind pass looks exactly like this; nothing here can tell whether the items \
             were read"
        } else {
            ""
        };
        out.push(format!("  {}{flag}", serve::eval_filing::share_line(v)));
    }
    out.extend(problems);
    if drift {
        out.push(format!("  {}", serve::eval_filing::DRIFT_LINE));
    }
    Some(out.join("\n"))
}

/// THE CADENCE: which rule decides when a project owes its
/// evaluation - a code constant, named on every doctor run so a flip can
/// never go unseen.
pub fn cadence_line(db: &Path) -> String {
    let cadence = cadence_of(db);
    if cadence == serve::usefulness::EvalCadence::Off {
        return format!("{} - switched off in the first-session questions", serve::usefulness::cadence_clause(cadence));
    }
    let how = match serve::plan::read(db) {
        Some((plan, source)) => format!("plan {} ({})", plan.word(), source.word()),
        None => "no plan on record, so the cheap weekly rhythm".to_string(),
    };
    format!("{} - {how}", serve::usefulness::cadence_clause(cadence))
}

/// The rule that decides when a project owes its evaluation: off, or the one of the plan on
/// record (the cheap weekly one without a plan).
fn cadence_of(db: &Path) -> serve::usefulness::EvalCadence {
    if !serve::plan::weekly_check_on(db) {
        return serve::usefulness::EvalCadence::Off;
    }
    let plan = serve::plan::read(db).map(|(plan, _)| plan).unwrap_or(serve::plan::Plan::Small);
    serve::usefulness::cadence_for(plan)
}

/// `cadence_line`, and for the checkout's project the reason it is on the daily
/// rhythm when it is (`serve::usefulness::rot_clause`).
pub fn cadence_line_for(db: &Path, project: Option<&str>) -> String {
    let line = cadence_line(db);
    let Ok(store) = open_store(db) else { return line };
    match serve::usefulness::rot_clause(&store, cadence_of(db), project) {
        Some(clause) => format!("{line}{clause}"),
        None => line,
    }
}

/// How many minutes the work-clock sidecar and the transcripts may disagree
/// before doctor names it.
pub const WORK_CLOCK_TOLERANCE_MINUTES: i64 = 15;

/// How many evaluation reports the evaluations line lists, newest first.
const REPORTS_LISTED: usize = 5;

/// How many characters of a note's text an open-point line shows.
const TEXT_EXCERPT_CHARS: usize = 100;

/// At most this many sessions' transcripts are read for the cross-check. The sessions are taken
/// in the order the sidecar and the log name them, so a project with more sessions than this is
/// cross-checked on only the first ones, and the line says how many were left out.
pub(crate) const WORK_CLOCK_SESSIONS_READ: usize = 40;

/// THE WORK CLOCK CROSS-CHECK: the project's clock in the
/// sidecar against what the transcripts of the project's sessions say, since
/// its newest valid evaluation (or the last `EVAL_FLOOR_DAYS` days, whichever
/// is later) - the sessions the sidecar holds for the project and the Claude
/// Code sessions the log shows working in it, each transcript read from the
/// first line after that moment to its end, however long the file is (a
/// helper's file finished before that window is not opened, see
/// `serve::attest::session_timeline_after`), parallel minutes counted once. Silent unless the two differ by more
/// than `WORK_CLOCK_TOLERANCE_MINUTES`: a sidecar any local process can write
/// is named when it has drifted from what really happened.
pub fn work_clock_line(db: &Path, project: Option<&str>) -> Option<String> {
    work_clock_line_in(db, project, serve::claude_dirs::projects_dir().as_deref())
}

/// `work_clock_line` against the transcripts under `root`.
pub fn work_clock_line_in(db: &Path, project: Option<&str>, root: Option<&Path>) -> Option<String> {
    let project = project?;
    let root = root?;
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("work clock", &why)),
    };
    let state = serve::usefulness::project_eval_state(db, Some(project));
    let now = serve::time::now_unix();
    let filed = serve::eval_filing::newest_valid_evaluation(&store, Some(project))
        .and_then(|v| v.filed_at)
        .as_deref()
        .and_then(serve::eval_filing::unix_of_timestamp);
    let since = filed.unwrap_or(i64::MIN).max(now - serve::usefulness::EVAL_FLOOR_DAYS * 86400);
    let mut sessions: Vec<String> = state
        .sessions
        .iter()
        .filter(|(id, s)| serve::attest::is_uuid_shaped(id) && s.last_event_unix.is_some_and(|t| t >= since))
        .map(|(id, _)| id.clone())
        .collect();
    for id in serve::usefulness::project_activity(&store, project, since, false).1 {
        if !sessions.contains(&id) {
            sessions.push(id);
        }
    }
    let sessions_cut = sessions.len().saturating_sub(WORK_CLOCK_SESSIONS_READ);
    let lines: Vec<serve::attest::TimedLine> = sessions
        .iter()
        .take(WORK_CLOCK_SESSIONS_READ)
        .flat_map(|id| serve::attest::session_timeline_after(root, id, since))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let sidecar = state.work.accrued_secs / 60;
    let transcripts = serve::attest::minutes_in(&lines, project, Some(since));
    ((sidecar - transcripts).abs() > WORK_CLOCK_TOLERANCE_MINUTES).then(|| {
        let cut = if sessions_cut == 0 {
            String::new()
        } else {
            format!("; only the first {WORK_CLOCK_SESSIONS_READ} sessions were read, {sessions_cut} more were not")
        };
        format!(
            "work clock of '{project}': the work clock sidecar says {sidecar} min, the transcripts say {transcripts} min \
             (since its last valid evaluation, or the last {} days) - the sidecar is a file any local process can write; \
             the Stop hook takes the larger of the two, and the weekly floor reads the log only{cut}",
            serve::usefulness::EVAL_FLOOR_DAYS
        )
    })
}

/// THE OWNER QUEUE: per project, how many of THOR's own open
/// points wait on the owner - a subject a valid evaluation already filed past
/// while it held - against `model::store::OPEN_POINTS_OWNER_BUDGET`. Over the
/// budget the line opens with the same banner the owner's session start
/// shows. Nothing is refused over it. Silent when no point waits on him.
pub fn owner_queue_line(db: &Path) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("owner queue", &why)),
    };
    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return Some(not_checked("owner queue", &why)),
    };
    let mut projects: Vec<String> = live
        .iter()
        .filter(|li| model::store::is_machine_point(&store, &li.id).unwrap_or(true))
        .filter_map(|li| li.item.project.clone())
        .collect();
    projects.sort();
    projects.dedup();
    let mut out: Vec<String> = Vec::new();
    for project in projects {
        let queue = match model::store::owner_queue(&store, &project) {
            Ok(queue) => queue,
            Err(error) => {
                out.push(format!("owner queue: the owner queue of '{project}' could not be checked: the log cannot be read ({error})"));
                continue;
            }
        };
        if queue.is_empty() {
            continue;
        }
        out.extend(model::store::owner_queue_banner(&project, queue.len()));
        out.push(format!(
            "owner queue: {} of THOR's open points in '{project}' wait on the owner (budget {}) - a valid evaluation \
             was already filed while each one held, and no agent can lift it:",
            queue.len(),
            model::store::OPEN_POINTS_OWNER_BUDGET
        ));
        for (point, carriers) in &queue {
            out.push(format!("  {} - carried by {}", point.id, model::store::carriers_in_words(carriers)));
        }
    }
    // THOR's one store-wide point:
    // counted once here, against no project's budget.
    let store_wide = match model::store::store_wide_owner_queue(&store) {
        Ok(queue) => queue,
        Err(error) => {
            out.push(format!("owner queue, the whole memory: could not be checked: the log cannot be read ({error})"));
            Vec::new()
        }
    };
    for (point, carriers) in store_wide {
        out.push(format!(
            "owner queue, the whole memory: {} - one point for every project's rules with no project, waits on the \
             owner (counted once, in no project's budget) - carried by {}",
            point.id,
            model::store::carriers_in_words(&carriers)
        ));
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

/// The old rules the next evaluation of this checkout's project starts with
/// (`model::store::evaluation_teeth_batch`, which reads
/// `model::store::settlement`): a PREVIEW of what THOR's machine pass will
/// try at that start - it decides what it can itself, and only
/// what needs the agent lands in the evaluation's frozen batch. The ones
/// behind the first eight are named too, so nothing is hidden. Silent
/// outside a project (no report can be filed there) and when no rule is owed.
pub fn evaluation_batch_line(db: &Path, checkout_project: Option<&str>, full: bool) -> Option<String> {
    let project = checkout_project?;
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("evaluation batch", &why)),
    };
    let batch = match model::store::evaluation_teeth_batch(&store, Some(project)) {
        Ok(batch) => batch,
        Err(error) => return Some(format!("evaluation batch: could not be checked: {error}")),
    };
    if batch.owed_now.is_empty() && batch.owed_later.is_empty() {
        return None;
    }
    let mut out = vec![format!(
        "evaluation batch: the next evaluation of '{project}' starts with {} rule(s) - its batch of old rules with \
         no current verdict, at most {} named here, the ones that fired since the previous report first, then the \
         ones written longest ago. THOR tries each one itself at that start (a rule, a note, or its own open point \
         when only the owner can release it) and hands the session only what needs a fix from it; {} were settled \
         since the previous report; {} more rule(s) with no current verdict from THOR's trial stay owed behind \
         these",
        batch.owed_now.len(),
        model::store::EVALUATION_TEETH_BATCH,
        batch.settled.len(),
        batch.owed_later.len()
    )];
    for (id, why) in &batch.owed_now {
        out.push(format!("  batch: {id} - {why}"));
    }
    let cap = name_cap(full);
    for (id, why) in batch.owed_later.iter().take(cap) {
        out.push(format!("  owed later: {id} - {why}"));
    }
    if batch.owed_later.len() > cap {
        out.push(format!("  owed later: and {} more, not named here (use --full)", batch.owed_later.len() - cap));
    }
    Some(out.join("\n"))
}

/// Every open point on the store, THOR's own apart from the legacy ones
/// THOR writes and closes its own - one per subject a machine
/// blocker holds, each saying in its text what clears it. A LEGACY point is
/// one an agent filed before THOR wrote them itself: it settles nothing and
/// holds no filing, so each is listed here for the owner to decide about.
/// Silent when the store holds none.
pub fn open_points_line(db: &Path, full: bool) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("open points", &why)),
    };
    let mut machine: Vec<String> = Vec::new();
    let mut legacy: Vec<String> = Vec::new();
    let all = match live_items_of(&store, db) {
        Ok(all) => all,
        Err(why) => return Some(not_checked("open points", &why)),
    };
    let mut points: Vec<serve::live::LiveItem> = all
        .iter()
        .filter(|li| li.item.kind == model::item::Kind::Report && li.item.tags.iter().any(|t| t == model::store::OPEN_POINT_TAG))
        .cloned()
        .collect();
    points.sort_by(|a, b| a.id.cmp(&b.id));
    for li in points {
        let project = li.item.project.clone().unwrap_or_else(|| "global".to_string());
        if model::store::is_machine_point(&store, &li.id).unwrap_or(false) {
            let tagged = |prefix: &str| li.item.tags.iter().find_map(|t| t.strip_prefix(prefix)).unwrap_or("?").to_string();
            machine.push(format!(
                "{} [{project}] {} - about {}",
                li.id,
                tagged(model::store::OPEN_POINT_BLOCKER_PREFIX),
                tagged(model::store::OPEN_POINT_ABOUT_PREFIX)
            ));
        } else {
            let text: String = li.item.text.chars().take(TEXT_EXCERPT_CHARS).collect();
            let more = if li.item.text.chars().count() > TEXT_EXCERPT_CHARS { "..." } else { "" };
            legacy.push(format!("{} [{project}] {text}{more}", li.id));
        }
    }
    if machine.is_empty() && legacy.is_empty() {
        return None;
    }
    let mut out = vec![format!(
        "open points: {} written by THOR itself (machine) - each holds rules only the owner can release, says in its own \
         text what clears it, and closes itself at the next evaluation start after that; {} legacy (filed by an agent \
         before THOR wrote them itself) - they settle nothing and hold no filing, and wait for the owner: retract each \
         with a reason once what it names is resolved",
        machine.len(),
        legacy.len()
    )];
    let cap = name_cap(full);
    for (label, list) in [("machine", &machine), ("legacy", &legacy)] {
        for line in list.iter().take(cap) {
            out.push(format!("  {label}: {line}"));
        }
        if list.len() > cap {
            out.push(format!("  {label}: and {} more, not named here (use --full)", list.len() - cap));
        }
    }
    Some(out.join("\n"))
}

/// Every live rule carrying an `answer-guard:<entry>` tag whose entry is not
/// in the response rulebook beside the store (`guard-response-rulebook.json`). The tag says "what this rule is about is enforced by that
/// rulebook entry"; when the entry does not exist, nothing enforces it
/// anywhere - and the tag settles nothing either way. Silent when every
/// named entry exists (or no rule carries the tag).
pub fn answer_guard_line(db: &Path) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("answer guard", &why)),
    };
    let rulebook = serve::respond::default_rulebook_path(db);
    let entries: Option<std::collections::HashSet<String>> = std::fs::read_to_string(&rulebook).ok().and_then(|text| {
        let parsed: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(
            parsed
                .as_array()?
                .iter()
                .filter_map(|entry| entry.get("id").and_then(|id| id.as_str()).map(str::to_string))
                .collect(),
        )
    });
    let mut missing: Vec<String> = Vec::new();
    let mut live = match live_items_of(&store, db) {
        Ok(live) => live.to_vec(),
        Err(why) => return Some(not_checked("answer guard", &why)),
    };
    live.sort_by(|a, b| a.id.cmp(&b.id));
    for li in live.iter().filter(|li| li.item.kind.can_fire()) {
        for entry in li.item.tags.iter().filter_map(|t| t.strip_prefix(model::store::ANSWER_GUARD_TAG_PREFIX)) {
            let entry = entry.trim();
            if !entries.as_ref().is_some_and(|known| known.contains(entry)) {
                missing.push(format!("  {} - its answer-guard entry '{entry}' is not in the response rulebook", li.id));
            }
        }
    }
    if missing.is_empty() {
        return None;
    }
    let file = match entries {
        Some(_) => format!("{}", rulebook.display()),
        None => format!("{} - which does not exist or does not read as a rulebook", rulebook.display()),
    };
    let mut out = vec![format!(
        "answer-guard: {} rule(s) name a response-rulebook entry that is not there ({file}); the tag settles nothing, and \
         nothing enforces what it names - add the entry to the rulebook, or drop the tag",
        missing.len()
    )];
    out.extend(missing);
    Some(out.join("\n"))
}
