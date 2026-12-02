//! The five surfaces (CONTRACT.md), never sharing a candidate pool:
//!
//! 1. `session_start` - every `Always` item, global plus the current
//!    project, full and never capped. `rank::select` never matches `Always`
//!    (see `rank::binding_matches`), so this is the ONLY door it fires
//!    through. "The current project" is derived from a filesystem location
//!    by `project::resolve_project` - the one place in the workspace that
//!    does this; a caller may still name a project explicitly instead.
//! 2. MOMENT OF ACTION - `serve()` below: `live::live_items` + `rank::select`
//!    + `render::cap`/`render::render_text`, keyed to a real command/file
//!      about to happen.
//! 3. `prompt` - PER PROMPT: `prompt::resolve` turns a raw prompt into a
//!    `ServeInput`, then the exact same select/cap/render pipeline as
//!    surface 2. A prompt that resolves to nothing selects nothing; there is
//!    no ranked fallback.
//! 4. `lookup` - OPZOEKEN: an explicit search/key request, over every
//!    project, with archive kinds (`Report`/`Chunk`) fully participating, plus
//!    a code search (`lookup::search_code`) with the commit and any
//!    working-copy drift carried on every hit. Never called on its own;
//!    never an injection surface - `lookup` is also the ONLY file in this
//!    crate allowed to reach into the code index (see this crate's own
//!    "code index reachable only via lookup" guard test under `serve/tests`).
//!    Behind the optional `semantic` feature, `lookup::search_best_effort`
//!    also ranks by MEANING (a local ONNX embedding model plus a
//!    precomputed vector sidecar, `embed`/`vectors`) - still exclusively on
//!    this one surface: `serve/tests/semantic_is_lookup_only.rs` greps this
//!    crate's own source and fails if a similarity score's machinery ever
//!    turns up outside `lookup.rs`/`embed.rs`/`vectors.rs`. A build without
//!    the feature, or one where the model files are simply absent, degrades
//!    silently to the same plain text match `search` always did - `status`/
//!    `doctor` are the ones that say which mode is active, never `lookup`
//!    itself (see `semantic_paths::mode_line`).
//! 5. `model::gate` - SCHRIJVEN: unchanged by this crate.
//!
//! `audit` is the odd one out by design: it is a query over declared items
//! and their `ItemServed` history (`audit::audit_rows`), not a function of
//! any particular moment, prompt or target, so it does not go through
//! `rank::select` either. `status` folds the same reads into the numbers a
//! person asks for first ("how many of what, how much never fired").
//!
//! Two failure policies apply at the channel boundary, never inside these
//! functions (R5): `hook` (see `bin/serve.rs`) fails open - silent, exit 0,
//! no matter what goes wrong. `check`/`why`/`audit`/`status` are human-facing
//! tools and are allowed to report an error plainly.
//!
//! `migrate` is not a sixth surface: it is a batch caller of the one write
//! door (`model::store::declare`), for turning an existing export into a
//! filled store. It lives here (not in `model`) so it can read the final
//! result back through `live::live_items`, the same reader every other
//! surface uses.
//!
//! `decay` sits AFTER `rank::select`/`session_start::select` on every one of
//! the three injection surfaces (1, 2, 3), never as a fourth kind of
//! candidate pool: an item called noise twice since anyone last called it
//! useful (`mark::record_useful`) stops reaching them, while `lookup` (surface 4)
//! never applies it at all, so nothing decay excludes ever stops being
//! findable - see `decay`'s own doc comment for the full doctrine.
//!
//! `absent_guard` is a second lane on surface 2 alone (PreToolUse), parallel
//! to Lane C's capture guard rather than part of the select/rank/render
//! pipeline: for a `Write`/`Edit` whose target file carries a live item with
//! a still-current `Check::Absent`, it turns that fact from rendered context
//! into an actual block. The SAME lane also carries an independent LOCATION
//! prohibition (an `Irreversible` item whose own `Check::PathExists` proves a
//! path or directory it anchors is still there): a write or edit whose target
//! sits at or under that path is blocked outright, content aside. A THIRD
//! arm covers a Bash-style command instead of a file: a live Rule/
//! Orientation bound to a `Command` target, carrying the same kind of
//! still-current `Check::Absent`/`Check::AbsentAll`, blocks the tool call
//! outright when the command about to run carries a forbidden literal - see
//! `absent_guard`'s own doc comment ("THE COMMAND guard") and
//! `guard_verdict::command`. Which simple commands a call runs, and where a
//! literal is looked for, is `shell`'s one definition (the door). See
//! `absent_guard`'s own doc comment for the full doctrine on all three, and
//! `guard_verdict` for how every PreToolUse
//! arm is ordered - the one pipeline the hook runs.
//!
//! `teeth` is THOR's trial of a rule at its write and at a retest: it runs
//! the same pipeline (`guard_verdict`) on a store holding only that rule,
//! with forms THOR builds and the real calls in the log (`legit`), and
//! decides rule, note or refused. `attest` answers whether a refusal of the
//! hook was a real one - its session's own transcript holds the call and the
//! block - and records that once, at the session's Stop.
//!
//! `stale_guard` reads what `absent_guard` writes but never touches surface
//! 2 itself: it is a THIRD Stop-time check (after the Response Guard and
//! Lane C), blocking turn end at most once per session when a rule
//! `absent_guard` recorded as unable to prove its own currency is still
//! outstanding. See `stale_guard`'s own doc comment, and `bin/serve/stop_guards.rs`'s
//! `stale_guard_stop_check` for where it sits in the Stop arm.
//!
//! `work_folders` and `leftover_scripts` are off until the owner names a
//! temp-until-live folder or a tools folder (`work-folders.json` beside the
//! store). `work_folders` adds lines to the session-start block (a once-a-day
//! notice of productions that may be deleted, a once-a-day check of the tools
//! folder, and the list of helper tools at every start), reading both folders
//! under one time limit so an unreachable share can never hold a start;
//! `leftover_scripts` notes script files written outside any git work tree
//! and holds a turn end once per file per session. Neither ever deletes,
//! moves or writes inside the owner's folders.

