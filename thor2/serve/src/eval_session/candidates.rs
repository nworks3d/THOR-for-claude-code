use super::*;

/// What one machine pass hands back for the batch record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passed {
    /// The frozen batch: the first `EVALUATION_TEETH_BATCH` rules that need
    /// the agent for anything but the A4 naming.
    pub batch: Vec<String>,
    /// How many more need the agent the same way and wait for a later start.
    pub batch_later: usize,
    /// The A4 list: the first `EVALUATION_A4_LIST` rules whose check bites
    /// and whose text only has to name the literal.
    pub a4_list: Vec<String>,
    pub machine: MachinePass,
}

/// One old rule the pass will try.
pub(crate) struct Candidate {
    pub(crate) id: String,
    /// A note that keeps a pending check.
    pub(crate) pending: bool,
    /// A rule-track contains check tried again: its verdict stands
    /// unless this pass finds otherwise.
    pub(crate) retry: bool,
    /// The rule's verdict was decided by an older matcher revision (or one
    /// that recorded none): this build tries it again, and writes only what
    /// is not a demotion.
    pub(crate) matcher: bool,
    /// The rule belongs to no project (it applies to every one).
    pub(crate) projectless: bool,
}

/// The seq of the last write of `id` (create, revise, resolve, move).
pub(crate) fn last_write(store: &EventStore, id: &str) -> i64 {
    let writes = [EventKind::FactCreated, EventKind::FactRevised, EventKind::FactResolved, EventKind::FactReprojected];
    store
        .get_events_by_entity(id)
        .ok()
        .and_then(|events| events.iter().filter(|e| writes.contains(&e.kind)).map(|e| e.seq).max())
        .unwrap_or(i64::MAX)
}

/// Every old rule this pass tries, in the order it tries them: what the
/// previous start did not reach first (in the order it left them), then the
/// rules with no verdict that fired since the previous report, then the notes
/// that keep a pending check, then the rest - rules with no verdict that did
/// not fire, rules a blocker holds, and rule-track contains checks that have
/// to be tried again - each group oldest write first.
pub(crate) fn candidates(store: &EventStore, project: &str, start: &EvaluationStart, compared: &HashSet<String>) -> anyhow::Result<Vec<Candidate>> {
    let live: Vec<crate::live::LiveItem> = crate::live::live_items(store)?
        .into_iter()
        .filter(|li| li.item.kind.can_fire() && project::applies_to(li.item.project.as_deref(), Some(project)))
        // The tidy step's own pinned note is held and settled by its own Stop
        // hold (`order_debt`); the write gate refuses the machine's trial
        // write on it until then, so it never belongs on an evaluation's
        // batch, and never holds an evaluation report.
        .filter(|li| li.id != model::store::ORDER_NOTE_ID)
        .collect();
    let fired: HashSet<String> = store
        .events_of_kinds(&[EventKind::ItemServed], start.frozen.prev_report_seq)
        .map(|events| events.into_iter().filter(|e| e.seq <= start.frozen.started_seq).map(|e| e.entity_id).collect())
        .unwrap_or_default();
    // The current blob of every file a contains check of this project reads,
    // from one git call - what tells a changed file from an untouched one.
    let root = project::registered_checkout(store, Some(project)).ok();
    let own = |item: &Item| model::normalize::normalize_project(item.project.as_deref()).as_deref() == Some(project);
    let mut paths: Vec<String> = live
        .iter()
        .filter(|li| own(&li.item))
        .filter_map(|li| match &li.item.check {
            Some(Check::Contains { path, .. }) => Some(path.clone()),
            _ => None,
        })
        .collect();
    paths.sort();
    paths.dedup();
    let blobs = root.as_ref().map(|root| teeth::blob_hashes(root, &paths)).unwrap_or_default();

    // (group, last write, candidate)
    let mut found: Vec<(u8, i64, Candidate)> = Vec::new();
    for li in live {
        let (group, pending, retry, matcher) = match model::store::settlement(store, &li.id, None) {
            Settlement::Owed { .. } => (if fired.contains(&li.id) { 0 } else { 2 }, false, false, false),
            Settlement::Settled(Settled::Blocked(_)) => (2, false, false, false),
            Settlement::Settled(Settled::Note { pending: Some(_), .. }) => (1, true, false, false),
            Settlement::Settled(Settled::Rule { .. }) => {
                let due = own(&li.item)
                    && root.as_ref().is_some_and(|root| teeth::contains_retry_due(store, &li.id, &li.item, root, &blobs).is_some());
                let stale = teeth::decided_by_older_matcher(store, &li.id) && !compared.contains(&li.id);
                if !due && !stale {
                    continue;
                }
                (if due { 2 } else { 3 }, false, due, stale)
            }
            // A note with nothing pending, decided by an older matcher: a
            // newer one may find that a tooth bites after all.
            Settlement::Settled(Settled::Note { .. }) if teeth::decided_by_older_matcher(store, &li.id) && !compared.contains(&li.id) => {
                (3, false, false, true)
            }
            Settlement::Settled(_) => continue,
        };
        let key = last_write(store, &li.id);
        found.push((group, key, Candidate { projectless: li.item.project.is_none(), id: li.id, pending, retry, matcher }));
    }
    let left_over: Vec<String> = model::store::previous_evaluation_start(store, project, start.seq)
        .and_then(|previous| previous.frozen.machine)
        .map(|machine| machine.not_reached_ids)
        .unwrap_or_default();
    let place = |id: &str| left_over.iter().position(|left| left == id);
    found.sort_by(|a, b| {
        let (pa, pb) = (place(&a.2.id), place(&b.2.id));
        match (pa, pb) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then_with(|| a.2.id.cmp(&b.2.id)),
        }
    });
    Ok(found.into_iter().map(|(_, _, candidate)| candidate).collect())
}

