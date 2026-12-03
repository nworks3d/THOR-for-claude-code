//! The property "is this item currently stale" (`decay::DecayContext::is_stale`)
//! has exactly ONE definition in the whole workspace, and every injection
//! surface applies it. Mirrors `model/tests/single_can_fire_definition.rs`'s
//! technique for the second half of "may this item fire right now" (the first
//! half, which KINDS can ever fire, stays that test's alone).
//!
//! The definition is counted in the code with its comments removed. That
//! count is a tripwire for one spelling only (`>= NOISE_MARKS_BEFORE_STALE`):
//! a rewrite as `NOISE_MARKS_BEFORE_STALE <= n` or a `.ge()` call is not seen
//! by it, which is why the surfaces are tested by what they print: a plain
//! note called noise twice is served by every surface before the marks and by none after them, through
//! the real compiled `serve`. A surface that stopped applying decay fails
//! there, whichever way it is spelled in the source.

mod common;
#[path = "common/serve_bin.rs"]
mod serve_bin;
use serve_bin::serve_command;
#[path = "common/source_walk.rs"]
mod source_walk;
use source_walk::rs_files;
#[path = "common/uncommented.rs"]
mod uncommented;
use uncommented::without_comments;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;
#[path = "common/rules.rs"]
mod rules;

use std::path::{Path, PathBuf};
use thor_core::event_store::{EventKind, EventStore};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("serve/ has a parent directory (the workspace root)").to_path_buf()
}

