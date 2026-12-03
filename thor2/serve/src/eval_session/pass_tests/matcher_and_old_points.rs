#![cfg(test)]

use super::*;

/// G14.5 (K20): a note that kept its check pending because its project had
/// no working copy - once the project is registered and the file holds the
/// literal, the start hangs the check itself, and lists it as hung.
#[test]
fn a_pending_check_is_hung_when_it_bites() {
    let mut fx = Fx::new();
    let item = rule("g-rule", "Keep `x marks it` in README.md.", vec![path("README.md")], contains("README.md", "x marks it"), Some("gamma"));
    // Written from a session in another project: a note, the check pending.
    let corpus = Corpus::load(&fx.store);
    let session = teeth::SessionCtx { own_checkout: None, own_project: Some("alpha".to_string()), session_id: Some(S1.to_string()) };
    let tried = {
        let env = teeth::Env { store: &fx.store, db: Some(&fx.db) };
        let root = project::registered_checkout(&fx.store, item.project.as_deref());
        let write = teeth::Write { item: &item, before: None, because: None, parent_rev: None };
        teeth::trial(&env, &write, &root, &session, &corpus, &teeth::Disputes::default(), &[])
    };
    let stored = teeth::stored_item(&item, &tried).unwrap();
    model::store::declare_in_scoped(&mut fx.store, "s", "l", "a", &stored, None, None, tried.record.as_ref(), None).unwrap();
    assert_eq!(
        model::store::settlement(&fx.store, "g-rule", None),
        Settlement::Settled(Settled::Note { pending: Some(PendingWhy::NoWorkingCopy), by_dispute: false })
    );

    // Still unregistered: the note stays a note, held by nothing.
    let first = fx.start(S1, "gamma");
    assert_eq!(first.frozen.machine.as_ref().unwrap().pending_hung, 0);
    assert_eq!(outcome_of(&first, "g-rule"), MachineOutcome::PendingKept);
    assert_eq!(first.frozen.machine.as_ref().unwrap().blocked, 0, "a note is settled: no blocker holds it");
    assert!(model::store::open_points(&fx.store, Some("gamma")).unwrap().is_empty(), "and it gets no open point");
    assert_eq!(model::store::show(&fx.store, "g-rule").unwrap().check, None);

    let gamma = fx.checkout("gamma", &[("README.md", "x marks it\n")], true);
    fx.register("gamma", &gamma);
    let second = fx.start(S2, "gamma");
    assert_eq!(outcome_of(&second, "g-rule"), MachineOutcome::PendingHung);
    assert_eq!(second.frozen.machine.as_ref().unwrap().pending_hung, 1);
    let now = model::store::show(&fx.store, "g-rule").unwrap();
    assert_eq!(now.check, item.check, "the machine hangs the author's own check");
    assert_eq!(fx.machine_writes("g-rule").len(), 1, "as teeth-eval");
    assert!(matches!(model::store::current_verdict(&fx.store, "g-rule"), CurrentVerdict::RuleProven | CurrentVerdict::RuleWired));
    assert!(start_note(&second).contains("pending checks hung: 'g-rule'"), "{}", start_note(&second));
}

/// X9: a rule the trial puts on the rule track, at a binding full of heavier
/// rivals - the apply is refused for capacity, nothing is written, and the
/// rule is the agent's ("crowded": fold it, or move it to a narrower anchor).
#[test]
fn a_capacity_refusal_on_apply_needs_the_agent() {
    let mut fx = Fx::new();
    let mut light = rule("light", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("beta"));
    light.severity = None;
    fx.legacy(&light);
    for n in 0..4 {
        fx.legacy(&rule(&format!("heavy-{n}"), &format!("Heavy rival {n} of the push."), vec![cmd("git push")], None, Some("beta")));
    }
    let start = fx.start(S1, "beta");
    let crowded = item_of(&start, "light");
    assert_eq!(crowded.outcome, MachineOutcome::NeedsAgent, "{crowded:?}");
    assert!(crowded.detail.starts_with("crowded at git push: fold this rule into a neighbour"), "{}", crowded.detail);
    assert!(fx.machine_writes("light").is_empty(), "nothing written");
    assert!(start.frozen.batch().contains(&"light".to_string()));
    let call = crowded.call.as_deref().unwrap();
    assert!(call.starts_with("mcp__thor__revise(id: \"light\", <the change its line names>, because: \"<needed when the change takes a quoted"), "{call}");
    assert!(call.contains("20+ characters"), "{call}");
}