/// The exact call the agent runs for a rule that needs it for anything but
/// the A4 naming: a revise carrying the change its line names, which THOR's
/// trial then tries as it is written. A bare `revise(id)` changes nothing a
/// trial reads, so it is never the call. The `because` is in the shape because
/// the gate asks for one whenever the fix narrows the text (takes a quoted
/// form out of it), moves or clears the check, lowers the severity or drops an
/// anchor.
pub(crate) fn agent_call(id: &str) -> String {
    format!(
        "mcp__thor__revise(id: \"{id}\", <the change its line names>, because: \"<needed when the change takes a quoted \
         form out of the text or weakens the rule: why, {}+ characters>\")",
        model::store::DISPUTE_REASON_MIN_CHARS
    )
}

/// The call for exit (b) of a DEMOTION: the revise THOR's trial accepts, which
/// rewords the text to name only the forms the check catches, narrows the
/// check to those literals, and says why. Naming the literals and a reason is
/// what makes it a change a trial reads (taking a quoted form out of the text
/// is a weakening that needs a `because`). `refused` is what the trial
/// refused; with none, or a check that is not a forbidden command check, the
/// agent's own words stand where THOR cannot know them.
pub(crate) fn demotion_call(id: &str, head: Option<&model::item::Item>, refused: &[String]) -> String {
    let because = format!(
        "because: \"<why the rule now names only the forms its check catches - at least {} characters>\"",
        model::store::DISPUTE_REASON_MIN_CHARS
    );
    let forbidden = matches!(head.and_then(|item| item.check.as_ref()), Some(model::item::Check::Forbidden { .. }));
    if !forbidden {
        return format!(
            "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so its check bites again - the anchor, the literals or the \
             words the text names>\", {because})"
        );
    }
    let (named, literals) = if refused.is_empty() {
        ("the forms the check really catches".to_string(), "\"<the forms the check really catches>\"".to_string())
    } else {
        (
            refused.iter().map(|l| format!("'{}'", model::gate::shown_literal(l))).collect::<Vec<_>>().join(" and "),
            refused.iter().map(|l| model::store::ascii_json(l)).collect::<Vec<_>>().join(", "),
        )
    };
    format!(
        "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names only these forms: {named}>\", check_kind: \"forbidden\", \
         check_literals: [{literals}], {because})"
    )
}

/// The exact call for a rule whose check bites and whose text only has to
/// name the check's literal (A4).
pub(crate) fn a4_call(store: &EventStore, id: &str) -> String {
    let unnamed = model::store::show(store, id).map(|item| model::gate::unnamed_literals(&item)).unwrap_or_default();
    let literals = unnamed.iter().map(|l| format!("'{}'", model::gate::shown_literal(l))).collect::<Vec<_>>().join(" and ");
    let naming = if literals.is_empty() { "the literal of its check".to_string() } else { literals };
    format!("mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded so it names {naming}>\")")
}

