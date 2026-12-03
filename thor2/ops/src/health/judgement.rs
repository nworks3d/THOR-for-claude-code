use super::*;

/// How often each item was served, and which items got a verdict (useful or noise), folded from
/// the log in one pass.
pub(crate) fn served_and_judged(store: &thor_core::event_store::EventStore) -> anyhow::Result<ServedAndJudged> {
    use thor_core::event_store::EventKind;
    let mut served: std::collections::HashMap<String, usize> = Default::default();
    let mut judged: std::collections::HashSet<String> = Default::default();
    for (kind, id) in store.event_kinds()? {
        match kind {
            EventKind::ItemServed => *served.entry(id).or_default() += 1,
            EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise => {
                judged.insert(id);
            }
            _ => {}
        }
    }
    Ok((served, judged))
}

/// How many items have been put in front of a reader over and over without
/// ever being judged either way.
///
/// This is a count and not a refusal. Judging a served fact costs the session that does it and
/// pays only the next one, so it rarely happens. A toll needs something local to hold hostage,
/// and the worst offenders are the pinned rules that fire at every session start with no target
/// at all; refusing at the end of a turn is the capture guard's shape, which is not deployable.
/// So the count is shown where someone will see it.
pub fn unjudged_line(db: &Path) -> String {
    // The same number the judgement debt starts at: one threshold for "served enough that
    // someone should have judged it", counted here in servings and there in sessions.
    const HEAVY: usize = serve::usefulness::JUDGEMENT_DEBT_AFTER;
    let Ok(store) = open_store(db) else {
        return "unjudged: store unreadable, not checked".to_string();
    };
    let Ok(folded) = served_and_judged_of(&store, db) else {
        return "unjudged: the log could not be read, not checked".to_string();
    };
    let (served, judged) = &*folded;
    // Pinned items are excluded here for the same reason the Stop-time ask
    // excludes them: "did it belong where it fired" is already answered by
    // the owner having pinned it. Counting them would make this line
    // disagree with the mechanism it exists to report on.
    let Ok(live) = live_items_of(&store, db) else {
        return "unjudged: the log could not be read, not checked".to_string();
    };
    let pinned: std::collections::HashSet<String> = live
        .iter()
        .filter(|li| li.item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)))
        .map(|li| li.id.clone())
        .collect();
    // ONLY WHAT IS STILL LIVE, the same rule the Stop-time ask already
    // applies. These counts are folded from event kinds, which keep every
    // serving an item ever had - including the ones it had before somebody
    // retracted it. Counting those made doctor name four items owed a
    // judgement that were all retracted, and marking one of them
    // moved the number: a debt payable with the dead is not a debt.
    let alive: std::collections::HashSet<String> = live.iter().map(|li| li.id.clone()).collect();
    let owed = |id: &String| alive.contains(id) && !judged.contains(id) && !pinned.contains(id);
    let heavy = served.iter().filter(|(id, n)| **n >= HEAVY && owed(id)).count();
    let total_unjudged = served.keys().filter(|id| owed(id)).count();
    if total_unjudged == 0 {
        return "unjudged: every item that has ever fired has been judged at least once".to_string();
    }
    format!(
        "unjudged: {heavy} trigger-bound item(s) fired {HEAVY}+ times and were never judged either way ({total_unjudged} unjudged in total, pinned items excluded - the owner answered that question by pinning them) - `mark` is the only thing that ever retires noise, and silence decides nothing"
    )
}

/// One binding, rendered as short plain text for a report line - never the
/// enum's own `{:?}` spelling, which would leak Rust syntax into a line meant
/// for a person: the raw value for a path, a command, or any other `Target`
/// kind, `moment <name>` for a `Moment`, and `Always` for the pinned layer.
/// Same three-way shape `bin/anchorprobe.rs`'s own `list_armed` already
/// renders a binding as (that binary is untouched by this change; the shape
/// is worth keeping identical for a reader who has seen either report, not
/// worth sharing code over one match expression).
pub(crate) fn binding_short(binding: &model::item::Binding) -> String {
    match binding {
        model::item::Binding::Always => "Always".to_string(),
        model::item::Binding::Moment(action) => format!("moment {}", action.as_str()),
        model::item::Binding::Target { value, .. } => value.clone(),
    }
}