/// Q24 at the machine pass: an old contains check whose text does not name
/// its literal, and that bites in the registered working copy, is decided by
/// the machine with the fragment it guards in the record - it is not handed
/// to the agent. The store takes that mark from THOR's retest only, so this
/// one verdict is written as `retest`, not as `teeth-eval`.
#[test]
fn an_old_contains_check_is_decided_by_the_machine() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "keep me\nplain line\n")], true);
    fx.register("beta", &beta);
    fx.legacy(&rule("old", "The notes file keeps its first line.", vec![path("NOTES.md")], contains("NOTES.md", "keep me"), Some("beta")));
    let start = fx.start(S1, "beta");
    assert_eq!(outcome_of(&start, "old"), MachineOutcome::Rule, "{:?}", item_of(&start, "old"));
    assert!(fx.machine_writes("old").is_empty(), "never as teeth-eval: the store refuses the mark from that name");
    let write = fx.events_of("old").into_iter().rev().find(|e| e.actor == "retest").expect("written as THOR's retest");
    assert_eq!(item_of(&start, "old").seq, Some(write.seq));
    let record = model::store::trial_of(&write).unwrap().unwrap();
    assert!(record.fields().a4_old_stock.is_some(), "the record shows the fragment it guards");
    assert!(!model::store::settlement(&fx.store, "old", None).is_owed());
    assert!(model::store::a4_cutoff(&fx.store).is_some(), "and the cutoff is recorded once");
}

/// The full-place point an older build wrote still says the owner
/// decides which fact gives way. The first session start in its project judges
/// it again under the current rule: reworded while a full place of heavier
/// guards still holds a rule, closed once it no longer does - and never touched
/// a second time.
pub(crate) fn old_anchor_full_point(fx: &mut Fx) -> (String, Blocker) {
    let alpha = fx.checkout("alpha", &[("files/PLAN.md", "the plan\n")], true);
    fx.register("alpha", &alpha);
    for id in ["plan-guard-a", "plan-guard-b", "plan-guard-c", "plan-guard-d"] {
        let mut guard = rule(id, &format!("files/PLAN.md keeps `the plan` ({id})."), vec![path("files/PLAN.md")], contains("files/PLAN.md", "the plan"), Some("alpha"));
        guard.severity = Some(model::item::Severity::Costly);
        fx.legacy(&guard);
        crate::teeth::fixture::decide(&mut fx.store, id);
    }
    let project_binding = Binding::Target { kind: TargetKind::Project, value: "alpha".to_string() };
    let orientation = rule("plan-here", "The plan lives in files/PLAN.md of this repo.", vec![project_binding], Some(Check::PathExists { path: "files/PLAN.md".to_string() }), Some("alpha"));
    fx.legacy(&Item { kind: Kind::Orientation, severity: None, ..orientation });
    fx.start(S1, "alpha");
    let blocker = Blocker::AnchorFull { path: "files/PLAN.md".to_string() };
    let id = model::store::machine_point_id("alpha", &blocker);
    let old = "THOR's own open point: files/PLAN.md already holds 4 live fact(s). Nothing needs doing from a session. The owner decides which fact gives way.";
    model::store::write_machine_point(&mut fx.store, eval_machine(), S1, "alpha", &blocker, old).unwrap();
    (id, blocker)
}

