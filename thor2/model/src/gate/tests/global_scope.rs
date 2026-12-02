use super::*;

#[test]
fn a_global_rule_naming_a_rust_source_file_is_refused() {
    let item = global(Kind::Rule, "In THOR 1.0 emit guard.rs enkel additionalContext, nooit een permissionDecision.");
    let refusal = declare(&item).unwrap_err();
    assert!(refusal.problem.contains("guard.rs"), "the refusal must quote what it saw: {refusal}");
    assert!(refusal.fix.contains("project"), "the way out is a project: {refusal}");
}

#[test]
fn a_global_orientation_naming_a_source_path_is_refused() {
    let item = global(Kind::Orientation, "serve/src/lookup.rs MIN_SIMILARITY is 0.50, raised from 0.45.");
    assert!(declare(&item).is_err());
}

#[test]
fn the_same_fact_with_a_project_is_accepted() {
    // The way out, proven: naming the repository the file belongs to is
    // the whole fix. If this ever fails, the ground has become a wall
    // instead of a gate and there is no way to store the fact at all.
    let mut item = global(Kind::Orientation, "serve/src/lookup.rs MIN_SIMILARITY is 0.50, raised from 0.45.");
    item.project = Some("The-AI-memory-bible".to_string());
    assert!(declare(&item).is_ok());
}

/// A file name every project of an ecosystem has, written with no folder, is a convention
/// and not one repository's source: a global note may name it. With a folder in front it
/// is one repository's file again.
#[test]
fn a_global_note_may_name_a_file_every_project_of_its_kind_has() {
    for text in [
        "Run python manage.py migrate before the tests in a Django project.",
        "A package is installed in editable mode when setup.py is present.",
        "Shared pytest fixtures go in conftest.py, never in a test file.",
    ] {
        let item = global(Kind::Orientation, text);
        assert!(declare(&item).is_ok(), "{text}: {:?}", declare(&item).err());
    }
    let scoped = global(Kind::Orientation, "The migration command lives in shop/manage.py since the move.");
    let err = declare(&scoped).expect_err("with its folder it is one repository's file");
    assert!(err.problem.contains("shop/manage.py"), "{err:?}");
}

/// The half this ground was missing on the day it shipped. An anchor
/// decides WHERE an item fires, so a global item anchored at a source
/// file fires in every repository that happens to have a file by that
/// name - worse than merely mentioning one, and it slips past a check
/// that only reads the text.
#[test]
fn a_global_rule_anchored_at_a_source_file_is_refused() {
    let mut item = base(Kind::Rule);
    item.project = None;
    item.text = "this operation replaces the whole body, there is no partial update".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "model/src/store.rs".to_string() }];

    let err = declare(&item).expect_err("a global item anchored at one repository's source must be refused");
    assert!(err.problem.contains("anchored at the source file"), "the refusal must say what it saw: {err:?}");
    assert!(err.problem.contains("store.rs"), "and name it: {err:?}");
}

#[test]
fn the_same_rule_with_a_project_is_accepted() {
    let mut item = base(Kind::Rule);
    item.project = Some("some-project".to_string());
    item.text = "this operation replaces the whole body, there is no partial update".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "model/src/store.rs".to_string() }];
    declare(&item).expect("naming the project the file belongs to is the way out, and it must work");
}

/// A config or documentation anchor is genuinely about the machine or
/// about every repository at once, so it must stay allowed globally -
/// otherwise this ground would refuse the very facts that belong global.
#[test]
fn a_global_rule_anchored_at_config_is_still_accepted() {
    // Each one carries a directory or an extension: a bare `.gitignore`
    // is refused by the anchor-shape ground long before this one, which
    // is a separate rule and stays that way.
    for path in ["settings.json", ".claude/settings.json", "README.md", "Cargo.toml"] {
        let mut item = base(Kind::Rule);
        item.project = None;
        item.text = "back this file up before touching it".to_string();
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }];
        declare(&item).unwrap_or_else(|e| panic!("a global anchor on {path} must stay allowed: {e:?}"));
    }
}

/// CHANGED DELIBERATELY and the old promise is written out
/// so the change is not silent: a global Report is ACCEPTED here,
/// because archive material is found by searching and never served
/// unprompted, so it was not ground 19's problem.
///
/// It still is not ground 19's problem - but ground 21 now refuses it for
/// a different reason: a report with no scope belongs to no collection, so
/// opening one will never show it. Ground 19 stays gated on `can_fire`,
/// exactly as before; this asserts WHICH ground speaks, not just that one
/// does.
#[test]
fn a_global_report_is_refused_for_having_no_scope_not_for_naming_a_file() {
    let mut item = base(Kind::Report);
    item.project = None;
    item.text = "The measurement lives in serve/src/lookup.rs.".to_string();
    let refusal = declare(&item).expect_err("a report with no scope must be refused");
    assert_eq!(refusal.problem, NO_SCOPE_PROBLEM, "ground 21 must be the one speaking: {refusal:?}");
    assert!(refusal.fix.contains("ask the owner"), "asking beats inventing a scope name: {refusal:?}");

    // And the scope is the whole fix: naming one makes the very same text
    // acceptable, file mention included.
    item.project = Some("The-AI-memory-bible".to_string());
    assert!(declare(&item).is_ok(), "ground 19 still does not apply to archive material");
}

