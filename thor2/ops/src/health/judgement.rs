use super::*;

/// How many items have been put in front of a reader over and over without
/// ever being judged either way.
///
/// WHY THIS IS A COUNT AND NOT A REFUSAL. Judging a served fact costs the
/// session that does it and pays only the next one, so it does not happen -
/// on this store, in its whole life, exactly four judgements had ever been
/// recorded, all on one day. The obvious fix is a toll, the way the write
/// gate tolls a write next to rot. It does not fit here: a toll needs
/// something local to hold hostage, and the worst offenders are the pinned
/// rules that fire at every session start with no target at all. The other
/// candidate, refusing at the end of a turn, is the capture guard's shape -
/// measured on a blind hold-out at 55% catch and 11.4% false blocks, and
/// recorded as not deployable.
///
/// So this does the one thing that demonstrably moved the other number:
/// count it where someone will see it. Proof coverage sat at 3 of 3004
/// until a line here said so out loud, and it is 246 a day later.
pub fn unjudged_line(db: &Path) -> String {
    // The same number the judgement debt starts at (it was 40 until
    // A count of servings here, of sessions there, but one
    // threshold for "served enough that someone should have judged it".
    const HEAVY: usize = serve::usefulness::JUDGEMENT_DEBT_AFTER;
    let Ok(store) = open_store(db) else {
        return "unjudged: store unreadable, not checked".to_string();
    };
    let Ok(events) = store.event_kinds() else {
        return "unjudged: the log could not be read, not checked".to_string();
    };
    use thor_core::event_store::EventKind;
    let mut served: std::collections::HashMap<String, usize> = Default::default();
    let mut judged: std::collections::HashSet<String> = Default::default();
    for (kind, id) in events {
        match kind {
            EventKind::ItemServed => *served.entry(id).or_default() += 1,
            EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise => {
                judged.insert(id);
            }
            _ => {}
        }
    }
    // Pinned items are excluded here for the same reason the Stop-time ask
    // excludes them: "did it belong where it fired" is already answered by
    // the owner having pinned it. Counting them would make this line
    // disagree with the mechanism it exists to report on.
    let pinned: std::collections::HashSet<String> = live_items_of(&store, db)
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
    let alive: std::collections::HashSet<String> =
        live_items_of(&store, db).iter().map(|li| li.id.clone()).collect();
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

/// Component: the judgement debt's own two-number backlog - store-wide, and
/// how much of it belongs to the checkout this run stands in - built on the
/// exact same fold the Stop hook's own `judgement_debt` acts on
/// (`serve::usefulness::judgement_debt_counts`), so this line can never
/// silently disagree with the mechanism it reports on - including about
/// pinned items, which both this line and `unjudged_line` above now exclude
/// (see `usefulness::owed_items`'s own doc comment for the brief
/// window where the two disagreed about that, and why).
///
/// A SEPARATE LINE, ADDED RATHER THAN REPLACING `unjudged_line`: the two
/// still differ in scope (store-wide plus this checkout's own share, versus
/// a flat total) and nothing here removes either capability - it only adds
/// the number `doctor` had no way to report before today.
///
/// WHY THIS EXISTS AT ALL, recorded as `oordeelschuld-komt-binnen-de-sessie-
/// terug`. The Stop hook itself now floors each item to at most
/// one ask per session and only ever asks about what the CURRENT session and
/// its own project actually saw fire - correctly quieter, but that also
/// means no single session is ever shown the size of the whole backlog
/// again. `doctor` runs outside any one session, so it is the one place left
/// that can still say how large that backlog is - store-wide, and for this
/// checkout specifically - without re-introducing the nagging the session
/// floor exists to stop.
///
/// NAMED, not just counted, - `doctor` counted this backlog
/// from the day above, but never listed it, so the owner's end-of-session
/// evaluation had a number and nothing to walk: neither `audit` nor the MCP
/// tools can turn "35 owed" into which 35, the same gap `Rot` above was built
/// to close for decay. `serve::usefulness::judgement_debt_named` names every
/// item that applies to this checkout, sorted by count descending; this line
/// prints them exactly the way `decay_line`'s "dead anchor"/"false proof" and
/// `crowding_line`'s "outranked" lists already do - `NAMES_AT_MOST` by
/// default, all of them with `--full` (`name_cap`, shared, not a second cap).
/// An item owed only to another project is never named here at all (see
/// `judgement_debt_named`'s own doc comment); that is why the named lines
/// always total exactly `in_project`, never `total`.
///
/// SILENT AT ZERO, the same convention as `ship_line` above: a clean backlog
/// is not a finding, and a permanent "0 owed" line on every quiet run would
/// be exactly the noise that trains a reader to stop reading this report.
///
/// CARRIES THE EVALUATION DEBT'S OWN SIGNALS TOO, (the
/// trigger rewritten four times, three of them - see
/// `serve::usefulness`'s own "evaluation debt" section for why), appended to
/// this same first line rather than a separate one: the NEWEST live
/// evaluation-report Report this store holds for this project - read fresh
/// from the store itself, not only from the sidecar, so a report no Stop
/// has looked at yet is still named (see `serve::usefulness::newest_
/// evaluation_report`'s own doc comment for why the sidecar alone cannot
/// answer this) - and the day it was first seen; whether the last one still
/// COVERS this project (a rolling `serve::usefulness::
/// EVAL_REPORT_COVERS_HOURS`-hour window, `serve::usefulness::
/// eval_report_covers` - replaced the UTC calendar day seventh
/// rewrite, `serve::usefulness`'s own "evaluation debt" section, for the
/// measured case a calendar day got wrong); and, only when it does NOT, how
/// many times this project has been asked since its last report, since
/// when, and that the Stop hook blocks every turn once a session has
/// accrued an hour of work here. That last note is necessarily approximate
/// about the accrued-work half: `doctor` runs cold, outside any session, so
/// it can name whether a covering report exists but never with full
/// certainty how long any PARTICULAR session has worked here right now
/// (`serve::usefulness::EVAL_FIRST_WORK_MINUTES`/`EVAL_REPEAT_WORK_
/// MINUTES`) - only a real Stop, inside a real session, can ever know that
/// for certain. (fifth rewrite, `serve::usefulness`'s own
/// "evaluation debt" section) this line also names the MOST RECENTLY ACTIVE
/// session's own accrued total from the sidecar (`serve::usefulness::
/// most_recently_active_session`) and when it is next due - the closest a
/// cold read gets to an honest answer, and explicitly named as coming from
/// the sidecar rather than a live measurement. Also names, once a covering
/// report already exists, that a REPEAT evaluation follows after
/// (no longer: part G dropped the repeat) more of accrued work since it, rather than
/// staying silent for the rest of the window. READ-ONLY: this reads the
/// evaluation debt's own sidecar (`serve::usefulness::project_eval_state`)
/// but, unlike the Stop hook's own `update_eval_debt_state`/`record_eval_
/// debt_asked`, never writes it - a diagnostic that mutated state on every
/// run would make the two facts depend on whichever tool happened to run
/// last. Built on the exact same sidecar fields the Stop hook acts on
/// (`bin/serve/eval_ask.rs`'s `evaluation_debt`), so this can never silently
/// disagree with what it reports on - the same reasoning this whole line
/// already exists for (see this doc comment's own history above).
///
/// NEVER NAMES ANY OF THIS FOR A CHECKOUT WITH NO PROJECT (`checkout_
/// project: None`), since 2026-09-16 (`no evaluation is asked outside a
/// project, where no report can be filed`): the Stop hook itself never asks
/// for the evaluation there any more - see `serve::usefulness`'s own
/// "evaluation debt" section, third rewrite, for why - so a report clause
/// or an ask count here would describe an obligation that can no longer
/// fire. This line says so in one clause instead, and never reads
/// `project_eval_state`/`eval_filing::newest_valid_evaluation` at all for `None`:
/// correct either way, since a no-project checkout's own sidecar entry is
/// inert leftover state at best (see `update_eval_debt_state`'s own doc
/// comment), but reading it anyway would invite exactly the drift this
/// whole line exists to avoid.
///
/// COUNTS ONLY WHAT AN ASSISTANT WAS SERVED, - for free,
/// from `judgement_debt_counts` itself (built on `serve::usefulness::
/// served_since_last_verdict`, which now filters by `serve::usefulness::
/// ASSISTANT_DELIVERY_ACTOR`; see that constant's own doc comment for why).
/// Nothing here duplicates that filter. When `serve::usefulness::served_to_
/// other_actors` is not empty, ONE extra sentence names each other actor and
/// its own firing count (`other_actors_sentence` above) and says plainly
/// that none of it is judgement debt - a program driving this boundary on
/// its own must stay VISIBLE, never silently vanish, but must also never be
/// asked to answer for a firing no assistant session was ever there to
/// judge. This can make the line speak even when `total` is zero (nothing an
/// assistant owes, but another actor has been busy) - staying silent then
/// would be exactly the vanishing act this whole mechanism exists to
/// prevent.
pub fn judgement_debt_line(db: &Path, checkout_project: Option<&str>, full: bool) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("unjudged debt", &why)),
    };
    let (total, in_project) = serve::usefulness::judgement_debt_counts(&store, checkout_project);
    let other_actors = serve::usefulness::served_to_other_actors(&store);
    // D9: a verdict counts toward the debt only once a Stop has
    // verified it was made through an attested THOR call. The rest are
    // written and kept, and named here, so a verdict that cleared nothing is
    // never silent.
    let outside = match serve::usefulness::unattested_verdicts(&store) {
        0 => None,
        n => Some(format!(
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
        Some(_) => {
            let state = serve::usefulness::project_eval_state(db, checkout_project);
            let now = serve::time::now_unix();
            // THE VALIDATOR'S ANSWER, read from the log: only a
            // report whose filing THOR checked and found valid is this
            // project's evaluation; one merely on file is named below with
            // the reason it does not count.
            let valid = serve::eval_filing::newest_valid_evaluation(&store, checkout_project);
            let filed = valid.as_ref().and_then(|v| v.filed_at.as_deref()).and_then(serve::eval_filing::unix_of_timestamp);
            let report_clause = match &valid {
                // "none on file passed" is only true when something is on file: a project that
                // never filed one (every new one) has no report at all.
                None => match checkout_project.is_none_or(|p| serve::eval_filing::reports_of_project(&store, p).is_empty()) {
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
            if let Some(project) = checkout_project {
                problem_lines = report_problem_lines(&store, project);
            }
            // From the log too - the same time the Stop hook overwrites the
            // sidecar's copy with, so doctor never reads a hand-edited one.
            let cadence = serve::usefulness::cadence_in(db);
            let rot = cadence == serve::usefulness::EvalCadence::WeeklyUnlessRot
                && checkout_project.is_some_and(|p| serve::eval_filing::project_rot(&store, p).is_some());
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
                    && checkout_project.is_some_and(|p| serve::usefulness::first_ask_waits(&store, p, "doctor", now));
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
                        "; {lead} - {ask_clause}; the Stop hook blocks every turn once a session \
                         has accrued an hour of work here, until the report is filed"
                    ));
                }
            }
            // THE MOST RECENTLY ACTIVE SESSION'S OWN ACCRUAL, since the fifth
            // rewrite (`serve::usefulness`'s own "evaluation
            // debt" section): `doctor` has no session of its own to measure
            // "how long has THIS session worked here" the way a real Stop
            // can, but the sidecar now carries every session's own accrued
            // total (`ProjectEvalState::sessions`), so the most recently
            // active one - by `last_event_unix` - is the closest cold read
            // gets to an honest answer, named explicitly as an
            // approximation rather than silently guessed at. Silent when the
            // sidecar holds no session yet for this project (a fresh
            // sidecar, or one written before this field existed) - there is
            // nothing to name, not an error.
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
                // THE REPEAT'S OWN RISK (sixth rewrite - see
                // `serve::usefulness`'s own "the repeat's own risk" doc
                // comment): named here too, alongside the accrued minutes, so
                // a cold read of `doctor` sees exactly what a live Stop would
                // gate a repeat on - the untested-edit count since the last
                // test or build run, and whether a context summary has
                // happened since this session's own last reset.
                let week_clause = if covered { " once the week is up" } else { "" };
                let summary_clause =
                    if work.compacted_since_anchor { "a context summary has happened" } else { "no context summary yet" };
                out[0].push_str(&format!(
                    "; its most recently active session ('{session_id}') has accrued {accrued_minutes} minute(s) of work \
                     here since its last reset, the project {project_minutes} minute(s) with every session together - \
                     {due_clause}{week_clause}, with {} untested edit(s) since the last test or build run and \
                     {summary_clause}",
                    work.edits_since_test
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
    let named = serve::usefulness::judgement_debt_named(&store, checkout_project);
    let cap = name_cap(full);
    for item in named.iter().take(cap) {
        // ", last fired at '<trigger>'" only when the newest serving on
        // record actually carried one - see `JudgementDebtItem::last_
        // trigger`'s own doc comment for the three cases that answer `None`.
        // Without this an evaluation could see WHERE an item was BOUND but
        // not where among that binding's own reach it had actually been
        // firing - (acme-shop eval 1 and 2): five
        // owed items were skipped outright for exactly that gap.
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