#[test]
fn an_old_full_place_point_still_held_is_reworded_at_the_next_session_start() {
    let mut fx = Fx::new();
    let (id, _) = old_anchor_full_point(&mut fx);
    let text_of = |fx: &Fx| model::store::open_points(&fx.store, Some("alpha")).unwrap().into_iter().find(|p| p.id == id).map(|p| p.text);
    assert!(text_of(&fx).unwrap().contains("owner decides which fact gives way"));

    let done = refresh_old_anchor_full_points(&mut fx.store, "alpha").unwrap();
    assert_eq!(done, vec![id.clone()]);
    let text = text_of(&fx).expect("still open: every occupant is a heavier guard");
    assert!(!text.contains("owner decides"), "{text}");
    assert!(text.contains("no fact there honestly gives way") && text.contains("'plan-here'"), "{text}");

    assert!(refresh_old_anchor_full_points(&mut fx.store, "alpha").unwrap().is_empty(), "nothing left to judge the second time");
}

#[test]
fn the_housekeeping_at_a_session_start_carries_no_sessions_id() {
    let mut fx = Fx::new();
    let (id, _) = old_anchor_full_point(&mut fx);
    let before = fx.store.get_all_events().unwrap().len();
    let done = refresh_old_anchor_full_points(&mut fx.store, "alpha").unwrap();
    assert_eq!(done, vec![id]);
    let events = fx.store.get_all_events().unwrap();
    assert!(events.len() > before, "the refresh must have written");
    for event in &events[before..] {
        assert_eq!(event.session_id, MACHINE_SESSION, "seq {} carries a session's id", event.seq);
        assert_ne!(event.session_id, S2);
        assert_eq!(event.actor, "eval-machine");
    }
}

#[test]
fn an_old_full_place_point_whose_place_has_room_is_closed_at_the_next_session_start() {
    let mut fx = Fx::new();
    let (id, _) = old_anchor_full_point(&mut fx);
    model::store::retract(&mut fx.store, "s", "l", "a", "plan-guard-d", "fixture: folded into 'plan-guard-a' about files/PLAN.md", None).unwrap();

    let done = refresh_old_anchor_full_points(&mut fx.store, "alpha").unwrap();
    assert_eq!(done, vec![id.clone()]);
    assert!(!model::store::open_points(&fx.store, Some("alpha")).unwrap().iter().any(|p| p.id == id), "closed: the place has room again");
}

#[test]
fn a_point_written_by_this_build_is_left_alone() {
    let mut fx = Fx::new();
    let (id, blocker) = old_anchor_full_point(&mut fx);
    let fresh = "THOR's own open point: files/PLAN.md holds heavier guards; no fact there honestly gives way.";
    model::store::write_machine_point(&mut fx.store, eval_machine(), S1, "alpha", &blocker, fresh).unwrap();
    assert!(refresh_old_anchor_full_points(&mut fx.store, "alpha").unwrap().is_empty());
    assert!(model::store::open_points(&fx.store, Some("alpha")).unwrap().iter().any(|p| p.id == id && p.text == fresh));
}

// ------------------------------------------- a verdict an older matcher made

/// A rule written straight into the log with a verdict an older build
/// decided: its trial record claims `verdict` and names `matcher_rev` (none
/// for a build that recorded none). The record is spliced in by hand, as an
/// older store holds it.
pub(crate) fn decided_long_ago(fx: &mut Fx, item: &Item, verdict: model::store::RecordedVerdict, matcher_rev: Option<&str>) {
    let fields = model::store::TrialFields {
        v: model::store::TRIAL_RECORD_VERSION,
        fingerprint: model::store::fingerprint(item),
        root: None,
        project: model::normalize::normalize_project(item.project.as_deref()),
        head_commit: None,
        candidates: Vec::new(),
        attempts: Vec::new(),
        corpus: model::store::TrialCorpus { reached: 0, whole_hits: 0, cut: 0, stopped_forcing: Vec::new() },
        clean_failed: Vec::new(),
        disputes: model::store::TrialDisputes { legitimate_calls: Vec::new(), may_change: Vec::new() },
        accept_refusing: Vec::new(),
        history: Vec::new(),
        pending: None,
        a4: Vec::new(),
        verdict,
        evidence: Vec::new(),
        uncommitted: false,
        parent_rev: None,
        file_blob: None,
        a4_old_stock: None,
        unreached: None,
        matcher_rev: matcher_rev.map(str::to_string),
    };
    let body = model::store::canonical_body(item).unwrap();
    let body = format!("{},\"teeth_trial\":{}}}", &body[..body.len() - 1], serde_json::to_string(&fields).unwrap());
    fx.store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap();
}