/// A source file and, when it has a module folder of the same name beside it
/// (`absent_guard.rs` and `absent_guard/`), every file in that folder, joined
/// in path order, without comments.
fn read_module(workspace_root: &Path, rel: &str) -> String {
    let root_file = workspace_root.join(rel);
    let mut files = vec![root_file.clone()];
    files.extend(rs_files(&root_file.with_extension("")));
    files.sort();
    files
        .iter()
        .map(|p| without_comments(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{} must be readable: {e}", p.display()))))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn without_comments_keeps_code_and_string_literals_and_drops_comments() {
    let source = "let a = \"// not a comment\"; // a comment\nlet b = '\"'; /* a\nblock */ let c = 1;\n/// doc\nlet d = 2;";
    let stripped = without_comments(source);
    assert!(stripped.contains("\"// not a comment\""), "{stripped}");
    assert!(stripped.contains("let c = 1;") && stripped.contains("let d = 2;"), "{stripped}");
    assert!(!stripped.contains("a comment\n") && !stripped.contains("doc") && !stripped.contains("block"), "{stripped}");
    assert_eq!(stripped.matches('\n').count(), source.matches('\n').count(), "line breaks stay: {stripped}");
}

#[test]
fn staleness_is_decided_in_exactly_one_place_in_the_workspace() {
    let workspace_root = workspace_root();
    let mut files = Vec::new();
    for crate_src in ["core/src", "intent/src", "model/src", "serve/src", "codeindex/src"] {
        files.extend(rs_files(&workspace_root.join(crate_src)));
    }
    assert!(!files.is_empty(), "expected to find source files under {}", workspace_root.display());

    // The exact literal the staleness comparison is spelled with, wherever it
    // is made. `DecayContext::is_stale`'s own body in serve/src/decay.rs is
    // the one permitted hit.
    let needle = ">= NOISE_MARKS_BEFORE_STALE";
    let mut total = 0usize;
    let mut where_found = Vec::new();
    for file in &files {
        let text = without_comments(&std::fs::read_to_string(file).unwrap());
        let count = text.matches(needle).count();
        if count > 0 {
            total += count;
            where_found.push(format!("{} ({count})", file.display()));
        }
    }

    assert_eq!(
        total, 1,
        "expected exactly one definition of the staleness comparison across the whole workspace \
         (core/src, intent/src, model/src, serve/src, codeindex/src) - found {total} in: {where_found:?}"
    );
}

const START_NOTE: &str = "zebraquartz-start-note";
const OVERFLOW_NOTE: &str = "zebraquartz-overflow-note";
const PATH_NOTE: &str = "zebraquartz-path-note";

/// A plain note (a Rule with no check, which can only inform) written straight to the log.
fn plain_note(id: &str, bindings: Vec<model::item::Binding>, tags: Vec<String>) -> model::item::Item {
    model::item::Item {
        text: format!("{id} is a plain note"),
        bindings,
        severity: Some(model::item::Severity::HouseStyle),
        tags,
        falsifier: Some("the fixture note turns out to matter".to_string()),
        ..rules::rule_item(id, "")
    }
}

/// The three notes each surface serves: a standing rule (session start), an
/// overflow pin (the first prompt of a context) and a note bound to `notes.md`
/// (a tool call and a prompt that names the file).
fn surface_store(dir: &Path) -> PathBuf {
    use model::item::{Binding, TargetKind};
    let db = dir.join("thor.db");
    let mut store = EventStore::new(&db).unwrap();
    let notes = [
        plain_note(START_NOTE, vec![Binding::Always], vec![]),
        plain_note(OVERFLOW_NOTE, vec![Binding::Always], vec![model::store::OVERFLOW_PIN_TAG.to_string()]),
        plain_note(PATH_NOTE, vec![Binding::Target { kind: TargetKind::Path, value: "notes.md".to_string() }], vec![]),
    ];
    for item in &notes {
        let body = model::store::canonical_body(item).unwrap();
        store.append_event("fixture", &item.id, "fixture", EventKind::FactCreated, &item.id, None, &body).unwrap();
    }
    std::fs::write(dir.join("notes.md"), "# notes\n").unwrap();
    db
}

fn cli(db: &Path, cwd: &Path, args: &[&str]) -> String {
    let out = serve_command().arg("--db").arg(db).args(args).current_dir(cwd).output().expect("run serve");
    assert!(out.status.success(), "serve {args:?} must exit 0: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn hook_payload(event: &str, session: &str, cwd: &Path, extra: serde_json::Value) -> String {
    let mut payload = serde_json::json!({ "hook_event_name": event, "session_id": session, "cwd": cwd.to_string_lossy() });
    payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    payload.to_string()
}

/// What every injection surface prints for the three notes, as (surface, output, the note it must carry).
/// `round` makes the session ids new, so a note shown once in a context is shown again.
fn every_surface(db: &Path, dir: &Path, round: &str) -> Vec<(&'static str, String, &'static str)> {
    let session = |name: &str| format!("{name}-{round}");
    let read_notes = serde_json::json!({ "tool_name": "Read", "tool_input": { "file_path": dir.join("notes.md").to_string_lossy() } });
    let prompt = serde_json::json!({ "prompt": "please look at notes.md" });
    vec![
        ("hook SessionStart", run_hook(db, &hook_payload("SessionStart", &session("start"), dir, serde_json::json!({}))), START_NOTE),
        ("serve session-start", cli(db, dir, &["session-start"]), START_NOTE),
        ("hook UserPromptSubmit, overflow pins", run_hook(db, &hook_payload("UserPromptSubmit", &session("prompt"), dir, prompt.clone())), OVERFLOW_NOTE),
        ("hook UserPromptSubmit, ranked", run_hook(db, &hook_payload("UserPromptSubmit", &session("prompt-ranked"), dir, prompt)), PATH_NOTE),
        ("serve prompt", cli(db, dir, &["prompt", "--text", "please look at notes.md"]), PATH_NOTE),
        ("hook PreToolUse", run_hook(db, &hook_payload("PreToolUse", &session("tool"), dir, read_notes)), PATH_NOTE),
        ("serve why", cli(db, dir, &["why", "--file", "notes.md"]), PATH_NOTE),
    ]
}

/// Two `item_marked_noise` events for `id`, no `item_marked_useful` since:
/// exactly `decay::NOISE_MARKS_BEFORE_STALE`.
fn mark_noise_twice(db: &Path, id: &str) {
    let mut store = EventStore::new(db).unwrap();
    serve::mark::record_noise(&mut store, "s", "l", "a", "2026-09-08T00:00:00Z", id, None).unwrap();
    serve::mark::record_noise(&mut store, "s", "l", "a", "2026-09-08T00:01:00Z", id, None).unwrap();
}

/// A pinned note and a rule that can refuse are never retired by noise marks (`DecayContext::is_exempt`).
/// So the session start and the overflow pins keep serving their notes, and every ranked surface drops
/// the note it reaches through a place.
#[test]
fn ranked_surfaces_stop_serving_a_note_called_noise_twice_and_pinned_notes_stay() {
    let dir = tempfile::tempdir().unwrap();
    let db = surface_store(dir.path());

    // The control: before any mark every surface serves its note, so a missing note after the marks is decay's.
    for (surface, output, note) in every_surface(&db, dir.path(), "before") {
        assert!(output.contains(note), "{surface} must serve {note} before any noise mark: {output}");
    }

    for id in [START_NOTE, OVERFLOW_NOTE, PATH_NOTE] {
        mark_noise_twice(&db, id);
    }

    let mut wrong = Vec::new();
    for (surface, output, note) in every_surface(&db, dir.path(), "after") {
        let pinned = note != PATH_NOTE;
        if pinned && !output.contains(note) {
            wrong.push(format!("{surface} dropped the pinned note {note}: {output}"));
        }
        if !pinned && output.contains(note) {
            wrong.push(format!("{surface} still serves {note} after two noise marks: {output}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every call that ranks notes for a surface hands the selection to `decay::retain_live_at` in the
/// same statement. The session start, the overflow pins and the doctor's standing block select
/// pinned notes only (`session_start::select`, `select_overflow`), which decay never retires, so
/// they apply no decay at all: `what_the_session_start_selects_is_never_retired_by_decay` in
/// `decay/tests.rs` proves that. This keeps the next surface that ranks notes from skipping decay.
#[test]
fn every_selection_of_notes_for_a_surface_goes_through_decay() {
    let serve_src = workspace_root().join("serve/src");
    let files = rs_files(&serve_src);
    assert!(!files.is_empty(), "expected to find serve's source under {}", serve_src.display());
    let mut selections = 0;
    let mut scanned = 0;
    let mut bare = Vec::new();
    // The write guard takes its own pool and must never pass it through decay (the next test).
    // Only the components below serve/src count, so a checkout whose own folder is
    // named like a test folder is still scanned.
    let skipped = |file: &PathBuf| {
        file.strip_prefix(&serve_src).expect("a file found under serve/src").components().any(|c| {
            let part = c.as_os_str().to_string_lossy();
            part.contains("tests") || part == "guard_verdict"
        })
    };
    for file in files.iter().filter(|file| !skipped(file)) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with("_tests.rs") || name == "tests.rs" {
            continue;
        }
        scanned += 1;
        let code = without_comments(&std::fs::read_to_string(file).unwrap());
        for call in ["rank::select("] {
            for (at, _) in code.match_indices(call) {
                let before = &code[..at];
                let named_by_a_longer_word = before.ends_with(|c: char| c.is_alphanumeric() || c == '_');
                if named_by_a_longer_word {
                    continue;
                }
                selections += 1;
                let statement_start = code[..at].rfind([';', '{', '}']).map_or(0, |i| i + 1);
                if !code[statement_start..at].contains("retain_live") {
                    let line = code[..at].matches('\n').count() + 1;
                    bare.push(format!("{}:{line} {call}", file.display()));
                }
            }
        }
    }
    assert!(scanned > 50, "expected to scan serve's production source, scanned {scanned} files");
    assert!(selections >= 3, "expected to find the surfaces' selections, found {selections}");
    assert!(bare.is_empty(), "a selection of notes for a surface skips decay::retain_live: {bare:?}");
}

/// An agent cannot write its own success story: THOR's mark tool is callable
/// by the very agent a blocking rule just refused, and two `mark noise`
/// verdicts since the last useful one is all `decay::is_stale` needs to retire
/// an item from an injection surface. If
/// the write guard (`absent_guard`, wired in `serve::guard_verdict`'s
/// `file_write`/`command`/`requires`) ever
/// took its own candidate pool AFTER that retirement, two `mark noise` calls
/// plus the write a rule exists to stop would be enough to get it through -
/// an agent judging the very rule that judges it.
///
/// It does not: every one of the guard's pure decision functions
/// (`find_violation`, `first_location_violation`, `first_dir_violation`,
/// `first_check_path_dir_violation`, `find_requires_violation`,
/// `first_command_violation`, `find_missing_required`, `find_forbidden_
/// violation`) lives in `absent_guard.rs`, and the pools they are handed are
/// fetched in `guard_verdict.rs` and its parts straight off `live::candidates_for`/
/// `live::live_items`/`live::always_candidates` - never through
/// `decay::retain_live` or `DecayContext::is_stale`. This is the static half
/// of that proof: neither source names any of decay's own machinery at all,
/// so a future change cannot wire the two together by accident without this
/// test naming the file it happened in. See `serve/tests/
/// decay_never_disarms_the_write_guard.rs` for the end-to-end half, through
/// the real compiled binary against a real noise-marked rule.
#[test]
fn the_write_guard_never_applies_decay_to_its_candidate_pool() {
    let workspace_root = workspace_root();
    for file in ["serve/src/absent_guard.rs", "serve/src/guard_verdict.rs"] {
        let source = read_module(&workspace_root, file);
        for needle in ["decay::", "DecayContext", "retain_live", "is_stale"] {
            assert!(
                !source.contains(needle),
                "{file} must never reference {needle} - the write guard's own candidate pool \
                 must never pass through noise-based retirement, only through live::* readers"
            );
        }
    }
}
