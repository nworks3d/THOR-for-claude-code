//! Shared fixtures for the store tests; the tests themselves sit in the files beside this one.

use super::*;
use crate::item::{Binding, Check, Kind, Severity, TargetKind};
use intent::Action;

mod carrier_wording;
mod declare_and_revise;
mod duplicates_and_opposition;
mod crowding_refusals;
mod lifecycle;
mod setup_note_and_filing;
mod crowding;
mod frozen_start;
mod dispute_records;
mod machine_section_disputes;
mod machine_section_hooks_and_batch;
mod thor_change;
mod settlement;
mod retract_gates;
mod refusal_evidence;
mod actors;
mod trial_record;
mod trial_record_sources;
mod old_stock;
mod rereads;
mod read_failures;

/// A git checkout at `checkout` (made if missing) on `main` holding `file` with `content`, committed,
/// in the git sandbox.
pub(super) fn committed_checkout(checkout: &std::path::Path, file: &str, content: &str, message: &str) {
    use thor_core::test_support::git;
    std::fs::create_dir_all(checkout).unwrap();
    git::init(checkout);
    git::isolate(checkout);
    std::fs::write(checkout.join(file), content).unwrap();
    git::run(checkout, &["add", file]);
    git::run(checkout, &["commit", "-q", "-m", message]);
}

pub(super) fn sample() -> Item {
    Item {
        id: "test-item".to_string(),
        kind: Kind::Orientation,
        text: "the config lives in config/app.toml".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "config/app.toml".to_string() }],
        severity: Some(Severity::Costly),
        project: Some("thor2".to_string()),
        // Costly with no check answers gate ground 11's teeth question
        // since it was widened to Orientation - a plain
        // fixture describing where a file lives has nothing literal to
        // catch, so the honest answer is the tag, not a check. Kept
        // alongside "config" rather than replacing it: nothing below
        // asserts on that tag, but severity/kind/bindings are load-
        // bearing for the crowding and near-duplicate tests that reuse
        // this fixture, so only the field ground 11 actually asks about
        // changes.
        tags: vec!["config".to_string(), format!("{}a fixture where 'the same text' is also the legitimate one", crate::store::NO_LITERAL_REASON_PREFIX)],
        expires: None,
        key: None,
        falsifier: Some("config/app.toml is removed or the app stops reading it".to_string()),
        check: None,
    }
}

/// `sample()` with just the id and text swapped in - every other field
/// (bindings, severity, project, tags, falsifier) stays constant across
/// the near-duplicate tests below, since only `kind` and `text` are
/// meant to matter to that check.
pub(super) fn sample_with(id: &str, text: &str) -> Item {
    let mut item = sample();
    item.id = id.to_string();
    item.text = text.to_string();
    item
}

// ---------------------------------------------------- revise_because

/// `sample()` with a real check - `sample()` itself carries none, and
/// `gate::revise_weakening` has nothing to say about an item
/// that never carried one.
pub(super) fn checked_sample() -> Item {
    let mut item = sample();
    item.check = Some(Check::PathExists { path: "config/app.toml".to_string() });
    item
}

/// Wildly different sentences on purpose: the near-duplicate check runs
/// before the capacity check, and near-identical fixtures would be
/// refused for the wrong reason and quietly test nothing.
pub(super) const DISTINCT: [&str; 9] = [
    "the changelog belongs at the repository root and nowhere else",
    "database migrations run forward only, never in reverse",
    "every uploaded image is stripped of its location metadata",
    "the nightly job writes its report before it deletes anything",
    "a released version number is never reused for a different build",
    "connection pools close on shutdown, in the opposite order they opened",
    "the search index rebuilds from source, never from its own output",
    "temporary credentials expire within the hour they were issued",
    "a queue consumer acknowledges only after the work has landed",
];

pub(super) fn path_bound(id: &str, nth: usize, path: &str, severity: Option<Severity>) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }];
    item.severity = severity;
    item
}