/// The field case b-559c4de06b30d8d3: a ban whose built forms are only partly
/// refused. The current matcher puts it on the note track.
pub(crate) fn partly_refused_ban(id: &str) -> Item {
    rule(
        id,
        "Never hard-reset the deploy checkouts alpha-dev and beta-prod. Refused: `alpha-dev reset`, `beta-prod reset`, `alpha-dev && git reset`, `beta-prod && git reset`.",
        vec![cmd("git")],
        forbidden(&["alpha-dev reset", "beta-prod reset", "alpha-dev && git reset", "beta-prod && git reset"]),
        Some("beta"),
    )
}

pub(crate) fn under_matcher(rev: &str, body: impl FnOnce()) {
    crate::teeth::MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = Some(rev.to_string()));
    body();
    crate::teeth::MATCHER_REV_OVERRIDE.with(|r| *r.borrow_mut() = None);
}

/// A rule an older matcher decided is tried again at the start: the same kind
/// of verdict writes NOTHING to the log (no `fact_revised` to stamp the
/// matcher), this build's revision is remembered beside the store, and the
/// next start leaves it alone. A newer matcher revision tries it again.
#[test]
fn a_verdict_an_older_matcher_made_is_tried_again_once_and_writes_nothing() {
    let mut fx = Fx::new();
    fx.legacy(&rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("beta")));
    fx.legacy(&rule("subj", "Keep commit subjects under 60 characters.", vec![Binding::Moment(intent::Action::Commit)], None, Some("beta")));
    let mut first = None;
    under_matcher("old-matcher", || first = Some(fx.start(S1, "beta")));
    assert_eq!(outcome_of(&first.unwrap(), "fp"), MachineOutcome::Rule);
    assert_eq!(crate::teeth::decided_by(&fx.store, "fp"), Some(Some("old-matcher".to_string())));
    assert_eq!(crate::teeth::decided_by(&fx.store, "subj"), Some(Some("old-matcher".to_string())));

    let events_before = fx.machine_writes("fp").len() + fx.machine_writes("subj").len();
    let second = fx.start(S2, "beta");
    for id in ["fp", "subj"] {
        assert_eq!(outcome_of(&second, id), MachineOutcome::Unchanged, "{id}: the same kind of verdict");
        assert_eq!(fx.machine_writes(id).len(), 1, "{id}: no stamp written for the new matcher");
        assert_eq!(item_of(&second, id).seq, None, "{id}: nothing was written");
    }
    assert_eq!(fx.machine_writes("fp").len() + fx.machine_writes("subj").len(), events_before, "no write at all");
    assert_eq!(model::store::current_verdict(&fx.store, "fp"), CurrentVerdict::RuleWired);
    assert_eq!(model::store::current_verdict(&fx.store, "subj"), CurrentVerdict::Note);
    let tried = crate::teeth::read_matcher_tried(&fx.db);
    assert!(tried.contains("fp") && tried.contains("subj"), "remembered beside the store: {tried:?}");

    // The next start has nothing owed, and the log did not grow for the rules.
    let third = fx.start(S3, "beta");
    assert!(third.frozen.machine.as_ref().unwrap().items.is_empty(), "nothing is owed any more: {:?}", third.frozen.machine);
    assert_eq!(fx.machine_writes("fp").len(), 1);

    // A lost file only costs one more trial, never a write.
    std::fs::remove_file(fx.dir.path().join(crate::teeth::MATCHER_TRIED_FILE)).unwrap();
    let fourth = fx.start(S4, "beta");
    assert_eq!(outcome_of(&fourth, "fp"), MachineOutcome::Unchanged);
    assert_eq!(fx.machine_writes("fp").len(), 1);

    // Another edit to the matcher sources: tried once more, still no write.
    under_matcher("newer-matcher", || {
        let fifth = fx.start(S5, "beta");
        assert_eq!(outcome_of(&fifth, "fp"), MachineOutcome::Unchanged);
        assert_eq!(fx.machine_writes("fp").len(), 1, "no write after a second matcher edit either");
        let tried = crate::teeth::read_matcher_tried(&fx.db);
        assert!(tried.contains("fp"), "{tried:?}");
    });
}