/// THE STILL-OWED ANSWER to a write that changed nothing. A bare
/// `revise(id)` on a rule that an open evaluation owes on its batch or its A4
/// list changes nothing a trial reads, so the trial runs none and the reply
/// must not read "teeth unchanged" as if the rule were settled. This says
/// plainly that it is NOT, and prints the line the start note shows for it
/// with its exits (a demotion's two exits, a batch item's fix and call).
/// `None` when no open evaluation of the item's project owes it.
pub fn still_owed(store: &EventStore, item: &Item) -> anyhow::Result<Option<String>> {
    let Some(project) = model::normalize::normalize_project(item.project.as_deref()) else { return Ok(None) };
    let now = crate::time::now_unix();
    for start in model::store::open_evaluation_starts_of_project(store, &project, now) {
        let owed = model::store::evaluation_frozen_batch_owed(store, &start)?;
        if !owed.iter().any(|(id, _)| id == &item.id) {
            continue;
        }
        let line = start.frozen.machine.as_ref().and_then(|m| m.items.iter().find(|i| i.id == item.id));
        let why = line.map(|i| i.detail.trim_end_matches('.').to_string()).unwrap_or_default();
        let call = line.and_then(|i| i.call.clone()).unwrap_or_else(|| agent_call(&item.id));
        return Ok(Some(format!(
            "NOTHING WAS SETTLED, '{id}' IS STILL OWED: this call changed nothing a trial reads, so it is still on the batch of the evaluation started at log position {n} (THOR's record '{record}'). What its line says: {why}. The call that settles it: {call}",
            id = item.id,
            n = start.frozen.started_seq,
            record = start.id
        )));
    }
    Ok(None)
}

pub(crate) fn machine_item(id: &str, outcome: MachineOutcome, detail: String) -> MachineItem {
    MachineItem { id: id.to_string(), outcome, detail, call: None, blocker: None, seq: None }
}