pub mod absent_guard;
pub mod ask_cache;
pub mod attest;
pub mod audit;
pub mod bug_report;
pub mod capture;
pub mod changelog_flow;
/// Where Claude Code keeps its files (`model::claude_dirs`, shared with `model`).
pub use model::claude_dirs;
pub mod copy_eval;
pub mod corpus;
pub mod dead_anchor;
pub mod decay;
pub mod deliver;
#[cfg(feature = "semantic")]
pub mod embed;
pub mod eval_filing;
pub mod eval_session;
pub mod eval_worker;
pub mod evidence;
pub mod guard_verdict;
pub mod holder;
pub mod hook_faults;
pub mod hook_forge;
pub mod mode_files;
pub mod inventory;
pub mod order_earlier;
pub mod owner_asked;
pub mod said;
pub mod input;
pub mod judge;
pub mod leftover_scripts;
pub mod legit;
pub mod backup_seen;
pub(crate) mod failing_run;
pub mod compact_handback;
pub mod length_reminder;
pub mod live;
pub mod lookup;
pub mod mark;
pub mod migrate;
pub mod missing_programs;
pub mod other_project;
pub mod next_turn;
pub mod notices;
pub mod person_line;
pub mod pins;
pub mod plan;
pub mod project;
pub mod prompt;
pub mod prompt_record;
pub mod report_decisions;
pub mod prove;
pub mod rank;
pub mod read_only;
pub mod reentry;
pub mod render;
pub mod repeat;
pub mod respond;
pub mod semantic_paths;
pub mod serving;
pub mod session_start;
pub mod shell;
pub mod stale_guard;
pub mod status;
pub mod store_dir;
pub mod route_probe;
pub mod script_routes;
pub mod sweep;
pub mod teeth;
pub mod test_signal;
pub mod thor_bugs;
pub mod thor_changes;
pub mod time;
pub mod stop_budget;
pub mod transcript_cursor;
pub mod crowding_seen;
pub mod trace;
pub mod turn_violation;
pub mod unpin_gate;
pub mod session_upkeep;
pub mod ship_seen;
pub mod write_guard;
pub mod usefulness;
#[cfg(feature = "semantic")]
pub mod vectors;
pub mod volume;
pub mod replica_reach;
pub mod work_folders;

use thor_core::event_store::EventStore;

/// A hash of the sources this build came from (`build.rs`): two programs built
/// from one tree carry one id, a program built before a change another.
pub const BUILD_ID: &str = env!("THOR_BUILD_ID");

/// What `--version` prints: `serve 2.5.0 (build 0123456789ab, renderer 7, filing 1)`. The
/// renderer revision (`model::gate::MACHINE_RENDERER_REV`) is the one number a
/// filed evaluation report is checked against, so a tool server asked to file
/// one can read it from the installed checker (`eval_filing::checker_skew_refusal`).
pub fn version_line(program: &str) -> String {
    format!(
        "{program} {} (build {BUILD_ID}, renderer {}, filing {})",
        env!("CARGO_PKG_VERSION"),
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV
    )
}

/// The build id inside the output of some program's `--version`, or `None` for
/// a program that prints none (one built before the id existed).
pub fn build_id_in(version_output: &str) -> Option<&str> {
    let (_, rest) = version_output.split_once("(build ")?;
    let id = rest.split([')', ',']).next()?.trim();
    (!id.is_empty()).then_some(id)
}