/// The machine pass's stamp-free refresh is no door at all: the rules it
/// compared are not rewritten, so no THOR-actor write lands on an evaluation's
/// frozen lists and nothing is left for the weakening readers to skip.
#[test]
fn an_unchanged_rule_compared_with_a_newer_matcher_leaves_the_history_alone() {
    let mut fx = Fx::new();
    fx.legacy(&rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("beta")));
    under_matcher("old-matcher", || {
        fx.start(S1, "beta");
    });
    let history_before = fx.store.get_events_by_entity("fp").unwrap().len();
    fx.start(S2, "beta");
    assert_eq!(fx.store.get_events_by_entity("fp").unwrap().len(), history_before, "history did not grow");
}

/// A rule that bit when an older build tried it and that this build would
/// make a note keeps its tooth: the machine writes nothing, and the rule goes
/// to the agent's batch with its reason.
#[test]
fn a_demotion_by_a_newer_matcher_goes_to_the_batch_never_to_the_log() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "x\n")], true);
    fx.register("beta", &beta);
    decided_long_ago(&mut fx, &partly_refused_ban("ban"), model::store::RecordedVerdict::RuleWired, Some("old-matcher"));
    assert_eq!(model::store::current_verdict(&fx.store, "ban"), CurrentVerdict::RuleWired);

    let start = fx.start(S1, "beta");
    assert_eq!(outcome_of(&start, "ban"), MachineOutcome::NeedsAgent, "{:?}", start.frozen.machine);
    let item = item_of(&start, "ban");
    assert!(item.detail.starts_with("DEMOTION, nothing written: it bit when matcher old-matcher tried it"), "{}", item.detail);
    // Exit (a): the real command, the real store, forward slashes, no
    // placeholder; and the agent decides, not the owner.
    let accept = format!("{} --apply", model::store::retest_command_for(Some(&fx.db), "ban"));
    assert!(item.detail.contains(&accept), "{}\nwanted: {accept}", item.detail);
    assert!(accept.contains("--db ") && accept.contains("retest --id 'ban' --apply") && !accept.contains('\\'), "{accept}");
    assert!(!item.detail.contains("<their store>") && !item.detail.contains("owner agrees"), "{}", item.detail);
    // Exit (b): the revise THOR accepts, with the literals the check catches.
    let call = item.call.clone().expect("a demotion line carries a call");
    assert_ne!(call, "mcp__thor__revise(id: \"ban\")", "a bare revise changes nothing and is never the call");
    assert!(call.starts_with("mcp__thor__revise(id: \"ban\", text: \"<its text, reworded so it names only these forms:"), "{call}");
    assert!(call.contains("check_kind: \"forbidden\", check_literals: [\"alpha-dev reset\", \"beta-prod reset\"], because: \"<"), "{call}");
    assert!(start.frozen.batch().contains(&"ban".to_string()), "{:?}", start.frozen.batch());
    assert!(fx.machine_writes("ban").is_empty(), "a demotion is never applied by the machine");
    assert_eq!(model::store::current_verdict(&fx.store, "ban"), CurrentVerdict::RuleWired, "it keeps its tooth");
}

/// A demoted rule's start, in a store of its own: 'ban' bit under
/// 'old-matcher' and the current matcher would make it a note.
pub(crate) fn demoted_start() -> (Fx, EvaluationStart) {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "x\n")], true);
    fx.register("beta", &beta);
    decided_long_ago(&mut fx, &partly_refused_ban("ban"), model::store::RecordedVerdict::RuleWired, Some("old-matcher"));
    let start = fx.start(S1, "beta");
    (fx, start)
}

