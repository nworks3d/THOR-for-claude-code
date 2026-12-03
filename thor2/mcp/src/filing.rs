use super::*;

/// THOR's trial of one write (`serve::teeth::trial_for_write`), with this
/// server's cached corpus of real calls: loaded once per process and
/// refreshed from the last seq it read on every later write (the trial does
/// the refresh).
// Each argument is a different input of one operation, passed as they are by its 3 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_trial(
    store: &mut EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    session: &serve::teeth::SessionCtx,
    item: &Item,
    before: Option<&Item>,
    because: Option<&str>,
    disputes: &serve::teeth::Disputes,
    retry_undecided: bool,
) -> serve::teeth::WriteTrial {
    let db = store.path();
    let mut cached = corpus.lock().unwrap_or_else(|p| p.into_inner());
    let corpus = cached.get_or_insert_with(|| serve::legit::Corpus::load(store));
    serve::teeth::trial_for_write(store, db.as_deref(), session, corpus, item, before, because, disputes, retry_undecided)
}

/// A refused trial as the reply: the refusal, then what the trial learned on
/// the way (a real call that stopped a tooth from forcing, a dropped check),
/// one note each. Nothing was written on the item.
pub(crate) fn trial_refusal(message: &str, receipt: &[String]) -> String {
    let mut out = format!("REFUSED: {message}");
    for line in receipt {
        out.push_str(&format!("\n  note: {line}"));
    }
    out
}

/// The working copy registered for `item`'s project, for the notes that
/// read a check's file (`with_warnings`): the same root the trial tried it
/// in, never this server's startup folder.
pub(crate) fn registered_root(store: &EventStore, item: &Item) -> Option<PathBuf> {
    serve::project::registered_checkout(store, item.project.as_deref()).ok()
}

/// How many firings `get` with `fired: true` shows.
pub(crate) const FIRINGS_SHOWN: usize = 10;