/// Try one old rule and do with it what the machine can: write a rule or a
/// note as `teeth-eval`, or say who has to act.
pub(crate) fn try_one(store: &mut EventStore, db: Option<&Path>, candidate: &Candidate, corpus: &Corpus, compared: &mut HashSet<String>) -> MachineItem {
    let id = candidate.id.as_str();
    let needs_agent = |why: String| MachineItem { call: Some(agent_call(id)), ..machine_item(id, MachineOutcome::NeedsAgent, why) };
    // What the rule holds now, read before anything is written: a rule an
    // older matcher decided is compared with it.
    let held = candidate.matcher.then(|| (model::store::current_verdict(store, id), teeth::decided_by(store, id).flatten()));
    let tried = match teeth::retest(store, db, id, corpus) {
        Ok(tried) => tried,
        Err(why) => return needs_agent(why),
    };
    let first_line = tried.lines.first().cloned().unwrap_or_default();
    let change = held.as_ref().and_then(|(old, _)| teeth::change_of(old, &tried.outcome));
    // A DEMOTION IS NEVER APPLIED BY THE MACHINE. A rule that bit when an
    // older matcher tried it and that this build would make a note keeps its
    // tooth until the agent decides, by one of two exits that both settle it:
    // (a) accept the demotion with the retest command, (b) narrow the rule so
    // its check bites again. The agent decides - a bare `revise(id)` is
    // neither (it changes nothing a trial reads), so it is never the call.
    if let (Some(Change::Demote), Maintenance::Note { because }) = (change, &tried.outcome) {
        let then = held.and_then(|(_, rev)| rev).map_or("a build that recorded no matcher".to_string(), |rev| format!("matcher {rev}"));
        let accept = format!("{} --apply", model::store::retest_command_for(db, id));
        let detail = format!(
            "DEMOTION, nothing written: it bit when {then} tried it, and this build (matcher {}) would make it a note - {because}. \
             TWO EXITS, decide after opening the rule (mcp__thor__get) and the file or command it is about. (a) ACCEPT, only \
             when no wording or anchor can make the check bite: run {accept} (it writes the note and nothing else; your report \
             says you accepted it and why). (b) KEEP THE TOOTH: send the Call below with the text reworded to name only the \
             forms the check really catches and a reason of at least {} characters. Done when the command ran or THOR \
             accepted the Call",
            teeth::matcher_rev(),
            model::store::DISPUTE_REASON_MIN_CHARS
        );
        let head = model::store::show(store, id).ok();
    let (refused, _) = head.as_ref().map(|item| teeth::literals_by_outcome(item, &tried.attempts)).unwrap_or_default();
        let narrowing = demotion_call(id, head.as_ref(), &refused);
        return MachineItem { call: Some(narrowing), ..machine_item(id, MachineOutcome::NeedsAgent, detail) };
    }
    match &tried.outcome {
        // A note whose pending check cannot be tried yet is still a note
        // (K20): it is settled, nothing holds it, and it gets no open point -
        // its check is hung by a later start, once it can be tried and bites.
        Maintenance::Blocked(blocker) if candidate.pending => {
            machine_item(id, MachineOutcome::PendingKept, format!("its pending check still cannot be tried: {blocker}"))
        }
        Maintenance::Blocked(blocker) => MachineItem {
            blocker: Some(MachineBlocker::of(blocker)),
            ..machine_item(id, MachineOutcome::Blocked, format!("blocked: {blocker}"))
        },
        Maintenance::NeedsAgent(why) if tried.a4_only => {
            // The room the rewording has: field case five
            // appends refused for running past the limit, never retried.
            let used = model::store::show(store, id).map(|item| item.text.chars().count()).unwrap_or(0);
            let max = model::gate::MAX_TEXT_CHARS;
            let detail = format!(
                "{why} - text budget: {} of {max} characters left (the text is {used} now), so reword rather than append",
                max.saturating_sub(used)
            );
            MachineItem { call: Some(a4_call(store, id)), ..machine_item(id, MachineOutcome::A4Only, detail) }
        }
        Maintenance::NeedsAgent(why) => needs_agent(why.clone()),
        Maintenance::Rule { .. } | Maintenance::Note { .. } => {
            let note = matches!(tried.outcome, Maintenance::Note { .. });
            let detail = match &tried.outcome {
                Maintenance::Note { because } => because.clone(),
                _ => first_line,
            };
            if tried.write.is_none() {
                // A note whose pending check is still not a working tooth.
                return machine_item(id, MachineOutcome::PendingKept, detail);
            }
            // A rule tried again and found as before is left alone, not
            // rewritten. When it was tried because an older matcher decided
            // it, THIS build's revision is remembered beside the store
            // (`teeth::read_matcher_tried`) instead of in the log: a stamp
            // written to every unchanged rule would cost one `fact_revised`
            // per rule after every edit to the matcher sources.
            let stamp_only = candidate.matcher && change == Some(Change::Unchanged);
            if (candidate.retry || stamp_only) && teeth::same_as_current_record(store, &tried) {
                if stamp_only {
                    compared.insert(id.to_string());
                }
                return machine_item(id, MachineOutcome::Unchanged, detail);
            }
            // Every verdict is written as `teeth-eval`, but one: an old
            // contains check counted as a tooth although its text does not
            // name it. The owner's decision lets only THOR's retest
            // write that mark, and the store refuses it from every other
            // name - the pass runs that very retest, so it writes that one
            // verdict as `retest`.
            let written = if teeth::is_old_stock_verdict(&tried) {
                teeth::apply_as_retest(store, &tried)
            } else {
                teeth::apply(store, &tried, teeth_eval())
            };
            match written {
                Ok(event) => {
                    let outcome = match (note, candidate.pending) {
                        (true, _) => MachineOutcome::Note,
                        (false, true) => MachineOutcome::PendingHung,
                        (false, false) => MachineOutcome::Rule,
                    };
                    // Tried again by this matcher and the same kind of verdict:
                    // only its record was refreshed.
                    let outcome = if change == Some(Change::Unchanged) { MachineOutcome::Unchanged } else { outcome };
                    MachineItem { seq: Some(event.seq), ..machine_item(id, outcome, detail) }
                }
                // Changed while it was being tried: nothing was written, and
                // the next start tries it as it then stands.
                Err(ApplyError::Moved(why)) => machine_item(id, MachineOutcome::Unchanged, why),
                Err(ApplyError::NeedsAgent(why)) | Err(ApplyError::Store(why)) | Err(ApplyError::Nothing(why)) => needs_agent(why),
            }
        }
    }
}