/// The literals a printed call names in `check_literals: [...]`.
pub(crate) fn literals_of(call: &str) -> Vec<String> {
    let from = call.find("check_literals: [").expect(call) + "check_literals: [".len();
    let to = from + call[from..].find(']').expect(call);
    serde_json::from_str(&format!("[{}]", &call[from..to])).expect(call)
}

/// Both exits a DEMOTION line prints settle the item for the filing gate.
/// (a) accept: the printed command, tried as `serve retest --id --apply` does,
/// writes the note. (b) keep the tooth: the printed revise, with the literals
/// it names and a reason, is accepted by THOR's trial and leaves the rule on
/// the rule track. A bare revise is neither: it changes nothing.
#[test]
fn either_exit_of_a_demotion_settles_the_batch_item_and_a_bare_revise_does_not() {
    // A bare revise is no exit.
    let (mut fx, start) = demoted_start();
    assert_eq!(model::store::evaluation_frozen_batch_owed(&fx.store, &start).unwrap().len(), 1);
    {
        let mut corpus = crate::legit::Corpus::load(&fx.store);
        let head = model::store::show(&fx.store, "ban").unwrap();
        let bare = teeth::trial_for_write(&mut fx.store, Some(&fx.db), &teeth::SessionCtx::default(), &mut corpus, &head, Some(&head), None, &teeth::Disputes::default(), true);
        let teeth::WriteTrial::Unchanged { receipt, .. } = bare else { panic!("a bare revise writes no verdict") };
        assert_eq!(model::store::evaluation_frozen_batch_owed(&fx.store, &start).unwrap().len(), 1, "still owed");
        // And the reply says so: not "teeth unchanged" alone, as if it were done.
        let said = receipt.join(" | ");
        assert!(said.starts_with("NOTHING WAS SETTLED, 'ban' IS STILL OWED"), "{said}");
        assert!(said.contains("TWO EXITS") && said.contains("retest --id 'ban' --apply"), "the exits are printed: {said}");
        assert!(said.contains("The call that settles it: mcp__thor__revise(id: \"ban\", text:"), "{said}");
        assert!(said.contains("teeth unchanged"), "{said}");
    }

    // Exit (a): accept the demotion.
    let corpus = crate::legit::Corpus::load(&fx.store);
    let tried = teeth::retest(&fx.store, Some(&fx.db), "ban", &corpus).unwrap();
    assert!(matches!(tried.outcome, teeth::Maintenance::Note { .. }), "{:?}", tried.outcome);
    teeth::apply_as_retest(&mut fx.store, &tried).unwrap();
    assert!(model::store::evaluation_frozen_batch_owed(&fx.store, &start).unwrap().is_empty(), "accepted: settled");
    assert_eq!(model::store::current_verdict(&fx.store, "ban"), CurrentVerdict::Note);

    // Exit (b): keep the tooth by narrowing, with the literals the call names.
    let (mut fx, start) = demoted_start();
    let call = item_of(&start, "ban").call.clone().unwrap();
    let literals = literals_of(&call);
    assert_eq!(literals, ["alpha-dev reset", "beta-prod reset"], "{call}");
    let head = model::store::show(&fx.store, "ban").unwrap();
    let mut narrowed = head.clone();
    narrowed.text = "Never hard-reset the deploy checkouts alpha-dev and beta-prod. Refused: `alpha-dev reset`, `beta-prod reset`.".to_string();
    narrowed.check = Some(Check::Forbidden { literals });
    let because = "the two forms joined with && are not refused by the matcher, so the text names only what the check catches";
    let mut corpus = crate::legit::Corpus::load(&fx.store);
    let tried = teeth::trial_for_write(&mut fx.store, Some(&fx.db), &teeth::SessionCtx::default(), &mut corpus, &narrowed, Some(&head), Some(because), &teeth::Disputes::default(), true);
    let teeth::WriteTrial::Tried { item, record, outcome, .. } = tried else { panic!("the narrowed rule is tried") };
    assert!(matches!(outcome, teeth::Outcome::Rule { .. }), "{outcome:?}");
    model::store::revise_tried_scoped(&mut fx.store, S1, "l", "mcp", &head, &item, &head, Some(because), None, Some(&record), None, None).unwrap();
    assert!(model::store::evaluation_frozen_batch_owed(&fx.store, &start).unwrap().is_empty(), "narrowed: settled");
    assert_eq!(model::store::current_verdict(&fx.store, "ban"), CurrentVerdict::RuleWired);
}

