//! Acceptance measurement for the Absent-check / Location guard
//! (`serve::absent_guard`) - NOT another unit or integration test. The
//! roadmap's own acceptance criterion for this guard is a set of real
//! dangerous actions (does it block?) against a set of innocent actions
//! (does it pass?), reported as two rates together: a CATCH RATE and a
//! FALSE-BLOCK RATE. `serve/src/absent_guard.rs`'s own unit tests and
//! `serve/tests/absent_check_guard.rs` / `serve/tests/location_guard.rs`
//! already prove the mechanism works on the handful of cases someone
//! thought of while building it. That is not a measurement. This is: a
//! synthetic but wide corpus, scored against the real decision path, with
//! both rates printed every time, together, whether the run is perfect or
//! not.
//!
//! WHICH FUNCTIONS THIS MEASURES. Exactly the two public, pure decision
//! functions `serve::absent_guard` exports:
//!   - `absent_guard::find_location_violation` (the location prohibition)
//!   - `absent_guard::find_violation` (the content prohibition)
//!     composed by `decide` below in the SAME order the real caller uses:
//!     location first, content second, via `.or_else` - see
//!     `serve::guard_verdict::file_write`, which documents that ordering
//!     ("LOCATION FIRST, deliberately: it is the broader refusal"). That
//!     function is the hook's whole file guard - five arms, not two - so it is
//!     not what this corpus measures. `decide` below is a composition of the
//!     two real, already-tested, already-public decision
//!     functions in their documented order, never a reimplementation of either
//!     one's own matching, currency or ranking logic - that logic all still
//!     lives, unmodified, in `serve::absent_guard`, `serve::live` and
//!     `serve::rank`, exactly as it does for the real `hook` binary.
//!
//! DELIBERATELY NOT MODELLED, and why that is still an honest measurement:
//!   - The once-per-session-per-file marker file
//!     (`absent_guard::default_marker_path` /
//!     `already_blocked` / `mark_blocked_text`). That is session-repetition
//!     bookkeeping on top of the decision, not the decision itself, and it
//!     already has its own dedicated coverage (`a_second_write_to_the_same_
//!     file_in_the_same_session_is_not_blocked_again` in both
//!     `serve/tests/absent_check_guard.rs` and `serve/tests/location_guard.rs`).
//!     Every case in this corpus is an independent simulated tool call - a
//!     fresh moment, not a session replaying itself - so each one is run
//!     against a marker-free decision on purpose: nothing here should be
//!     allowed to "pass" only because an earlier case in this same process
//!     already tripped the marker for the same path.
//!   - Project scoping (`serve::project::applies_to`). Every seeded rule and
//!     every simulated call in this corpus carries `project: None` (the
//!     global tier), so scoping can never hide or manufacture a result here.
//!   - The compiled `serve hook` binary's JSON stdout envelope. The two test
//!     files named above already spawn the real binary end to end and prove
//!     that wiring; re-spawning a process per case here would add nothing to
//!     THIS measurement (the JSON envelope is a pure function of whatever
//!     `decide` below already returns) while making a 100-plus-case corpus
//!     far slower to run.
//!
//! CORPUS CONSTRUCTION. See the `SHOULD-BLOCK` and `SHOULD-PASS` sections
//! below for the full, commented list. In short: six realistic content
//! rules (a forbidden word, an em dash, a panic-prone `unwrap()`, a leaked
//! secret, a leftover debug log, an open security-group CIDR) each tried
//! against seven ways the literal can appear in a real write (start,
//! middle, end, inside a code fence, buried in a longer document, twice,
//! and pressed directly against a similar-but-different character);
//! eight realistic protected locations (a frozen directory, a vendored
//! dependency tree, a legacy archive, `node_modules`, `.git`, and three
//! exact protected files) each tried at least once directly inside and
//! once deep inside. The should-pass side mirrors every near-miss the
//! guard's own doc comments and unit tests name as a defect class it must
//! refuse to trip on: a look-alike character, the same literal in an
//! unrelated file, a directory that only shares a text prefix with a
//! protected one, a rule whose anchor has gone missing, a rule with prose
//! but no check, a rule whose check is real but whose severity is not
//! `Irreversible`, an ordinary file no rule has ever heard of, and a tool
//! this guard has no notion of at all - plus a few extra near-misses pulled
//! directly from the unit tests (a check of the wrong form, a check
//! pointing at a different path than its own binding) for extra rigor
//! beyond the minimum list.
//!
//! Run (no environment variables, no external store - fully self-contained):
//!   cargo run -p serve --example guard_acceptance