// ------------------------------------------------ capacity_for_revise

/// Appends a live `FactCreated` directly, bypassing `declare`'s own write gate.
///
/// The gate refuses a fifth arrival at a path, directory or command binding that
/// already holds `item::MAX_ITEMS`, so five co-resident rivals can no longer be built
/// through `declare`. A store written before that refusal still holds such a place;
/// a raw append is the only way a temp store reaches the same shape.
pub(super) fn seed_live(store: &mut EventStore, item: &Item) {
    let body = canonical_body(item).unwrap();
    store.append_event("s", "l", "t", EventKind::FactCreated, &item.id, None, &body).unwrap();
}

/// One `item_served` event for `id`, appended directly - the shape
/// `serve::deliver::record_delivery` writes in production
/// (`model::served::ItemServed`), built here because `model`'s own tests
/// cannot depend on `serve` to call that function (see `served.rs`'s own
/// top comment for why the dependency runs the other way).
pub(super) fn seed_served(store: &mut EventStore, id: &str, served_at: &str) {
    let body = serde_json::to_string(&crate::served::ItemServed { served_at: served_at.to_string(), trigger: None })
        .unwrap();
    store.append_event("s", "l", "t", EventKind::ItemServed, id, None, &body).unwrap();
}

/// `mine`, live at `path` alongside `item::MAX_ITEMS` other live items of
/// the SAME weight - exactly the shape `crowded_binding_note` reports on
/// (`at_least_equal >= item::MAX_ITEMS`), via `seed_live` rather than
/// `declare` for the reason that function's own doc comment gives.
pub(super) fn seeded_crowded_item(store: &mut EventStore, path: &str) -> Item {
    let mine = path_bound("mine", 0, path, Some(Severity::Costly));
    seed_live(store, &mine);
    for i in 0..crate::item::MAX_ITEMS {
        let rival = path_bound(&format!("rival-{i}"), i + 1, path, Some(Severity::Costly));
        seed_live(store, &rival);
    }
    mine
}

pub(super) const NOW: &str = "2026-09-12T00:00:00Z";

pub(super) const RECENTLY: &str = "2026-09-10T00:00:00Z";

// --------------------------------------- the evaluation-filing gate

/// A heavy, command-bound, checkless Rule - carrying the pre-existing
/// ground 11 (continued, command) answer by default (`no-catch-on-
/// command:<why>`), the ONLY tag that ground accepts for a heavy item
/// anchored to a command with no check. Unrelated to, and never
/// satisfying, the evaluation-filing gate's own condition 2 below: that
/// gate only ever reads a `TEETH_TAG_PREFIX` tag, a completely different
/// vocabulary - see `evaluation_report_filing_is_refused_when_a_heavy_
/// rule_fired_since_the_previous_report_carries_no_teeth_box`, which
/// proves exactly that this tag alone does not satisfy it.
pub(super) fn heavy_command_rule(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("fixture heavy rule {id}"),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-command-{id}") }],
        severity: Some(Severity::Irreversible),
        project: Some(project.to_string()),
        tags: vec![format!("{}a fixture where 'the same command' is also the legitimate one", NO_CATCH_ON_COMMAND_REASON_PREFIX)],
        expires: None,
        key: None,
        falsifier: Some("this turns out to be safe after all".to_string()),
        check: None,
    }
}

/// A LIGHT (no severity), command-bound, checkless Rule - judgement
/// debt (`judgement_debt_in_project`) never looks at severity at all,
/// so this is enough to owe a verdict on its own. Declared through
/// `declare_noted` (a Note verdict from a trial record), so it can never
/// ALSO trip the evaluation-filing gate's condition 2 - a
/// light rule WITHOUT a verdict is owed like any other - the
/// isolation `evaluation_report_filing_is_refused_while_judgement_debt_is_
/// outstanding`/`..._succeeds_once_judgement_debt_is_paid_down` need to
/// each prove exactly one condition.
pub(super) fn light_command_rule(id: &str, project: &str) -> Item {
    let mut item = heavy_command_rule(id, project);
    item.severity = None;
    item.tags = vec![];
    item
}