// -------------------------------------------------------- ground 21
//
// Why: 603 of
// 2134 reports carried no scope. The field is optional at the tool surface
// and nothing fills it in, so "no scope" was the default outcome of a write
// rather than a deliberate choice. Those items are still findable by
// searching - they are simply in no collection, so browsing never meets
// them.

/// The guard lane is untouched: a standing rule that holds everywhere is
/// exactly what a global item is FOR, and refusing those would break the
/// thing ground 19 was built to protect.
#[test]
fn a_global_rule_is_still_allowed_because_a_standing_rule_holds_everywhere() {
    let mut item = base(Kind::Rule);
    item.project = None;
    item.text = "Never add assistant attribution to a commit message.".to_string();
    item.bindings = vec![Binding::Always];
    assert!(declare(&item).is_ok(), "ground 21 must not reach the guard lane");
}

/// The 603 that already exist stay correctable. Freezing them until someone
/// files them would make fixing a typo impossible, which is worse than the
/// defect - the same concession grounds 19 and 20 make.
#[test]
fn a_report_already_stored_without_a_scope_can_still_be_revised() {
    let mut existing = base(Kind::Report);
    existing.project = None;
    existing.text = "Een oud feit dat nooit een scope kreeg.".to_string();

    let mut updated = existing.clone();
    updated.text = "Een oud feit dat nooit een scope kreeg, nu zonder typo.".to_string();
    assert!(revise(&existing, &updated).is_ok(), "an existing unscoped item stays correctable");

    // And filing it is always allowed, which is the repair this ground wants.
    updated.project = Some("The-AI-memory-bible".to_string());
    assert!(revise(&existing, &updated).is_ok());
}

/// Blank is not a scope. Without this, the whole ground is one space
/// character away from being decorative.
#[test]
fn a_scope_of_only_whitespace_is_no_scope_at_all() {
    let mut item = base(Kind::Report);
    item.project = Some("   ".to_string());
    item.text = "Een feit met een lege scope.".to_string();
    assert!(declare(&item).is_err(), "whitespace must not pass as a scope");
}

/// THE ONE EXEMPT ID. See this ground's own doc comment above for the
/// defect: without it, the write `serve::setup_debt` and ground 27's own
/// `retract` both wait on is the one write a brand-new store - zero
/// scopes, by definition - could never accept.
#[test]
fn the_owner_setup_answers_may_be_declared_with_no_project() {
    let mut item = base(Kind::Report);
    item.id = crate::store::OWNER_SETUP_ANSWERS_ID.to_string();
    item.project = None;
    item.text = "reply length: short. language: Dutch. lanes: work only.".to_string();
    assert!(
        declare(&item).is_ok(),
        "the one item this gate itself is waiting for must not be refused for lacking the \
             one thing a brand-new store cannot yet supply"
    );
}

/// THE NARROW SCOPE THIS EXEMPTION MUST KEEP: the exact id, and nothing
/// that merely resembles it. Widening it by so much as a character would
/// reopen ground 21's own pile to any Report that shares a prefix.
#[test]
fn only_the_exact_id_is_exempt_a_lookalike_report_still_needs_a_scope() {
    let mut item = base(Kind::Report);
    item.id = "owner-setup-answers-2".to_string();
    item.project = None;
    item.text = "Dit lijkt op het antwoorden-item, maar is het niet.".to_string();
    let refusal = declare(&item).expect_err("only the exact id is exempt");
    assert_eq!(refusal.problem, NO_SCOPE_PROBLEM, "every other id still meets ground 21: {refusal:?}");
}

/// THE THOR BUG OUTCOME REPORT: about THOR itself, so it needs no scope -
/// but only when its id and its tag name one fingerprint.
#[test]
fn a_thor_bug_outcome_report_may_be_declared_with_no_project_and_nothing_that_resembles_it_may() {
    let mut item = base(Kind::Report);
    item.id = "thor-bug-hook-launch-1a2b3c4d".to_string();
    item.project = None;
    item.tags = vec!["thor-bug:hook-launch-1a2b3c4d".to_string()];
    item.text = "OUTCOME: shown to the owner, not pushed (test environment).".to_string();
    assert!(declare(&item).is_ok(), "the outcome of a bug candidate needs no scope");

    let mut other_tag = item.clone();
    other_tag.tags = vec!["thor-bug:something-else".to_string()];
    assert_eq!(declare(&other_tag).expect_err("tag of another fingerprint").problem, NO_SCOPE_PROBLEM);

    let mut no_tag = item.clone();
    no_tag.tags.clear();
    assert_eq!(declare(&no_tag).expect_err("no tag").problem, NO_SCOPE_PROBLEM);

    let mut other_id = item.clone();
    other_id.id = "my-thor-bug-hook-launch-1a2b3c4d".to_string();
    assert_eq!(declare(&other_id).expect_err("another id").problem, NO_SCOPE_PROBLEM);
}