/// WHERE AN ITEM FIRED: its newest firings in `session` (every
/// session's, each with its session, when this server knows none), at most
/// `FIRINGS_SHOWN`, each with when and the command or file it fired on - cut
/// to the part around the item's own anchor. Field case the
/// evaluation said "`get` shows where it fired", and `get` showed no place
/// at all.
pub(crate) fn recent_firings(store: &EventStore, id: &str, session: Option<&str>) -> String {
    let events = store.get_events_by_entity(id).unwrap_or_default();
    let anchors: Vec<String> = model::store::show(store, id)
        .map(|item| {
            item.bindings
                .iter()
                .filter_map(|b| match b {
                    Binding::Target { value, .. } => Some(value.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let served: Vec<&thor_core::event_store::Event> = events
        .iter()
        .rev()
        .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed)
        .filter(|e| session.is_none_or(|s| e.session_id == s))
        .collect();
    let whose = match session {
        Some(s) => format!("in this session ({s})"),
        None => "in any session (this server knows no session of its own)".to_string(),
    };
    if served.is_empty() {
        return format!("WHERE IT FIRED {whose}: never.");
    }
    let replies = store.path().map(|db| serve::corpus::load_replies(&db, serve::time::now_unix()));
    let mut out = format!("WHERE IT FIRED {whose}: {} time(s); the newest {}:", served.len(), served.len().min(FIRINGS_SHOWN));
    for event in served.iter().take(FIRINGS_SHOWN) {
        let body = serde_json::from_str::<model::served::ItemServed>(&event.body).ok();
        let at = body.as_ref().map(|b| b.served_at.clone()).unwrap_or_default();
        let place = match body.and_then(|b| b.trigger).filter(|t| !t.trim().is_empty()) {
            Some(t) => {
                let shown = format!("'{}'", model::store::trigger_excerpt(&t, &anchors));
                // A prompt firing: a short piece of the prompt, read now from
                // the real-call record (never stored on the log).
                let excerpt = replies
                    .as_deref()
                    .and_then(|r| serve::eval_session::prompt_excerpt_for_place(r, &event.session_id, &t));
                match excerpt {
                    Some(e) => format!("{shown} - \"{e}\""),
                    None => shown,
                }
            }
            None => model::store::FIRED_WITHOUT_TRIGGER.to_string(),
        };
        let who = if session.is_none() { format!(" (session {})", event.session_id) } else { String::new() };
        out.push_str(&format!("\n- {at}{who}: {place}"));
    }
    out
}

/// A write that REFUSED on the gate's own grounds, as the reply - the same
/// words the store gives (`REFUSED: <problem>. Fix: <fix>`), with the scope
/// list when the refusal is the missing-scope one.
pub(crate) fn gate_refusal(refusal: model::Refusal, store: &EventStore) -> String {
    with_scope_menu(format!("REFUSED: {}", model::store::WriteError::Refused(refusal)), store)
}

/// `item` with its project put through the one normalisation every write
/// applies, so a pure gate run here judges exactly what the store would.
pub(crate) fn normalized_item(item: &Item) -> Item {
    let mut out = item.clone();
    out.project = model::normalize::normalize_project(out.project.as_deref());
    out
}

/// The `because` an unpin carries: removing the Always binding from a rule
/// that can refuse (or is marked expensive) is a weakening the store asks a
/// reason for, and this tool exists to do exactly that one thing - so the
/// reason is the tool's own, written into the item's history.
///
/// THE FILING CONTEXT of a write that files an evaluation report (
/// K21, F2), or the refusal of one that cannot count. `before` is the head a
/// revise replaces (`None` for a remember); `att` is the call's own stamp.
///
/// `Ok(None)`: this write files nothing (it is no evaluation report, or a
/// revise of one that was filed before). Otherwise, in order:
/// - the call is a side door (`att.inflight`: no tool call id in its `_meta`,
///   no session for this server, or the session's transcript holds that id
///   under another tool or other arguments): refused, with the why;
/// - this server's session has no evaluation of the report's project open in
///   the log: refused - there is nothing to file;
/// - an item on the evaluation's frozen lists was written in its window
///   outside an attested THOR call of it (D10): the start record is closed as
///   void right here (`serve::eval_session::void`), and the filing refused;
/// - else the context: what the writer saw of the call
///   line not on disk yet is never a refusal) and the open start record.
///
/// No wait and no "try again": the filing call's own result and hook
/// attachment cannot exist while it runs, so the writer never asks for them.
/// The Stop hook is the authority on the call itself.
pub(crate) fn filing_context(
    store: &mut EventStore,
    item: &Item,
    before: Option<&Item>,
    stamp: &Stamp,
    att: &model::store::Att,
) -> Result<Option<model::store::FilingContext>, String> {
    let files = match before {
        None => model::gate::is_evaluation_report(item),
        Some(before) => model::gate::newly_filed_as_evaluation(&normalized_item(before), &normalized_item(item)),
    };
    if !files {
        return Ok(None);
    }
    let sentence = |refusal: model::Refusal| model::store::refusal_sentence(&refusal);
    let inflight = att.inflight.as_deref().unwrap_or(model::store::INFLIGHT_SIDE_DOOR);
    if inflight == model::store::INFLIGHT_SIDE_DOOR {
        let why = att.side_door.as_deref().unwrap_or("the call carries no sign of a Claude Code tool call");
        return Err(sentence(model::store::unattested_filing_refusal(why)));
    }
    let project = normalized_item(item).project;
    let (Some(session), Some(project)) = (stamp.session.as_deref(), project.as_deref()) else {
        return Err(sentence(model::store::unattested_filing_refusal("this server knows no Claude Code session or the report names no project")));
    };
    // The rule writes of this turn that are already fully in the transcript are
    // attested now, so settling rules does not cost a turn end.
    // Anything not decidable yet is left to the Stop, as before.
    serve::attest::attest_finished_writes(store, session);
    let Some(start) = model::store::open_evaluation_start(store, session, project) else {
        return Err(sentence(model::store::no_open_evaluation_refusal(store, session, project)));
    };
    // What the owner said: when the session's own transcript shows it printed
    // the list after the start, THOR writes that down on the log, where the
    // gate and the machine section read it.
    serve::said::record_print_evidence(store, serve::claude_dirs::projects_dir().as_deref(), &start);
    if before.is_none() {
        // A NEW filing under an id that already holds an earlier evaluation's
        // report would overwrite it and never close this evaluation.
        let date = serve::eval_session::started_on(&start.frozen);
        if let Some(taken) = model::store::report_id_taken_refusal(store, &start, &normalized_item(item).id, &date) {
            return Err(sentence(taken));
        }
    }
    let frozen_writes = model::store::frozen_writes_in_window(store, &start, None)
        .map_err(|error| format!("THOR could not read the log to check what changed during the evaluation, so the report was not filed: {error}"))?;
    if let Some(outside) = frozen_writes.outside.into_iter().next() {
        serve::eval_session::void(store, &start, &outside);
        return Err(sentence(model::store::changed_behind_refusal(&outside)));
    }
    // A report of an evaluation with something to do must carry a `THOR-CHANGE:` line.
    let required = !serve::eval_session::nothing_to_do(&start.frozen);
    Ok(model::store::FilingContext::new(inflight, start).map(|ctx| ctx.requiring_thor_change(required)))
}

/// The lines a filed evaluation report's receipt carries: a summary of the
/// machine section THOR wrote above the writer's text, and how much stays
/// owed store-wide - so a report that files is never read as "the debt is
/// paid". Empty for every other write (`ctx` is `None`).
pub(crate) fn evaluation_receipt(store: &EventStore, item: &Item, ctx: Option<&model::store::FilingContext>, event_seq: i64) -> String {
    let Some(ctx) = ctx else { return String::new() };
    let stored = model::store::show(store, &item.id).ok();
    let filed_seq = stored
        .as_ref()
        .and_then(|stored| model::gate::machine_section_range(&stored.text))
        .map_or(event_seq - 1, |(_, filed)| filed);
    // The section itself, in full: the health line, the refusal outcomes and the
    // dispute lines are in it, and the receipt's counts leave them out.
    let section = stored
        .as_ref()
        .and_then(|stored| model::gate::machine_block(&stored.text))
        .map(|block| {
            format!(
                "\nTHOR's machine section of this report, in full (read it now: you cannot edit it; revise only your own text \
                 below it, if that is needed):\n{block}"
            )
        })
        .unwrap_or_default();
    let m = model::store::machine_section_summary(store, &ctx.start, filed_seq);
    // The ONE count the ask at the end of a turn and doctor use too
    // 5, D4: three counts, 13 / 140 / 13, because one of them ran an older fold).
    let (_, store_wide) = serve::usefulness::judgement_debt_counts(store, item.project.as_deref());
    // Over the owner's budget of open points: said here too.
    let queue = item.project.as_deref().and_then(|p| match model::store::owner_queue(store, p) {
        Ok(queue) => model::store::owner_queue_banner(p, queue.len()).map(|line| format!("\n{line}")),
        Err(error) => Some(format!("\nThe owner queue could not be checked: the log cannot be read ({error}).")),
    });
    let queue = queue.unwrap_or_default();
    let weakened = match m.checks_weakened {
        0 => String::new(),
        n => format!(
            "\ncheck weakened: {n} rule(s) had a check cleared, moved or changed in the window - the machine section lists \
             each one with its reason, for the owner."
        ),
    };
    format!(
        "\nmachine section: THOR wrote it above your text, from its log (seq {} to {}); it cannot be edited.\
         \njudgement: this evaluation's list (fixed at log position {}) held {} item(s): {} useful, {} noise, {} skipped \
         as not judgeable here, {} retracted or taken off the rule track, {} pinned. {store_wide} item(s) stay owed \
         store-wide for this project (all sessions, a different count from this evaluation's list) - doctor names them.\
         \nteeth: {} rule(s) on the frozen batch and A4 list, all settled.\
         \nside doors: {} write(s) in the window outside an attested THOR call, {} still to be checked.{weakened}\
         \nTHOR checks this filing call against the session's transcript when the turn ends.{queue}{section}",
        m.started_seq,
        m.filed_seq,
        m.started_seq,
        m.listed,
        m.useful,
        m.noise,
        m.skipped,
        m.gone,
        m.pinned,
        m.teeth_listed,
        m.side_doors,
        m.unverified
    )
}

/// A remember call's item, exactly as `remember` writes it (before its
/// trial). The one place it is built, shared with a replica's on-the-spot
/// check.
pub(crate) fn remembered_item(args: &RememberArgs) -> Result<Item, String> {
    let kind = Kind::from_str(&args.kind).map_err(|e| format!("invalid 'kind': {e}"))?;
    let severity = match args.severity.as_deref() {
        None => None,
        Some(v) => Some(Severity::from_str(v).map_err(|e| format!("invalid 'severity': {e}"))?),
    };
    let bindings = build_bindings(&args.moments, &args.targets, args.always).map_err(|e| format!("invalid binding: {e}"))?;
    let check = model::gate::build_check_exempt(
        args.check_kind.as_deref(),
        args.check_path.clone(),
        args.check_literal.clone(),
        args.check_literals.clone(),
        args.check_exempt.clone(),
    )
    .map_err(|e| format!("invalid check: {e}"))?;
    Ok(Item {
        id: args.id.clone(),
        kind,
        text: args.text.clone(),
        bindings,
        severity,
        project: args.project.clone(),
        tags: args.tags.clone(),
        expires: args.expires.clone(),
        key: args.key.clone(),
        falsifier: args.falsifier.clone(),
        check,
    })
}