/// The machine-section renderer revision inside the output of some program's
/// `--version`, or `None` for a program that prints none (one built before
/// this was printed).
pub fn renderer_in(version_output: &str) -> Option<u32> {
    let (_, rest) = version_output.split_once(", renderer ")?;
    rest.split([')', ',']).next()?.trim().parse().ok()
}

/// The evaluation filing format inside the output of some program's `--version`
/// (`model::gate::FILING_FORMAT_REV`), or `None` for a program that prints none.
pub fn filing_in(version_output: &str) -> Option<u32> {
    let (_, rest) = version_output.split_once(", filing ")?;
    rest.split([')', ',']).next()?.trim().parse().ok()
}

/// The whole read side of the one serving path, run once: select what
/// applies, then cap it. Returns the full ranked list too, since `why` needs
/// "everything that applies" and must never re-derive it with a second
/// selection function.
pub struct Served {
    pub all: Vec<rank::RankedItem>,
    pub selection: render::Selection,
}

/// Surface 2 (moment of action): a real command/file about to happen,
/// already turned into a `ServeInput` by the caller. `live::candidates_for`
/// narrows the candidate pool to items whose binding could possibly match
/// `input` BEFORE parsing them, through the `item_binding` projection, when
/// that projection is current - see its own doc comment for why this can
/// never change the answer, only how many items get parsed to reach it; it
/// falls back to every live item otherwise. Decay is applied right after
/// `rank::select`, before `all` is even captured - a decayed item is not
/// merely withheld by the cap, it never applies here at all (see `decay`'s
/// own doc comment).
pub fn serve(store: &EventStore, input: &input::ServeInput) -> Served {
    serve_with_decay(store, input, &decay::DecayContext::load(store))
}

/// `serve` above, for a caller that is about to serve MANY inputs against
/// one unchanging store and can therefore load the decay context once
/// instead of once per input.
///
/// WHY THIS EXISTS. `DecayContext::load` must not fold the
/// whole event log twice; it now reads one pass over the verdict events only
/// (`usefulness::mark_folds`). That is the right trade for a single hook call and the wrong one for a
/// probe loop: `ops::health::crowding_line` serves every resolvable anchor
/// in every checkout, and when it gained command anchors that same day the
/// health check went from 1m20s to 2m38s on a 163k-event store - the added
/// time was almost entirely re-folding a log that had not changed between
/// probes. The answer is identical either way: `serve` itself is now this
/// function with a freshly loaded context, so there is no second copy of
/// the serving path to drift.
pub fn serve_with_decay(
    store: &EventStore,
    input: &input::ServeInput,
    decay: &decay::DecayContext,
) -> Served {
    let candidates = live::candidates_for(store, input);
    serve_from_candidates(&candidates, input, decay)
}

/// `serve_with_decay` for a caller that already holds the candidate pool
/// `live::candidates_for(store, input)` returns (see
/// `live::candidate_pool_key`): everything after reading the pool, and the
/// only copy of it - `serve_with_decay` calls this too.
pub fn serve_from_candidates(candidates: &[live::LiveItem], input: &input::ServeInput, decay: &decay::DecayContext) -> Served {
    let all = decay::retain_live_at(rank::select(candidates, input), decay, input);
    let selection = render::cap(all.clone());
    Served { all, selection }
}