#[test]
fn a_global_rule_naming_a_config_file_is_accepted() {
    // Measured false-positive class 1: a machine-level fact about a file
    // every project's session passes through. Refusing this would have
    // been 16 false refusals on settings.json alone.
    let item = global(Kind::Rule, "Voeg nooit een nieuwe hook toe aan de globale settings.json zonder expliciete goedkeuring vooraf.");
    assert!(declare(&item).is_ok());
}

#[test]
fn a_global_rule_naming_a_document_or_a_script_is_accepted() {
    // Measured false-positive classes 2 and 3: documentation and operator
    // scripts. Both are about every repository at once, or about the
    // machine, never about one repository's source.
    for text in [
        "De store wint van elk document, ook van CLAUDE.md en AGENTS.md.",
        "Verifieer voor elke publicatie met scripts/check-private-data.sh plus een strikte grep die 0 geeft.",
        "Bindt een service op een LAN-IP, voeg dan een extra binding toe in docker-compose.yml.",
    ] {
        // Ground 11 asks any rule that names something concrete whether it
        // can refuse. All three of these name a file and none of them can:
        // "run this script" and "add this binding" are omissions, and an
        // omission has no text whose presence betrays it. The tag is that
        // answer, and it keeps this test about scope, which is its subject.
        let mut item = global(Kind::Rule, text);
        item.tags = vec![format!(
            "{}an omission in 'the call' has no text whose presence betrays it",
            crate::store::NO_LITERAL_REASON_PREFIX
        )];
        assert!(declare(&item).is_ok(), "must stay writable: {text}");
    }
}

#[test]
fn a_global_rule_naming_a_javascript_library_is_accepted() {
    // Measured false-positive class 4, and the reason js/ts need a
    // directory before they count: a bare ".js" token is a library name
    // far more often than a file. Four of the five bare.js tokens among
    // the owner's global items were this exact library.
    let item = global(Kind::Rule, "Chart.js wikkelt canvas-events in een rAF-throttled proxy, dus een synthetische klik bereikt de handler nooit.");
    assert!(declare(&item).is_ok());
}

#[test]
fn a_global_rule_naming_a_javascript_file_by_path_is_refused() {
    // The other half of the js/ts rule: with a directory it is a file in
    // one repository again, and the library reading is gone.
    let item = global(Kind::Rule, "server/lib/pdf.js embedt het wordmark-lettertype via registerBrandFonts().");
    assert!(declare(&item).is_err());
}

#[test]
fn a_global_rule_naming_a_bare_role_file_is_accepted() {
    // `main.rs` names every project's entry point and no project's file -
    // the same reason ground 8 refuses it as a BINDING value. Reuses
    // `is_bare_role_name` rather than restating the list.
    let item = global(Kind::Rule, "Elke Rust-crate met een binary heeft een main.rs, en een lib.rs als ze ook een bibliotheek is.");
    assert!(declare(&item).is_ok());
}

#[test]
fn a_global_rule_naming_a_header_by_wildcard_is_accepted() {
    // Measured false-positive class 5: a toolchain header family, in no
    // repository at all. Found by simulating this ground against the live
    // store before shipping it, not by imagining cases.
    let item = global(Kind::Rule, "Pin lib_deps op de reeks die bij de espressif32-kern hoort, anders faalt de build op een ontbrekende esp32-hal-*.h header.");
    assert!(declare(&item).is_ok());
}

#[test]
fn a_version_number_is_never_read_as_a_file_name() {
    // "2.0" and "1.7.0" tokenise exactly like "guard.rs" does. A refusal
    // here would make most of the store's own history unwritable.
    let item = global(Kind::Rule, "Werk aan 2.0 eerst lokaal, met rmcp 1.7.0, en push pas wanneer het klaar is.");
    assert!(declare(&item).is_ok());
}

#[test]
fn a_global_revise_that_only_adds_the_project_is_accepted() {
    // The repair path for the 421 items that already exist: the gate must
    // let a global fact naming a source file be corrected INTO a scoped
    // one. If ground 19 refused this too, every one of them would be
    // frozen exactly as it is, which is worse than the defect.
    let existing = global(Kind::Orientation, "scope.rs herschrijft verbatim-UNC-paden in canonical_root.");
    let mut updated = existing.clone();
    updated.project = Some("The-AI-memory-bible".to_string());
    assert!(revise(&existing, &updated).is_ok());
}