/// A revise that only adds a dispute changes something a trial reads: the
/// trial runs with it (it is not the "NOTHING WAS SETTLED" no-op), while the
/// same revise without a dispute stays the no-op.
#[test]
fn a_revise_that_only_adds_a_dispute_runs_the_trial() {
    let (mut fx, _start) = demoted_start();
    let mut corpus = crate::legit::Corpus::load(&fx.store);
    let head = model::store::show(&fx.store, "ban").unwrap();
    let because = "refusing every form of this reset is the whole intent of the ban";
    let dispute = teeth::Disputes { accept_refusing: vec!["git -C alpha-dev reset --hard".to_string()], ..Default::default() };
    let tried = teeth::trial_for_write(&mut fx.store, Some(&fx.db), &teeth::SessionCtx::default(), &mut corpus, &head, Some(&head), Some(because), &dispute, false);
    assert!(!matches!(tried, teeth::WriteTrial::Unchanged { .. }), "a new dispute must be tried: {tried:?}");
    let none = teeth::trial_for_write(&mut fx.store, Some(&fx.db), &teeth::SessionCtx::default(), &mut corpus, &head, Some(&head), Some(because), &teeth::Disputes::default(), false);
    assert!(matches!(none, teeth::WriteTrial::Unchanged { .. }), "no dispute, no change: still the no-op");
}

/// A rule's check kind other than a forbidden command check has no literals
/// to name: the call still carries the shape, with the agent's own words
/// where only the agent knows them.
#[test]
fn a_demotion_whose_check_names_no_caught_form_still_prints_a_revise() {
    let mut fx = Fx::new();
    let beta = fx.checkout("beta", &[("NOTES.md", "x\n")], true);
    fx.register("beta", &beta);
    let mut item = partly_refused_ban("ban");
    item.check = forbidden(&["alpha-dev && git reset", "beta-prod && git reset"]);
    decided_long_ago(&mut fx, &item, model::store::RecordedVerdict::RuleWired, Some("old-matcher"));
    let start = fx.start(S1, "beta");
    let call = item_of(&start, "ban").call.clone().unwrap();
    assert!(call.starts_with("mcp__thor__revise(id: \"ban\", text: \"<"), "{call}");
    assert!(call.contains("check_kind: \"forbidden\", check_literals: [\"<"), "no literal is caught, so none is named: {call}");
}

/// A rule whose record names no matcher at all (an older build) is old too,
/// and an unchanged class of verdict is only refreshed.
#[test]
fn a_verdict_with_no_matcher_recorded_is_older_than_any() {
    let mut fx = Fx::new();
    let item = rule("fp", "Never run `git push --force` on main.", vec![cmd("git push")], forbidden(&["--force"]), Some("beta"));
    decided_long_ago(&mut fx, &item, model::store::RecordedVerdict::RuleWired, None);
    assert!(crate::teeth::decided_by_older_matcher(&fx.store, "fp"));
    let start = fx.start(S1, "beta");
    assert_eq!(outcome_of(&start, "fp"), MachineOutcome::Unchanged);
    assert!(fx.machine_writes("fp").is_empty(), "compared, not rewritten");
    assert!(crate::teeth::read_matcher_tried(&fx.db).contains("fp"));
    let next = fx.start(S2, "beta");
    assert!(next.frozen.machine.as_ref().unwrap().items.is_empty(), "{:?}", next.frozen.machine);
}

// ---------------------------------------------------------------- the size of the start note
