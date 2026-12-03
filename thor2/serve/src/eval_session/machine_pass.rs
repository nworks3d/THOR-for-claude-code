use super::*;

/// THOR's machine pass for one evaluation start (see this module's doc
/// comment): the project's old rules, tried one by one until `deadline`.
///
/// Writes as it goes: a rule or a note it decides (one `fact_revised` each,
/// as `teeth-eval`), and THOR's own open points (as `eval-machine`) - one per
/// subject a blocker holds, closed with a derived reason once the blocker no
/// longer holds. It never writes the batch record: `decide` does, from what
/// this returns. `box_secs` is only recorded.
pub fn machine_pass(store: &mut EventStore, project: &str, start: &EvaluationStart, deadline: Instant, box_secs: u64) -> anyhow::Result<Passed> {
    machine_pass_until(store, project, start, box_secs, &mut |_| Instant::now() >= deadline)
}

/// `machine_pass`, ending where `stop` says (see `decide_until`).
pub(crate) fn machine_pass_until(
    store: &mut EventStore,
    project: &str,
    start: &EvaluationStart,
    box_secs: u64,
    stop: &mut dyn FnMut(usize) -> bool,
) -> anyhow::Result<Passed> {
    let db = store.path();
    let session = start.frozen.session.clone();
    let corpus = Corpus::load(store);
    crate::trace::point("pass: corpus loaded");
    let mut compared = db.as_deref().map(teeth::read_matcher_tried).unwrap_or_default();
    let compared_before = compared.len();
    let order = candidates(store, project, start, &compared)?;
    crate::trace::point("pass: candidates listed");
    let mut machine = MachinePass { box_secs, ..MachinePass::default() };
    for (place, candidate) in order.iter().enumerate() {
        if stop(place) {
            machine.not_reached_ids = order[place..].iter().map(|c| c.id.clone()).collect();
            break;
        }
        machine.items.push(try_one(store, db.as_deref(), candidate, &corpus, &mut compared));
        if candidate.projectless {
            machine.projectless += 1;
        }
    }
    machine.not_reached = machine.not_reached_ids.len();
    crate::trace::point("pass: rules tried");
    if let (Some(db), true) = (db.as_deref(), compared.len() != compared_before) {
        teeth::write_matcher_tried(db, &compared);
    }
    let count = |machine: &MachinePass, outcome: MachineOutcome| machine.items.iter().filter(|i| i.outcome == outcome).count();
    machine.bites = count(&machine, MachineOutcome::Rule);
    machine.notes = count(&machine, MachineOutcome::Note);
    machine.pending_hung = count(&machine, MachineOutcome::PendingHung);
    machine.blocked = count(&machine, MachineOutcome::Blocked);
    machine.needs_agent = count(&machine, MachineOutcome::NeedsAgent);
    machine.a4_only = count(&machine, MachineOutcome::A4Only);

    // THOR's own open points: one per subject a blocker holds, naming the
    // rules it holds.
    let mut held: Vec<(Blocker, Vec<String>)> = Vec::new();
    for item in &machine.items {
        let Some(blocker) = item.blocker.as_ref().map(MachineBlocker::to_blocker) else { continue };
        match held.iter_mut().find(|(b, _)| *b == blocker) {
            Some((_, rules)) => rules.push(item.id.clone()),
            None => held.push((blocker, vec![item.id.clone()])),
        }
    }
    let reached_all = machine.not_reached == 0;
    for (blocker, rules) in &held {
        // THE OWNER QUEUE: a subject a valid evaluation already
        // filed past, still blocked now, is the owner's to decide - the
        // point says so, naming every carrying session with its date.
        let carried_by = model::store::carriers_of(store, project, blocker.subject(), i64::MAX);
        let text = point_text(store, project, blocker, rules, reached_all, &carried_by);
        // A point that could not be written is not live, so it is not listed as one; the next
        // start writes it again.
        if let Err(e) = model::store::write_machine_point(store, eval_machine(), &session, project, blocker, &text) {
            eprintln!("THOR: the open point of '{project}' could not be written: {e:?}");
            continue;
        }
        machine.points.push(MachinePoint {
            id: model::store::machine_point_id(project, blocker),
            blocker: MachineBlocker::of(blocker),
            rules: rules.clone(),
            carried_by,
        });
    }
    // A point of an earlier start that this pass found no rule blocked by:
    // closed when its blocker no longer holds, kept when it does (the pass
    // may not have reached its rules). The project's own points, and THOR's
    // store-wide one for the rules with no project.
    let earlier: Vec<model::store::OpenPoint> = model::store::open_points(store, Some(project))?
        .into_iter()
        .chain(model::store::open_points(store, None)?)
        .filter(|p| p.machine)
        .collect();
    for point in earlier {
        if machine.points.iter().any(|p| p.id == point.id) {
            continue;
        }
        let (Some(code), Some(subject)) = (point.blocker.clone(), point.subject.clone()) else { continue };
        let blocker = MachineBlocker { code, subject };
        // A per-project point for the rules with no project, the shape the
        // build wrote: the one store-wide point replaces it.
        if blocker.to_blocker().is_global_rules() && point.id != model::store::GLOBAL_RULES_POINT_ID {
            let reason = format!("replaced by THOR's one store-wide point '{}'", model::store::GLOBAL_RULES_POINT_ID);
            if model::store::retract_machine_point(store, eval_machine(), &session, &point.id, &reason).is_ok() {
                machine.points_closed.push((point.id, reason));
            }
            continue;
        }
        match lifted(store, project, &blocker.to_blocker()) {
            Some(reason) => {
                if model::store::retract_machine_point(store, eval_machine(), &session, &point.id, &reason).is_ok() {
                    machine.points_closed.push((point.id, reason));
                }
            }
            None => {
                let carried_by = model::store::carriers_of(store, project, &blocker.subject, i64::MAX);
                machine.points.push(MachinePoint { id: point.id, blocker, rules: Vec::new(), carried_by })
            }
        }
    }

    // THE DISPUTES TO VERIFY: every unanswered dispute written since the
    // project's previous report, or left over from the previous list, capped
    // like the batch. The rest are named so the next start lists them first.
    let carried = model::store::previous_evaluation_start(store, project, start.seq)
        .and_then(|previous| previous.frozen.machine)
        .map(|previous| previous.disputes_later_ids)
        .unwrap_or_default();
    let disputes = model::store::unverified_disputes(store, project, start.frozen.prev_report_seq, &carried)?;
    crate::trace::point("pass: disputes read");
    machine.disputes_later_ids = disputes.iter().skip(model::store::EVALUATION_DISPUTE_LIST).map(|d| d.id.clone()).collect();
    machine.disputes = disputes.into_iter().take(model::store::EVALUATION_DISPUTE_LIST).collect();

    // THOR'S HEALTH AND THE REFUSAL OUTCOMES known at the start, frozen here so
    // the start note shows them and the agent can act before it files.
    // A failure recorded before THOR classified them is asked of its
    // transcript again, so a sleep is not listed as THOR's.
    let host_wide = crate::attest::host_wide_recorded_faults(
        store,
        start.frozen.prev_report_seq,
        start.frozen.started_seq,
        crate::claude_dirs::projects_dir().as_deref(),
        &crate::hook_faults::machine_was_stopping_near,
    );
    crate::trace::point("pass: transcript faults read");
    machine.signals = Some(model::store::signals_so_far_of(
        store,
        Some(project),
        start.frozen.prev_report_seq,
        start.frozen.started_seq,
        &host_wide,
    ));

    crate::trace::point("pass: signals computed");
    // THE FALSE-BLOCK SWEEP (`crate::sweep`): the rules that would refuse real
    // calls of the last 30 days that ran fine, from a short incremental pass
    // over the record of real calls (what it does not reach, the next start,
    // doctor or `serve sweep` carries on). Frozen with the signals. The
    // proxy above cannot see a false block that was walked around without
    // weakening the rule, so its line says where this one is.
    if let Some(signals) = machine.signals.as_mut() {
        let (hits, more, covered) = crate::sweep::for_evaluation(store, sweep_budget());
        signals.sweep = hits;
        signals.sweep_more = more;
        signals.sweep_partial = !covered.complete;
        if let Some(clause) = crate::sweep::proxy_clause(&signals.sweep, signals.sweep_more) {
            signals.refusals.push(' ');
            signals.refusals.push_str(&clause);
        }
    }

    crate::trace::point("pass: sweep done");
    // WHAT A RULE LET THROUGH ON THE OWNER'S OWN WORDS (`crate::owner_asked`) since the previous
    // report, every project's: the list is the owner's protection, so the first evaluation
    // after one shows it, the newest first.
    if let Some(signals) = machine.signals.as_mut() {
        let mut passes = crate::owner_asked::passes(store, start.frozen.prev_report_seq, start.frozen.started_seq);
        passes.reverse();
        signals.owner_asked_more = passes.len().saturating_sub(model::store::OWNER_ASKED_LISTED);
        signals.owner_asked = passes.iter().take(model::store::OWNER_ASKED_LISTED).map(crate::owner_asked::line).collect();
    }

    crate::trace::point("pass: owner asked read");
    let of = |outcome: MachineOutcome| -> Vec<String> {
        machine.items.iter().filter(|i| i.outcome == outcome).map(|i| i.id.clone()).collect()
    };
    let needing = of(MachineOutcome::NeedsAgent);
    let naming = of(MachineOutcome::A4Only);
    let batch: Vec<String> = needing.iter().take(model::store::EVALUATION_TEETH_BATCH).cloned().collect();
    let a4_list: Vec<String> = naming.iter().take(model::store::EVALUATION_A4_LIST).cloned().collect();
    Ok(Passed { batch_later: needing.len() - batch.len(), batch, a4_list, machine })
}