pub(super) fn eval_report(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: format!("fixture evaluation report {id}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

pub(super) fn open_point(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: format!("fixture open point sentence {id}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![OPEN_POINT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

/// Firings in `n` sessions, one each ("s", then "s-1", "s-2"...): the
/// judgement debt counts a fact once per session.
pub(super) fn serve_n(store: &mut EventStore, id: &str, actor: &str, n: usize) {
    for i in 0..n {
        let session = if i == 0 { "s".to_string() } else { format!("s-{i}") };
        store.append_event(&session, "l", actor, EventKind::ItemServed, id, None, "{}").unwrap();
    }
}

/// Firings the way the hook stamps them, in `n` sessions: the named one
/// first, then "<session>-1", "<session>-2"....
pub(super) fn serve_in(store: &mut EventStore, session: &str, id: &str, n: usize) {
    serve_in_with_body(store, session, id, n, "{}");
}

/// `serve_in` with the given event body on each serving, for a test that reads the place
/// recorded on a firing.
pub(super) fn serve_in_with_body(store: &mut EventStore, session: &str, id: &str, n: usize, body: &str) {
    for i in 0..n {
        let this = if i == 0 { session.to_string() } else { format!("{session}-{i}") };
        store.append_event(&this, session, ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, body).unwrap();
    }
}

/// FILE `report` THE WAY THE TOOL SERVER DOES, in one go:
/// session "s" starts an evaluation of the report's project right now
/// (`record_start`: the start record, then the batch record with the
/// live batch handed to the agent), and the report is filed for it
/// through a THOR call the writer saw in flight (`file_in`). A fresh
/// start at every attempt, so what is asked is what an evaluation
/// starting now would be held to.
pub(super) fn file_now(store: &mut EventStore, report: &Item) -> Result<Event, WriteError> {
    let start = record_start(store, "s", report.project.as_deref().expect("an evaluation report names its project"));
    file_in(store, report, &start)
}

/// Record the write at `seq` on `id` as an attested THOR call of
/// `session`, the way the session's Stop records it.
pub(super) fn attest(store: &mut EventStore, session: &str, id: &str, seq: i64) {
    record_write_verification(store, session, SystemActor::new(ATTESTER_ACTOR), &WriteCheck { entity_id: id, event_seq: seq, attested: true, agent_id: None, why: "fixture: attested" }).unwrap();
}

/// A heavy rule that predates the content rule for reasons: its answer
/// fits any rule at all. Written straight into the log, the way such a
/// rule really sits in an older store - the write gate would refuse it
/// fresh today.
pub(super) fn legacy_thinly_answered(store: &mut EventStore, id: &str, project: Option<&str>) {
    let mut item = heavy_command_rule(id, project.unwrap_or("unused"));
    item.project = project.map(str::to_string);
    item.tags = vec![format!("{}a fixture reason that fits any rule at all", NO_CATCH_ON_COMMAND_REASON_PREFIX)];
    let body = serde_json::to_string(&item).unwrap();
    store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
}

// ------------------------------------------ the start record

/// A verdict on `id` by `session`, with its recorded verification: one
/// `attester` record saying whether it came through an attested THOR call.
pub(super) fn mark_verified(store: &mut EventStore, id: &str, session: &str, attested: bool) -> i64 {
    let seq = store.append_event(session, session, "mcp", EventKind::ItemMarkedUseful, id, None, "{}").unwrap().seq;
    let why = if attested { "fixture: attested" } else { "fixture: no toolUseId in the call's _meta" };
    record_write_verification(store, session, SystemActor::new(ATTESTER_ACTOR), &WriteCheck { entity_id: id, event_seq: seq, attested, agent_id: None, why }).unwrap();
    seq
}

/// The start record of an evaluation of `project` by `session`, starting
/// now, written the way the hook writes it: the start record first, then
/// the batch record. THOR's machine pass lives in `serve`, so the batch
/// here is the live batch, every rule on it handed to the agent - what
/// the pass writes when none of them can be decided without one.
pub(super) fn record_start(store: &mut EventStore, session: &str, project: &str) -> EvaluationStart {
    let batch = evaluation_teeth_batch(store, Some(project)).unwrap();
    let items = batch
        .owed_now
        .iter()
        .chain(&batch.owed_later)
        .map(|(id, why)| machine_item(id, MachineOutcome::NeedsAgent, why, None))
        .collect();
    let ids = batch.owed_now.iter().map(|(id, _)| id.clone()).collect();
    let first = record_start_only(store, session, project);
    decide_start(store, &first, ids, batch.owed_later.len(), vec![], items)
}

pub(super) fn machine_item(id: &str, outcome: MachineOutcome, detail: &str, blocker: Option<&Blocker>) -> MachineItem {
    MachineItem {
        id: id.to_string(),
        outcome,
        detail: detail.to_string(),
        call: None,
        blocker: blocker.map(MachineBlocker::of),
        seq: None,
    }
}

/// The batch record on `start`, as THOR's machine pass writes it.
pub(super) fn decide_start(
    store: &mut EventStore,
    start: &EvaluationStart,
    batch: Vec<String>,
    batch_later: usize,
    a4_list: Vec<String>,
    items: Vec<MachineItem>,
) -> EvaluationStart {
    let count = |o: MachineOutcome| items.iter().filter(|i| i.outcome == o).count();
    let machine = MachinePass {
        blocked: count(MachineOutcome::Blocked),
        needs_agent: count(MachineOutcome::NeedsAgent),
        a4_only: count(MachineOutcome::A4Only),
        items,
        ..MachinePass::default()
    };
    let actor = SystemActor::new(EVAL_MACHINE_ACTOR);
    record_evaluation_batch(store, actor, start, "fixture start note, decided", batch, batch_later, a4_list, machine).unwrap()
}

/// Only the FIRST of the two records: the start, with no batch yet.
pub(super) fn record_start_only(store: &mut EventStore, session: &str, project: &str) -> EvaluationStart {
    let frozen = frozen_now(store, session, project, "skill", now_unix_secs()).unwrap();
    let item = Item {
        id: evaluation_start_id(project, frozen.started_seq),
        kind: Kind::Report,
        text: format!("fixture start note of {project}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    record_evaluation_start(store, SystemActor::new(EVAL_MACHINE_ACTOR), &item, &frozen).unwrap()
}

/// File `report` for the evaluation `start` records, the way the tool
/// server does: a filing context (the call seen in flight, the start
/// record) and the call's own stamp.
pub(super) fn file_in(store: &mut EventStore, report: &Item, start: &EvaluationStart) -> Result<Event, WriteError> {
    let session = start.frozen.session.clone();
    let att = Att {
        tool_use_id: Some(format!("toolu_fixture_{}", report.id)),
        args_sha256: args_digest(&serde_json::json!({"id": report.id})),
        session_hint: Some(session.clone()),
        inflight: Some(INFLIGHT_SEEN.to_string()),
        side_door: None,
        unpin: None,
    };
    let ctx = FilingContext::new(INFLIGHT_SEEN, start.clone()).expect("seen in flight gives a context");
    declare_scoped(store, &session, "l", "mcp", report, Some(&ctx), Some(&att))
}

/// A rule stored by dispute, the way the write tools store one: a Note
/// whose record carries what `edit` puts in it, and the writer's `because`
/// spliced into the event body.
pub(super) fn declare_disputed(store: &mut EventStore, id: &str, because: Option<&str>, edit: impl FnOnce(&mut TrialFields)) -> Event {
    let mut item = plain_note(id);
    // Distinct words per id, or the gate reads two of them as one fact.
    let stem: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    item.text = format!("{stem}aa {stem}bb {stem}cc {stem}dd {stem}ee {stem}ff {stem}gg {stem}hh.");
    let mut fields = trial_fields(&item, RecordedVerdict::Note);
    edit(&mut fields);
    let record = TrialRecord::seal(fields);
    declare_in_scoped_because(store, "s", "l", "a", &item, None, None, Some(&record), None, because).unwrap()
}

pub(super) fn may_change(span: &str) -> impl FnOnce(&mut TrialFields) {
    let span = span.to_string();
    move |f| f.disputes.may_change = vec![span]
}

// ------------------------------------ the batch one filing is held to

/// Settles a heavy fixture rule the honest way to a no-literal answer: a check is
/// attached first (a real try, on the log), and only then given up for the reason
/// `rule` carries. Written through the checked revise path.
pub(super) fn try_a_check_then_give_it_up(store: &mut EventStore, rule: &Item) {
    let mut with_check = rule.clone();
    with_check.check = Some(Check::Forbidden { literals: vec![format!("{} --force", rule.id)] });
    for body in [serde_json::to_string(&with_check).unwrap(), serde_json::to_string(rule).unwrap()] {
        store.append_mutate_checked("legacy", &rule.id, "migration", EventKind::FactRevised, &rule.id, None, &body).unwrap();
    }
}

/// Settle a heavy rule the one way a checkless rule settles
/// of the two tracks: THOR's trial put it on the note track - a revise
/// carrying a Note record, the check cleared and the label `teeth:note`
/// (a reason tag settles nothing any more).
pub(super) fn settle_by_naming_the_trigger(store: &mut EventStore, id: &str) -> Event {
    let existing = show(store, id).unwrap();
    let mut noted = existing.clone();
    noted.check = None;
    noted.tags = vec![TEETH_NOTE_TAG.to_string()];
    let record = TrialRecord::seal(trial_fields(&noted, RecordedVerdict::Note));
    let baseline = gate::ClearedFields { check: true, ..Default::default() }.baseline(&existing);
    revise_tried_scoped(store, "s", "l", "a", &baseline, &noted, &existing, Some("fixture: the trial found no tooth"), None, Some(&record), None, None)
        .unwrap()
}

// ------------------------------------------------ the batch gate
//
// A fresh evaluation could not file its report: a check that really bit
// still read "wired", nobody knew what an open point was, a reason stood
// beside a check that contradicted it, and an open point was tagged onto
// the rule itself. Each test below is one of those, end to end through
// the public write path.

/// Written straight into the log, the way an older store holds it - the
/// write gate of today may refuse the same shape fresh.
pub(super) fn legacy(store: &mut EventStore, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap();
}

/// A raw `fact_revised`, the shape an older binary could have written -
/// for tests about what the log already holds, not about what a write
/// through the gate may do today.
pub(super) fn legacy_revise(store: &mut EventStore, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    store.append_mutate_checked("legacy", &item.id, "migration", EventKind::FactRevised, &item.id, None, &body).unwrap();
}

/// A raw `fact_created` carrying a trial record, past every ground - for
/// a test about how a record is READ back (a failed literal-in-text check recorded by a
/// trial), never about what the gate lets in.
pub(super) fn legacy_tried(store: &mut EventStore, item: &Item, trial: &TrialRecord) {
    let body = body_with_trial(&canonical_body(item).unwrap(), trial).unwrap();
    store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap();
}

/// The verification `serve::attest` records for a refusal, written raw
/// the way a test writes any fixture event (a test holds no
/// `SystemActor`).
pub(super) fn attested(store: &mut EventStore, session: &str, id: &str, refusal_seq: i64, field: bool) {
    let body = serde_json::json!({"refusal_seq": refusal_seq, "field": field, "why": "fixture"}).to_string();
    store.append_event(session, session, ATTESTER_ACTOR, EventKind::GateStoodAside, id, None, &body).unwrap();
}

// ---------------------------------------------- the actor fence

/// A project record the way the installer writes one - a Report, scoped
/// to its project, no binding.
pub(super) fn project_record(key: &str) -> Item {
    Item {
        id: project_opened_id(key),
        kind: Kind::Report,
        text: format!("Project {key}: a fixture record of a registered working copy."),
        bindings: Vec::new(),
        severity: None,
        project: Some(key.to_string()),
        tags: vec!["project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

pub(super) fn installer() -> SystemActor {
    SystemActor::new(INSTALLER_ACTOR)
}

// ---------------------------------------------- grep tests over the workspace

/// The workspace's own crates: the only code that is built.
pub(super) const WORKSPACE_MEMBERS: &[&str] = &["core", "intent", "model", "serve", "codeindex", "mcp", "ops", "library"];

pub(super) fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether `rel` is one of `modules`: a file, or a folder written with a trailing slash.
pub(super) fn in_modules(rel: &str, modules: &[&str]) -> bool {
    modules.iter().any(|m| rel == *m || (m.ends_with('/') && rel.starts_with(m)))
}

/// Every `.rs` file under the members of `root`, with its path relative
/// to `root` in forward slashes, and its text.
///
/// The workspace's own tree is read once per test binary; any other root is read on each call.
pub(super) fn member_files(root: &Path) -> Vec<(String, String)> {
    static WORKSPACE_FILES: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    if root == workspace_root() {
        return WORKSPACE_FILES.get_or_init(|| read_member_files(root)).clone();
    }
    read_member_files(root)
}

/// Fails when a workspace member yields no source file under `root`: a scan that finds
/// nothing in a member would pass for the wrong reason.
pub(super) fn assert_every_member_has_sources(root: &Path) {
    let files = member_files(root);
    for member in WORKSPACE_MEMBERS {
        let prefix = format!("{member}/");
        assert!(files.iter().any(|(rel, _)| rel.starts_with(&prefix)), "no source file found for member {member} under {}", root.display());
    }
}

fn read_member_files(root: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for member in WORKSPACE_MEMBERS {
        collect_rs(&root.join(member), &mut files);
    }
    let mut out: Vec<(String, String)> = files
        .into_iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
            Some((rel, std::fs::read_to_string(&p).ok()?))
        })
        .collect();
    out.sort();
    out
}

/// `text` with every inline test module blanked out: a `#[cfg(test)]` or
/// `#[cfg(all(test, ...))]` attribute on a `mod name {`, up to the first
/// line that is exactly `}` (rustfmt closes a top-level module there). A
/// module file whose first line of code is `#![cfg(test)]` (a test module
/// kept in a file of its own, like `serve/src/teeth/tests/mod.rs`) is test
/// code as a whole; the attribute anywhere else changes nothing.
pub(super) fn without_test_modules(text: &str) -> String {
    let first_code = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//"));
    if first_code == Some("#![cfg(test)]") {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if t == "#[cfg(test)]" || t.starts_with("#[cfg(all(test") {
            let mut j = i + 1;
            while j < lines.len() && (lines[j].trim().is_empty() || lines[j].trim().starts_with("#[")) {
                j += 1;
            }
            let head = lines.get(j).map(|l| l.trim_start()).unwrap_or("");
            let head = head.strip_prefix("pub ").unwrap_or(head);
            if head.starts_with("mod ") && head.trim_end().ends_with('{') {
                let mut k = j + 1;
                while k < lines.len() && lines[k] != "}" {
                    k += 1;
                }
                out.extend(std::iter::repeat_n("", k + 1 - i));
                i = k + 1;
                continue;
            }
        }
        out.push(lines[i]);
        i += 1;
    }
    out.join("\n")
}

pub(super) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("model sits inside the workspace").to_path_buf()
}

// ------------------------------------------ the verdict in the log

/// A light rule bound to 'git push', carrying a forbidden check its text
/// names - the shape the trial will store as wired.
pub(super) fn force_push_rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "Never run `git push --force` on main.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
        severity: None,
        project: Some("demo".to_string()),
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some("A force push to main turns out harmless.".to_string()),
        check: Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
    }
}

/// A light rule with nothing to build a tooth from - the shape the trial
/// will store as a note.
pub(super) fn plain_note(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "Keep commit subjects under 60 characters.".to_string(),
        bindings: vec![Binding::Moment(Action::Commit)],
        severity: None,
        project: Some("demo".to_string()),
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some("Long commit subjects turn out to read fine.".to_string()),
        check: None,
    }
}

pub(super) fn trial_fields(item: &Item, verdict: RecordedVerdict) -> TrialFields {
    TrialFields {
        v: TRIAL_RECORD_VERSION,
        fingerprint: fingerprint(item),
        root: None,
        project: item.project.clone(),
        head_commit: None,
        candidates: gate::teeth_candidates(item),
        attempts: vec![
            TrialAttempt { form: "git push --force x".to_string(), via: "Bash".to_string(), outcome: AttemptOutcome::Refused },
            TrialAttempt { form: "git push".to_string(), via: "Bash".to_string(), outcome: AttemptOutcome::LetThrough },
        ],
        corpus: TrialCorpus { reached: 0, whole_hits: 0, cut: 0, stopped_forcing: Vec::new() },
        clean_failed: Vec::new(),
        disputes: TrialDisputes { legitimate_calls: Vec::new(), may_change: Vec::new() },
        accept_refusing: Vec::new(),
        history: Vec::new(),
        pending: None,
        a4: gate::unnamed_literals(item),
        verdict,
        evidence: Vec::new(),
        uncommitted: false,
        parent_rev: None,
        file_blob: None,
        a4_old_stock: None,
        unreached: None,
        matcher_rev: None,
    }
}

pub(super) fn sealed(item: &Item, verdict: RecordedVerdict) -> TrialRecord {
    TrialRecord::seal(trial_fields(item, verdict))
}

pub(super) fn declare_tried(store: &mut EventStore, item: &Item, trial: &TrialRecord) -> Event {
    declare_in_scoped(store, "s", "l", "a", item, None, None, Some(trial), None).unwrap()
}

/// Declare `item` (checkless) with a Note verdict from a trial record -
/// settled, so it takes no place in a filing's batch.
pub(super) fn declare_noted(store: &mut EventStore, item: &Item) -> Event {
    declare_tried(store, item, &sealed(item, RecordedVerdict::Note))
}

pub(super) fn undecided(why: &str) -> CurrentVerdict {
    CurrentVerdict::Undecided { why: why.to_string() }
}

// ------------------------------------------ the grounds of the two tracks

pub(super) fn head_tags(store: &EventStore, id: &str) -> Vec<String> {
    show(store, id).unwrap().tags
}

pub(super) fn command(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

pub(super) fn owed(store: &EventStore, id: &str) -> bool {
    judgement_debt_in_project(store, Some("p")).unwrap().iter().any(|owed| owed == id)
}

pub(super) fn rewrite(store: &mut EventStore, session: &str, id: &str, text: &str) -> i64 {
    let before = show(store, id).unwrap();
    let mut after = before.clone();
    after.text = text.to_string();
    let seq = revise(store, session, "l", "mcp", &before, &after).unwrap().seq;
    attest(store, session, id, seq);
    seq
}

pub(super) fn stamp(kind: &str, witnessed: bool) -> UnpinStamp {
    UnpinStamp { kind: kind.to_string(), witnessed, into: None }
}