/// Surface 3 (per prompt): the raw prompt text is resolved to a `ServeInput`
/// via `prompt::resolve` first - the ONLY difference from `serve()` above.
/// A prompt that resolves to no moment and no declared target produces an
/// empty `ServeInput`, and `rank::select` on an empty input selects nothing:
/// there is no separate "silent" branch to maintain, it falls out of the
/// same select every other surface uses.
pub fn serve_prompt(store: &EventStore, prompt_text: &str) -> Served {
    let candidates = live::live_items(store);
    let input = prompt::resolve(prompt_text, &candidates);
    let decay = decay::DecayContext::load(store);
    let all = decay::retain_live_at(rank::select(&candidates, &input), &decay, &input);
    let selection = render::cap(all.clone());
    Served { all, selection }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intent::Action;
    use model::item::{Binding, Item, Kind, Severity};
    use model::store;

    #[test]
    fn why_can_always_make_good_on_what_the_block_promised() {
        // "2 more apply here" must be provable: why's list, minus what was
        // shown, must be exactly `withheld` in count and never fewer.
        //
        // Bound to a real Moment, not Always: `rank::select` (which `serve`
        // calls) never matches an `Always` binding any more - that binding is
        // exclusively surface 1's (session start, see `session_start`), so a
        // fixture proving the moment-surface's cap/withhold bookkeeping must
        // fire through a real Moment/Target match instead.
        let mut db = EventStore::in_memory().unwrap();
        for i in 0..6 {
            let item = Item {
                id: format!("i{i}"),
                kind: Kind::Rule,
                text: format!("rule number {i}"),
                bindings: vec![Binding::Moment(Action::Configure)],
                severity: Some(Severity::Irreversible),
                project: None,
                // Gate ground 11: filler rules for a crowding test have nothing
                // literal to catch, and saying so is what lets them in.
                tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", store::NO_LITERAL_REASON_PREFIX)],
                expires: None,
                key: None,
                falsifier: Some(format!("rule number {i} turns out to be wrong")),
                check: None,
            };
            store::declare(&mut db, "s", "l", "a", &item).unwrap();
        }
        let mut input = input::ServeInput::default();
        input.add_moment(Action::Configure);
        let served = serve(&db, &input);
        assert_eq!(served.all.len(), 6);
        assert_eq!(served.selection.shown.len(), 4);
        assert_eq!(served.selection.withheld, 2);
        assert_eq!(served.all.len() - served.selection.shown.len(), served.selection.withheld);
    }

    /// THE SHORTCUT MUST NOT DRIFT. `serve_with_decay` exists so a probe
    /// loop can load the decay context once instead of once per input (see
    /// its own doc comment for the measured runtime that bought it); if it
    /// ever answered differently from `serve`, `ops::health::crowding_line`
    /// would quietly report a crowd nobody actually has. Proven against a
    /// store where decay REALLY bites - one item carries two noise marks and
    /// no mark of usefulness, so it is retired from this surface - because
    /// two serving paths that both ignore decay would agree for the wrong
    /// reason.
    #[test]
    fn serving_with_a_shared_decay_context_answers_exactly_as_serve_does() {
        let mut db = EventStore::in_memory().unwrap();
        for i in 0..3 {
            let item = Item {
                id: format!("d{i}"),
                kind: Kind::Rule,
                text: format!("rule number {i}"),
                bindings: vec![Binding::Moment(Action::Configure)],
                severity: None,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some(format!("rule number {i} turns out to be wrong")),
                check: None,
            };
            store::declare(&mut db, "s", "l", "a", &item).unwrap();
        }
        let now = time::now_iso8601();
        for _ in 0..decay::NOISE_MARKS_BEFORE_STALE {
            mark::record_noise(&mut db, "s", "l", "a", &now, "d1", None).unwrap();
        }

        let mut input = input::ServeInput::default();
        input.add_moment(Action::Configure);
        let fresh = serve(&db, &input);
        let shared = serve_with_decay(&db, &input, &decay::DecayContext::load(&db));

        let ids = |s: &Served| s.selection.shown.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&fresh), ids(&shared));
        assert_eq!(fresh.all.len(), shared.all.len());
        assert!(!ids(&shared).contains(&"d1".to_string()), "decay must still retire the noisy item: {:?}", ids(&shared));
        assert_eq!(shared.all.len(), 2, "the other two still apply");
    }

    /// `serve_from_candidates` is the ranking half of `serve_with_decay`, for a
    /// caller that reads the candidate pool once for many inputs
    /// (`ops::health::crowding_line`). Same pool key, same answer.
    #[test]
    fn serving_from_a_pool_read_once_answers_exactly_as_serve_with_decay_does() {
        let mut db = EventStore::in_memory().unwrap();
        for i in 0..6 {
            let item = Item {
                id: format!("p{i}"),
                kind: Kind::Rule,
                text: format!("rule number {i}"),
                bindings: vec![Binding::Moment(Action::Configure)],
                severity: Some(Severity::Irreversible),
                project: None,
                tags: vec![format!("{}a test fixture where 'the same call' is also the legitimate one", store::NO_LITERAL_REASON_PREFIX)],
                expires: None,
                key: None,
                falsifier: Some(format!("rule number {i} turns out to be wrong")),
                check: None,
            };
            store::declare(&mut db, "s", "l", "a", &item).unwrap();
        }
        let decay = decay::DecayContext::load(&db);
        let mut first = input::ServeInput::default();
        first.add_moment(Action::Configure);
        let mut second = input::ServeInput::default();
        second.add_moment(Action::Configure);
        second.project = Some("another-project".to_string());
        assert_eq!(live::candidate_pool_key(&first), live::candidate_pool_key(&second), "the project is not part of the pool");

        let pool = live::candidates_for(&db, &first);
        for input in [&first, &second] {
            let direct = serve_with_decay(&db, input, &decay);
            let pooled = serve_from_candidates(&pool, input, &decay);
            let ids = |s: &Served| (s.all.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), s.selection.shown.iter().map(|r| r.id.clone()).collect::<Vec<_>>());
            assert_eq!(ids(&direct), ids(&pooled));
            assert_eq!(direct.selection.withheld, pooled.selection.withheld);
        }
    }
}