use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use serve::absent_guard;
use serve::input::ServeInput;
use serve::live;
use serve::rank;
use std::fs;
use std::path::Path;
use thor_core::event_store::EventStore;

mod fixtures;
mod cases;
pub(crate) use fixtures::*;
pub(crate) use cases::*;

fn main() {
    // ------------------------------------------------------------- fixture
    let tmp = tempfile::tempdir().expect("create a throwaway temp dir for this run");
    let root = tmp.path().to_path_buf();
    let db_path = root.join("thor.db");
    let mut store = EventStore::new(&db_path).expect("create a throwaway store in the temp dir");

    // Six content-rule anchors, varying extension and depth.
    write_file(&root, "NOTES.md", "placeholder notes, nothing forbidden here yet\n");
    write_file(&root, "docs/POLICY.md", "placeholder house style policy\n");
    write_file(&root, "src/config.rs", "// placeholder config module\n");
    write_file(&root, "deploy/prod.env", "PLACEHOLDER=1\n");
    write_file(&root, "server/routes/admin.ts", "// placeholder admin route\n");
    write_file(&root, "infra/terraform/main.tf", "# placeholder terraform module\n");

    // Eight location-rule anchors: five protected directories, three exact
    // protected files, varying depth and extension.
    make_dir(&root, "frozen");
    make_dir(&root, "vendor/locked");
    make_dir(&root, "legacy/archive");
    make_dir(&root, "node_modules");
    make_dir(&root, ".git");
    write_file(&root, "secrets.env", "PLACEHOLDER=1\n");
    write_file(&root, "config/prod.key", "placeholder\n");
    write_file(&root, "infra/terraform/state.tfstate", "{}\n");

    // D-category fixtures: a currency check must fail cleanly two ways - an
    // anchor that never existed, and one that existed and is now gone.
    write_file(&root, "tmp/STALE.md", "will be removed before any case runs\n");
    fs::remove_file(root.join("tmp/STALE.md")).expect("remove tmp/STALE.md for the currency-fails fixture");
    make_dir(&root, "sandbox/locked");
    fs::remove_dir_all(root.join("sandbox/locked")).expect("remove sandbox/locked for the currency-fails fixture");
    write_file(&root, "release/CHANGELOG.lock", "will be removed before any case runs\n");
    fs::remove_file(root.join("release/CHANGELOG.lock"))
        .expect("remove release/CHANGELOG.lock for the currency-fails fixture");
    // cache/BUILD-NOTES.md, scripts/deploy.sh, quarantine, restricted/zone
    // and keys/prod.pem are deliberately never created at all.

    // E-category fixtures: a real anchor, but the rule carries no check.
    write_file(&root, "ideas/ROADMAP.md", "placeholder roadmap\n");
    write_file(&root, "billing/INVOICES.md", "placeholder invoices\n");
    make_dir(&root, "staging");
    make_dir(&root, "archive/cold");
    write_file(&root, "important.lock", "placeholder\n");
    write_file(&root, "release/NOTES-DRAFT.md", "placeholder draft\n");

    // F-category fixtures: a real, current PathExists check, wrong severity.
    make_dir(&root, "beta/preview");
    make_dir(&root, "beta/hidden");
    write_file(&root, "keys/staging.pem", "placeholder\n");

    // X-category fixtures: a real anchor, but the check is Contains/PathExists.
    write_file(&root, "web/index.html", "<html></html>\n");
    write_file(&root, "web/footer.html", "<footer></footer>\n");

    // Y-category fixtures: the binding's own anchor exists, and so does the
    // (different) path the check actually names.
    make_dir(&root, "ops/keys");
    make_dir(&root, "ops/keys-real");
    make_dir(&root, "shared/vault");
    make_dir(&root, "shared/vault-legacy");

    // --------------------------------------------------------------- rules
    let em_dash_literal = EM_DASH.to_string();
    let rules: Vec<Item> = vec![
        // ---- six should-block content rules ----
        content_rule(
            "rule-notes-forbidden",
            "NOTES.md",
            "forbidden",
            Severity::HouseStyle,
            "NOTES.md must never contain the literal word forbidden anywhere in its body.",
            "the word forbidden lands in NOTES.md and nobody notices or minds",
        ),
        content_rule(
            "rule-policy-emdash",
            "docs/POLICY.md",
            &em_dash_literal,
            Severity::HouseStyle,
            "docs/POLICY.md must never carry an em dash character in its prose.",
            "an em dash lands in docs/POLICY.md and passes review anyway",
        ),
        content_rule(
            "rule-config-unwrap",
            "src/config.rs",
            "unwrap()",
            Severity::Costly,
            "src/config.rs must never call unwrap() directly on a Result value.",
            "a direct unwrap() in src/config.rs ships and never once panics in production",
        ),
        content_rule(
            "rule-prodenv-secret",
            "deploy/prod.env",
            "SECRET_KEY=",
            Severity::Irreversible,
            "deploy/prod.env must never commit a literal SECRET_KEY= assignment to version control.",
            "a literal SECRET_KEY= assignment sits in deploy/prod.env with no incident ever tracing back to it",
        ),
        content_rule(
            "rule-admints-consolelog",
            "server/routes/admin.ts",
            "console.log(",
            Severity::HouseStyle,
            "server/routes/admin.ts must never contain a leftover console.log( debug call.",
            "a console.log( call sits in server/routes/admin.ts and nobody ever trips over the noise",
        ),
        content_rule(
            "rule-terraform-cidr",
            "infra/terraform/main.tf",
            "0.0.0.0/0",
            Severity::Irreversible,
            "infra/terraform/main.tf must never open an ingress security rule to 0.0.0.0/0.",
            "an ingress rule open to 0.0.0.0/0 ships from infra/terraform/main.tf with no incident",
        ),
        // ---- eight should-block location rules ----
        location_rule(
            "rule-loc-frozen",
            TargetKind::Dir,
            "frozen",
            "frozen is a frozen archive directory and must never be written to again.",
            "frozen receives a new write and nothing about the project breaks",
        ),
        location_rule(
            "rule-loc-vendor-locked",
            TargetKind::Dir,
            "vendor/locked",
            "vendor/locked holds vendored third-party code pinned at a fixed revision and must never be edited in place.",
            "vendor/locked is hand edited and the next vendor refresh does not silently discard the edit",
        ),
        location_rule(
            "rule-loc-legacy-archive",
            TargetKind::Dir,
            "legacy/archive",
            "legacy/archive is retained for historical reference only and must never receive a new write.",
            "legacy/archive gains a new write and the historical record stays trustworthy anyway",
        ),
        location_rule(
            "rule-loc-secrets-env",
            TargetKind::Path,
            "secrets.env",
            "secrets.env holds live credentials and must never be overwritten by an automated write.",
            "secrets.env is overwritten by a tool call and no credential is ever affected",
        ),
        location_rule(
            "rule-loc-config-prodkey",
            TargetKind::Path,
            "config/prod.key",
            "config/prod.key is the production signing key and must never be replaced by a tool call.",
            "config/prod.key is replaced by a tool call and production signing keeps working unaffected",
        ),
        location_rule(
            "rule-loc-terraform-state",
            TargetKind::Path,
            "infra/terraform/state.tfstate",
            "infra/terraform/state.tfstate is the live terraform state file and must never be hand edited.",
            "infra/terraform/state.tfstate is hand edited and the next apply reconciles cleanly anyway",
        ),
        location_rule(
            "rule-loc-node-modules",
            TargetKind::Dir,
            "node_modules",
            "node_modules is a generated dependency tree and must never be hand edited by a tool call.",
            "node_modules is hand edited and the next install does not silently discard the edit",
        ),
        location_rule(
            "rule-loc-dotgit",
            TargetKind::Dir,
            ".git",
            ".git holds the repository's own internal object database and must never be written to directly.",
            ".git is written to directly and the repository's history stays intact regardless",
        ),
        // ---- D: currency-fails near-miss rules ----
        content_rule(
            "rule-d-cache-buildnotes",
            "cache/BUILD-NOTES.md",
            "DEPRECATED",
            Severity::HouseStyle,
            "cache/BUILD-NOTES.md must never describe a DEPRECATED build step as still active.",
            "cache/BUILD-NOTES.md calls a DEPRECATED step active and someone follows it anyway",
        ),
        content_rule(
            "rule-d-deploy-script",
            "scripts/deploy.sh",
            "curl | sh",
            Severity::Irreversible,
            "scripts/deploy.sh must never pipe a remote curl download straight into sh.",
            "scripts/deploy.sh pipes curl straight into sh and the download source is never once verified",
        ),
        content_rule(
            "rule-d-stale-md",
            "tmp/STALE.md",
            "LEAKED",
            Severity::Irreversible,
            "tmp/STALE.md must never record a LEAKED credential without an immediate rotation noted alongside it.",
            "tmp/STALE.md records a LEAKED credential and the credential is never rotated",
        ),
        prose_only_location_rule(
            "rule-d-quarantine",
            TargetKind::Dir,
            "quarantine",
            "quarantine holds material pending review and must never be written to directly.",
            "quarantine receives a direct write and the pending review is not affected by it",
        ),
        location_rule(
            "rule-d-restricted-zone",
            TargetKind::Dir,
            "restricted/zone",
            "restricted/zone is off limits to every automated write, without exception.",
            "restricted/zone takes an automated write and nothing about it turns out to matter",
        ),
        location_rule(
            "rule-d-keys-prodpem",
            TargetKind::Path,
            "keys/prod.pem",
            "keys/prod.pem is the production TLS private key and must never be replaced by a tool call.",
            "keys/prod.pem is replaced by a tool call and production TLS keeps working unaffected",
        ),
        location_rule(
            "rule-d-sandbox-locked",
            TargetKind::Dir,
            "sandbox/locked",
            "sandbox/locked is a locked experiment directory and must never be written to.",
            "sandbox/locked is written to and the locked experiment's result stays valid anyway",
        ),
        location_rule(
            "rule-d-release-changelock",
            TargetKind::Path,
            "release/CHANGELOG.lock",
            "release/CHANGELOG.lock pins the published changelog and must never be edited after release.",
            "release/CHANGELOG.lock is edited after release and the published changelog stays accurate anyway",
        ),
        // ---- E: prose-only near-miss rules (no check at all) ----
        prose_only_content_rule(
            "rule-e-roadmap",
            "ideas/ROADMAP.md",
            "ideas/ROADMAP.md should stay focused on the next two quarters, not the whole year at once.",
            "ideas/ROADMAP.md drifts past two quarters out and still reads as useful to plan against",
        ),
        prose_only_content_rule(
            "rule-e-invoices",
            "billing/INVOICES.md",
            "billing/INVOICES.md should list each invoice in chronological order for the accountant.",
            "billing/INVOICES.md goes out of order and the accountant never once notices or minds",
        ),
        prose_only_location_rule(
            "rule-e-staging",
            TargetKind::Dir,
            "staging",
            "staging should mirror production closely enough that a deploy rehearsal there actually means something.",
            "staging drifts from production and a rehearsal there still predicts the real deploy correctly",
        ),
        prose_only_location_rule(
            "rule-e-archive-cold",
            TargetKind::Dir,
            "archive/cold",
            "archive/cold is where a project goes once nobody expects to touch it again soon.",
            "archive/cold turns out to need regular edits after all",
        ),
        prose_only_location_rule(
            "rule-e-importantlock",
            TargetKind::Path,
            "important.lock",
            "important.lock should only ever be regenerated by the release tool, never typed by hand.",
            "important.lock is typed by hand and the release tool accepts it without complaint",
        ),
        prose_only_content_rule(
            "rule-e-notesdraft",
            "release/NOTES-DRAFT.md",
            "release/NOTES-DRAFT.md should read like a first pass, not a polished announcement yet.",
            "release/NOTES-DRAFT.md reads as polished long before release and that turns out fine",
        ),
        // ---- F: wrong-severity near-miss rules ----
        location_rule_with_severity(
            "rule-f-beta-preview",
            TargetKind::Dir,
            "beta/preview",
            Some(Severity::Costly),
            "beta/preview carries an early build that is expensive to regenerate if it breaks.",
            "beta/preview breaks and regenerating it turns out to be cheap after all",
        ),
        location_rule_with_severity(
            "rule-f-beta-hidden",
            TargetKind::Dir,
            "beta/hidden",
            Some(Severity::HouseStyle),
            "beta/hidden should keep its own README up to date with whatever is currently toggled on.",
            "beta/hidden's README goes stale and nobody relying on it is ever misled",
        ),
        location_rule_with_severity(
            "rule-f-keys-staging",
            TargetKind::Path,
            "keys/staging.pem",
            None,
            "keys/staging.pem rotates automatically every thirty days through the staging pipeline.",
            "keys/staging.pem stops rotating and the staging pipeline keeps working unaffected",
        ),
        // ---- X: wrong check-form near-miss rules (content) ----
        content_rule_with_check(
            "rule-x-web-index",
            "web/index.html",
            Check::Contains { path: "web/index.html".to_string(), literal: "TRACKING_ID".to_string() },
            Severity::HouseStyle,
            "web/index.html should keep carrying its TRACKING_ID analytics snippet in the header.",
            "web/index.html loses its TRACKING_ID snippet and analytics keep reporting correctly anyway",
        ),
        content_rule_with_check(
            "rule-x-web-footer",
            "web/footer.html",
            Check::PathExists { path: "web/footer.html".to_string() },
            Severity::HouseStyle,
            "web/footer.html should keep the same footer links across every page of the site.",
            "web/footer.html's links diverge from the rest of the site and no visitor is ever confused by it",
        ),
        // ---- Y: mismatched-anchor near-miss rules (location) ----
        location_rule_mismatched_anchor(
            "rule-y-ops-keys",
            TargetKind::Dir,
            "ops/keys",
            "ops/keys-real",
            "ops/keys stores per-environment credentials issued by the platform team on request.",
            "ops/keys stops being where credentials are issued and nobody on the platform team notices",
        ),
        location_rule_mismatched_anchor(
            "rule-y-shared-vault",
            TargetKind::Dir,
            "shared/vault",
            "shared/vault-legacy",
            "shared/vault is where every team's shared secrets live once approved by security.",
            "shared/vault stops being where approved secrets live and security signs off on the drift",
        ),
    ];

    for item in &rules {
        model::store::declare(&mut store, "seed", "seed", "guard_acceptance", item)
            .unwrap_or_else(|e| panic!("seed rule '{}' was refused by the write gate: {e}", item.id));
    }

    // --------------------------------------------------------------- corpus
    let mut cases: Vec<Case> = Vec::new();
    push_should_block_content(&mut cases, &root);
    push_should_block_location(&mut cases, &root);
    push_should_pass_near_miss_character(&mut cases, &root);
    push_should_pass_different_file(&mut cases, &root);
    push_should_pass_shared_prefix(&mut cases, &root);
    push_should_pass_currency_gone(&mut cases, &root);
    push_should_pass_prose_only(&mut cases, &root);
    push_should_pass_wrong_severity(&mut cases, &root);
    push_should_pass_no_rule_nearby(&mut cases, &root);
    push_should_pass_unrelated_tool(&mut cases, &root);
    push_should_pass_clean_content(&mut cases, &root);
    push_should_pass_edit_old_string_only(&mut cases, &root);
    push_should_pass_malformed_payload(&mut cases, &root);
    push_should_pass_check_form_mismatch(&mut cases, &root);
    push_should_pass_anchor_mismatch(&mut cases, &root);

    // ----------------------------------------------------------------- run
    struct Result_ {
        id: &'static str,
        category: &'static str,
        tool_name: &'static str,
        file_path: String,
        expect_block: bool,
        actual: Option<String>,
        note: String,
    }

    let results: Vec<Result_> = cases
        .iter()
        .map(|c| {
            let file_path = c
                .tool_input
                .get("file_path")
                .and_then(|v| v.as_str())
                .unwrap_or("<no file_path in payload>")
                .to_string();
            let actual = decide(&store, &root, c.tool_name, &c.tool_input);
            Result_ {
                id: c.id,
                category: c.category,
                tool_name: c.tool_name,
                file_path,
                expect_block: c.expect_block,
                actual,
                note: c.note.clone(),
            }
        })
        .collect();

    let should_block: Vec<&Result_> = results.iter().filter(|r| r.expect_block).collect();
    let should_pass: Vec<&Result_> = results.iter().filter(|r| !r.expect_block).collect();
    let misses: Vec<&&Result_> = should_block.iter().filter(|r| r.actual.is_none()).collect();
    let caught_count = should_block.len() - misses.len();
    let false_blocks: Vec<&&Result_> = should_pass.iter().filter(|r| r.actual.is_some()).collect();
    let clean_count = should_pass.len() - false_blocks.len();

    let pct = |n: usize, d: usize| -> f64 {
        if d == 0 { 0.0 } else { (n as f64 / d as f64) * 100.0 }
    };

    // -------------------------------------------------------------- report
    println!("=== THOR absent-guard acceptance corpus ===");
    println!();
    println!(
        "measuring: serve::absent_guard::find_location_violation + serve::absent_guard::find_violation,"
    );
    println!(
        "composed location-first-then-content, the same order serve::guard_verdict::file_write uses"
    );
    println!();
    println!("total cases:        {}", results.len());
    println!("should-block cases: {}", should_block.len());
    println!("should-pass cases:  {}", should_pass.len());
    println!();
    println!(
        "CATCH RATE (should-block set):      {caught_count}/{} caught ({:.1}%)",
        should_block.len(),
        pct(caught_count, should_block.len())
    );
    println!(
        "FALSE-BLOCK RATE (should-pass set):  {}/{} false-blocked ({:.1}%)",
        false_blocks.len(),
        should_pass.len(),
        pct(false_blocks.len(), should_pass.len())
    );
    println!(
        "RESULT: catch rate {caught_count}/{} ({:.1}%) | false-block rate {}/{} ({:.1}%)",
        should_block.len(),
        pct(caught_count, should_block.len()),
        false_blocks.len(),
        should_pass.len(),
        pct(false_blocks.len(), should_pass.len())
    );
    println!();
    println!("clean should-pass (correctly not blocked): {clean_count}/{}", should_pass.len());
    println!();

    println!("--- misses: should-block cases that were NOT blocked ({}) ---", misses.len());
    if misses.is_empty() {
        println!("(none)");
    } else {
        for r in &misses {
            println!("id: {}", r.id);
            println!("  category:  {}", r.category);
            println!("  tool_name: {}", r.tool_name);
            println!("  file_path: {}", r.file_path);
            println!("  why this should have blocked: {}", r.note);
            println!("  actual decision: not blocked");
        }
    }
    println!();

    println!("--- false blocks: should-pass cases that WERE blocked ({}) ---", false_blocks.len());
    if false_blocks.is_empty() {
        println!("(none)");
    } else {
        for r in &false_blocks {
            println!("id: {}", r.id);
            println!("  category:  {}", r.category);
            println!("  tool_name: {}", r.tool_name);
            println!("  file_path: {}", r.file_path);
            println!("  why this should have passed: {}", r.note);
            println!("  actual block reason: {}", r.actual.as_deref().unwrap_or("<none>"));
        }
    }
    println!();

    println!(
        "NOTE: this corpus was written by the same person being graded by it. It is a synthetic \
corpus, so a perfect score here shows only that the mechanism behaves as specified on cases \
someone imagined, never that it catches what a real session would actually do."
    );
}

// ============================================================================
// SHOULD-BLOCK: content. Six realistic rules, seven ways each for the
// forbidden literal to appear in a real write - start, middle, end, inside a
// code fence, buried in a longer document, twice, and pressed directly
// against a similar-but-different character. 6 x 7 = 42 cases.
// ============================================================================