/// Every binding an item carries, short and joined - WHERE a named
/// judgement-debt item fires, so the owner can judge "did it belong where it
/// fired" without opening the store. `+`-joined, the same joiner
/// `anchorprobe`'s `list_armed` already uses for the identical list; "unbound"
/// is defensive only - `rank::eligible` never selects a bindingless item, so
/// `served_since_last_verdict` should never hand `judgement_debt_named` one.
pub(crate) fn bindings_short(bindings: &[model::item::Binding]) -> String {
    if bindings.is_empty() {
        return "unbound".to_string();
    }
    bindings.iter().map(binding_short).collect::<Vec<_>>().join(" + ")
}

/// One sentence naming every OTHER actor's own firings (`serve::usefulness::
/// served_to_other_actors`) - up to three, busiest first, ties broken by
/// name for a deterministic order across runs (the same rule `judgement_
/// debt_named`'s own sort already uses), with a trailing "and N more" for
/// any beyond that - so a program driving this boundary itself (see `serve::
/// usefulness::ASSISTANT_DELIVERY_ACTOR`'s own doc comment for why only an
/// assistant's own firings ever become debt) stays VISIBLE in `doctor`
/// instead of silently vanishing the moment its firings stopped counting
/// toward the judgement debt. Kept to exactly ONE sentence, however many
/// actors a store has ever recorded - this must never grow into a second
/// named list the way the debt items above already have one.
pub(crate) fn other_actors_sentence(counts: &std::collections::HashMap<String, usize>) -> String {
    let mut actors: Vec<(&str, usize)> = counts.iter().map(|(a, n)| (a.as_str(), *n)).collect();
    actors.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    const NAMED: usize = 3;
    let named: Vec<String> = actors.iter().take(NAMED).map(|(actor, n)| format!("'{actor}' ({n}x)")).collect();
    let more = actors.len().saturating_sub(NAMED);
    let tail = if more > 0 { format!(", and {more} more actor(s)") } else { String::new() };
    format!(
        "{}{} also had items served here - not counted as debt, because no session was ever there to judge those firings",
        named.join(", "),
        tail
    )
}

/// The judgement debt: how many items are owed a verdict store-wide, and how many of those apply
/// to the checkout this run stands in. It is built on the same fold the Stop hook uses
/// (`serve::usefulness::judgement_debt_counts`), so the line cannot disagree with the mechanism
/// it reports on; pinned items are excluded here and in `unjudged_line`. `unjudged_line` is the
/// flat store-wide total; this line adds the share of this checkout.
///
/// The Stop hook asks about an item at most once per session and only about what that session
/// and its project saw fire, so no single session sees the size of the whole backlog. `doctor`
/// runs outside any session, so it is the place that says how large the backlog is.
///
/// The longest-owed items are NAMED, sorted by count descending
/// (`serve::usefulness::judgement_debt_named`), `NAMES_AT_MOST` by default and all of them with
/// `--full` (`name_cap`), the way `decay_line` names dead anchors. An item owed only to another
/// project is never named, so the named lines always total `in_project`, never `total`.
///
/// The line is silent at zero: a clean backlog is not a finding.
///
/// The first line also carries the evaluation debt of the checkout's project: the newest valid
/// evaluation report (read from the store, so a report no Stop has looked at yet is named) and
/// when it was filed; whether it still COVERS the project (a rolling window,
/// `serve::usefulness::eval_report_covers`); and, when it does not, how often the project was
/// asked since and that the Stop hook holds every turn of a session with ten minutes of its own work
/// once the project has accrued an hour of work. The accrued-work half is approximate: `doctor` runs cold, so it names the most recently
/// active session's total from the sidecar (`serve::usefulness::most_recently_active_session`)
/// and says so. The line only reads the sidecar (`serve::usefulness::project_eval_state`) and
/// never writes it.
///
/// A checkout with no project (`checkout_project: None`) is never asked for an evaluation, so
/// the line says that in one clause and reads no report state for it.
///
/// Only what an assistant was served counts (`serve::usefulness::ASSISTANT_DELIVERY_ACTOR`).
/// When other actors were served items, ONE extra sentence names them (`other_actors_sentence`)
/// and says none of it is debt. That can make the line speak when `total` is zero, so a program
/// driving this boundary on its own stays visible.
pub fn judgement_debt_line(db: &Path, checkout_project: Option<&str>, full: bool) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("unjudged debt", &why)),
    };
    let Ok((total, in_project)) = serve::usefulness::judgement_debt_counts(&store, checkout_project) else {
        return Some(not_checked("unjudged debt", "the log cannot be read"));
    };
    let Ok(other_actors) = serve::usefulness::served_to_other_actors(&store) else {
        return Some(not_checked("unjudged debt", "the log cannot be read"));
    };
    // A verdict counts toward the debt only once a Stop has verified it was made through an
    // attested THOR call. The rest are kept and named here, so a verdict that cleared nothing
    // is never silent.
    let outside = match serve::usefulness::unattested_verdicts(&store) {
        Err(_) => Some("judgement debt: the verdicts outside an attested THOR call could not be counted: the log cannot be read".to_string()),
        Ok(0) => None,
        Ok(n) => Some(format!(
            "judgement debt: {n} verdicts outside an attested THOR call - they clear no debt (a verdict clears it only \
             when it is made with THOR's mark tool inside the Claude Code session the item fired in)"
        )),
    };
    if total == 0 {
        let mut lines: Vec<String> = Vec::new();
        if !other_actors.is_empty() {
            lines.push(format!("judgement debt: {}", other_actors_sentence(&other_actors)));
        }
        lines.extend(outside);
        return (!lines.is_empty()).then(|| lines.join("\n"));
    }
    let threshold = serve::usefulness::JUDGEMENT_DEBT_AFTER;
    let cap = format!(
        "{} to {}, a quarter of what could be listed",
        model::store::EVALUATION_JUDGEMENT_LIST_MIN,
        model::store::EVALUATION_JUDGEMENT_LIST_MAX
    );
    let mut problem_lines: Vec<String> = Vec::new();
    let mut out = vec![match checkout_project {
        Some(project) => format!(
            "judgement debt: {total} item(s) store-wide are owed a verdict (fired in {threshold}+ sessions since \
             the last one, or never judged at all; pinned items excluded - the owner answered that question \
             by pinning them) - {in_project} of them apply to this checkout ('{project}', or global); they are \
             never asked at the end of a turn, and an evaluation asks about one only when it fired in the evaluating \
             session or in another session of the project, the most-served first \
             and {cap} per evaluation - so an item that fired in no session of the project \
             stays owed until it is settled with mark or retract; the \
             longest owed are named below, each with its sessions since its last verdict"
        ),
        None => format!(
            "judgement debt: {total} item(s) store-wide are owed a verdict (fired in {threshold}+ sessions since \
             the last one, or never judged at all; pinned items excluded - the owner answered that question \
             by pinning them) - this checkout resolves to no project, so only the {in_project} global one(s) \
             among them could ever be asked about here; they are never asked at the end of a turn, and an \
             evaluation asks about one only when it fired in the evaluating session or in another session of the \
             project, the most-served first, \
             {cap} per evaluation - so an item that fired in no session of the project \
             stays owed until it is settled with mark or retract; the longest owed are named below, each \
             with its sessions since its last verdict"
        ),
    }];
    match checkout_project {
        Some(project) => {
            let state = serve::usefulness::project_eval_state(db, Some(project));
            let now = serve::time::now_unix();
            // Only a report whose filing THOR checked and found valid is this project's
            // evaluation; one merely on file is named below with the reason it does not count.
            let valid = serve::eval_filing::newest_valid_evaluation(&store, Some(project));
            let filed = valid.as_ref().and_then(|v| v.filed_at.as_deref()).and_then(serve::eval_filing::unix_of_timestamp);
            let report_clause = match &valid {
                // "none on file passed" is only true when something is on file: a project that
                // never filed one (every new one) has no report at all.
                None => match serve::eval_filing::reports_of_project(&store, project).is_empty() {
                    true => "no evaluation report of this project is on file yet".to_string(),
                    false => "no evaluation report of this project counts (none on file passed THOR's check)".to_string(),
                },
                Some(valid) => format!(
                    "{}, filed {}",
                    valid_report_words(valid),
                    serve::usefulness::days_ago_words(now, filed.unwrap_or(now))
                ),
            };
            out[0].push_str(&format!(" - {report_clause}"));
            problem_lines = report_problem_lines(&store, project);
            // From the log too - the same time the Stop hook overwrites the
            // sidecar's copy with, so doctor never reads a hand-edited one.
            let cadence = serve::usefulness::cadence_in(db);
            let rot = cadence == serve::usefulness::EvalCadence::WeeklyUnlessRot
                && serve::eval_filing::project_rot(&store, project).is_some();
            let window_hours = serve::usefulness::covers_hours(cadence, rot);
            let covered = serve::usefulness::eval_report_covers(filed, now, window_hours);
            if covered {
                out[0].push_str(&format!(
                    "; the last evaluation still covers this project for {} day(s) - nothing more is asked before then",
                    window_hours / 24
                ));
            } else {
                let ask_clause = match state.first_asked_since_report {
                    Some(first) => {
                        format!("asked {} time(s), the first {}", state.asked_count, serve::usefulness::days_ago_words(now, first))
                    }
                    None => "not asked yet".to_string(),
                };
                let never_evaluated = valid.is_none();
                let waits = never_evaluated
                    && serve::usefulness::first_ask_waits(&store, project, "doctor", now);
                if waits {
                    out[0].push_str(&format!(
                        "; this project has not had an evaluation yet, and it is new with nothing to judge, so none is asked \
                         until something needs judging or it is {} days old",
                        serve::usefulness::EVAL_FLOOR_DAYS
                    ));
                } else {
                    let lead = match never_evaluated {
                        true => "this project has not had an evaluation yet".to_string(),
                        false => format!("no evaluation in the last {} day(s)", window_hours / 24),
                    };
                    out[0].push_str(&format!(
                        "; {lead} - {ask_clause}; the Stop hook holds every turn of a session with {} minutes of its own work here \
                         once the project (every session together) has accrued an hour of work, until the report is filed",
                        serve::usefulness::EVAL_OWN_WORK_MINUTES
                    ));
                }
            }
            // THE MOST RECENTLY ACTIVE SESSION'S OWN ACCRUAL. `doctor` has no session of its own to
            // measure "how long has THIS session worked here" the way a real Stop can, but the sidecar
            // carries every session's accrued total (`ProjectEvalState::sessions`), so the session
            // most recently active (by `last_event_unix`) is the closest a cold read gets, named
            // explicitly as an approximation. Silent when the sidecar holds no session for this
            // project yet: there is nothing to name.
            if let Some((session_id, work)) = serve::usefulness::most_recently_active_session(&state) {
                let accrued_minutes = work.accrued_secs / 60;
                let threshold = serve::usefulness::EVAL_FIRST_WORK_MINUTES;
                // The PROJECT's clock decides (every session
                // together); it is never below any one session's own.
                let project_minutes = (state.work.accrued_secs / 60).max(accrued_minutes);
                let due_clause = match (threshold - project_minutes).max(0) {
                    0 => "already due".to_string(),
                    remaining => format!("due after {remaining} more minute(s) of accrued work"),
                };
                // The accrued minutes are the project's weekly-check clock: the
                // ask is due once they reach the threshold, and only after the
                // week is up once a report covers the project.
                let week_clause = if covered { " once the week is up" } else { "" };
                out[0].push_str(&format!(
                    "; its most recently active session ('{session_id}') has accrued {accrued_minutes} minute(s) of work \
                     here since its last reset, the project {project_minutes} minute(s) with every session together - \
                     {due_clause}{week_clause}"
                ));
            }
        }
        // No report clause, no ask clause: a checkout with no project is
        // never asked for the evaluation at all (see this function's own
        // doc comment), so naming either would describe an obligation that
        // can never fire here.
        None => {
            out[0].push_str("; the evaluation is only ever asked inside a project, so this checkout is never asked for one");
        }
    }
    out.extend(problem_lines);
    let Ok(named) = serve::usefulness::judgement_debt_named(&store, checkout_project) else {
        out.push("judgement debt: the owed items could not be named: the log cannot be read".to_string());
        return Some(out.join("\n"));
    };
    let cap = name_cap(full);
    for item in named.iter().take(cap) {
        // ", last fired at '<trigger>'" only when the newest serving carried one (see
        // `JudgementDebtItem::last_trigger` for the cases that answer `None`): it shows where
        // within its binding's reach the item fired, not only where it is bound.
        let last_fired = match &item.last_trigger {
            Some(trigger) => {
                // The log keeps a longer place than a doctor line shows.
                let anchors: Vec<String> = item
                    .bindings
                    .iter()
                    .filter_map(|b| match b {
                        model::item::Binding::Target { value, .. } => Some(value.clone()),
                        _ => None,
                    })
                    .collect();
                format!(", last fired at '{}'", model::store::trigger_excerpt(trigger, &anchors))
            }
            None => String::new(),
        };
        out.push(format!(
            "  judgement debt: {} ({}x, {:?}) at {}{last_fired}",
            item.id,
            item.count,
            item.kind,
            bindings_short(&item.bindings)
        ));
    }
    if named.len() > cap {
        out.push(format!("  judgement debt: and {} more, not named here", named.len() - cap));
    }
    if !other_actors.is_empty() {
        out.push(format!("  judgement debt: {}", other_actors_sentence(&other_actors)));
    }
    if let Some(outside) = outside {
        out.push(format!("  {outside}"));
    }
    Some(out.join("\n"))
}
