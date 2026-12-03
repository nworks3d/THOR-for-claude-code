use super::*;

/// The contradiction this guards against, and it would be an embarrassing
/// one: a memory whose own write gate refuses the starting notes it ships
/// with. Every refusal here is a real refusal, so this test is the gate
/// judging its own contract.
#[test]
fn the_gate_accepts_every_starting_note() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();

    let seeded = seed_working_contract(&db).unwrap();
    // The notes, the starter pack and the first-session list (a lookup item).
    assert_eq!(seeded.len(), working_contract().len() + workflow_starter_pack().len() + changelog_flow_notes().len() + helper_mode_notes().len() + 2);
    for s in &seeded {
        assert!(s.stored, "the gate refused its own starting note {}: {:?}", s.id, s.refusal);
    }
}

/// The seeded pack is the standing block of every new user, and the write
/// gate now refuses a pin that does not fit it (`model::store::capacity`).
/// So the pack must fit the session start block whole, with real room left
/// for the user's own first pinned notes, counted by the block builder the
/// hook itself uses and not by the gate's own count.
#[test]
fn the_seeded_pack_fits_the_session_start_block_with_room_to_spare() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    seed_working_contract(&db).unwrap();
    let store = EventStore::open_existing(&db).unwrap();
    let items = serve::session_start::select(&serve::live::always_candidates(&store).unwrap(), None);
    assert!(items.len() >= 20, "the pack is pinned: {} standing notes", items.len());
    let block = serve::session_start::render_within(&items, serve::session_start::HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert_eq!(block.hidden, 0, "the seeded pack must not cut one of its own notes: {:?}", block.hidden_ids);
    let spare = serve::session_start::HOOK_OUTPUT_LIMIT_BYTES - block.text.len();
    assert!(spare >= 1_500, "only {spare} bytes are left for the user's own pinned notes (pack: {} bytes)", block.text.len());
}

/// The defect this guards against: a starting note that is stored but
/// bound to nothing fires nowhere, so a new user gets an empty session
/// start and no sign that anything was seeded at all.
#[test]
fn every_starting_note_arrives_at_session_start() {
    for item in working_contract() {
        assert!(
            item.bindings.contains(&model::item::Binding::Always),
            "{} must be pinned, or it is seeded and then never seen",
            item.id
        );
        assert!(item.falsifier.is_some(), "{} must name what would prove it wrong", item.id);
        assert!(
            item.text.chars().count() <= 300,
            "{} is {} characters, over the limit the gate enforces",
            item.id,
            item.text.chars().count()
        );
    }
}

/// The defect this guards against: seeding on every run, which would push
/// the starting notes into a real memory on an upgrade. The CLI only calls this
/// for a store it just created; this proves the second call is refused
/// rather than quietly doubling everything up.
#[test]
fn seeding_twice_stores_nothing_the_second_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    seed_working_contract(&db).unwrap();

    let again = seed_working_contract(&db).unwrap();
    for s in &again {
        assert!(!s.stored, "{} was stored a second time - the memory now holds it twice", s.id);
    }
}

/// The defect `ensure_and_seed_store` exists to fix: a container's entry
/// point calling `mcp` straight against an empty volume got "no THOR
/// store at... this command never creates one" and nothing that speaks
/// the tool protocol. This is the whole bootstrap in one call, proving it
/// leaves a store with the full working contract (22 notes, matching
/// `working_contract().len()`), the workflow starter pack
/// (`workflow_starter_pack().len()` more) and the response-guard
/// rulebook, not the bare file `ensure_store` alone would leave.
#[test]
fn ensure_and_seed_store_creates_the_notes_and_the_rulebook_when_absent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");

    let report = ensure_and_seed_store(&db).unwrap();

    assert_eq!(report.store, StoreOutcome::Created);
    assert_eq!(working_contract().len(), 22, "this test's own claim of 22 starting notes is now stale");
    // 22 working-contract notes, the starter pack, and the first-session list.
    let want = 22 + workflow_starter_pack().len() + changelog_flow_notes().len() + helper_mode_notes().len() + 2;
    let stored = report.seeded.iter().filter(|s| s.stored).count();
    assert_eq!(stored, want, "expected all {want} starting notes to be stored, got {stored}");
    assert_eq!(report.rulebook.outcome, RulebookOutcome::Written);
    assert!(report.rulebook.path.exists(), "the rulebook path reported back must be the one actually written");
}

/// The other half of the same defect: a second start against a volume
/// that already holds a real memory (this container's own second run, or
/// a volume someone pointed at their existing store) must never reseed it
/// or touch the rulebook again - see `ensure_store` and
/// `seed_response_rulebook`'s own "only ever write into an absence"
/// stance, which this call inherits.
#[test]
fn ensure_and_seed_store_leaves_an_existing_store_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_and_seed_store(&db).unwrap();
    let before = fs::read(&db).unwrap();
    let rulebook_path = respond::default_rulebook_path(&db);
    let rulebook_before = fs::read(&rulebook_path).unwrap();

    let second = ensure_and_seed_store(&db).unwrap();

    assert_eq!(second.store, StoreOutcome::AlreadyThere);
    assert!(second.seeded.is_empty(), "a store that already existed must not be seeded again");
    assert_eq!(second.rulebook.outcome, RulebookOutcome::AlreadyThere);
    assert_eq!(fs::read(&db).unwrap(), before, "a second call must not write a single byte to the store");
    assert_eq!(fs::read(&rulebook_path).unwrap(), rulebook_before, "nor to the rulebook beside it");
}

/// The new starter note rides the same three tests above (they iterate
/// `working_contract()` generically), plus this one, targeted: its tags
/// are exactly `working-contract` - no seed carries a
/// `no-literal:` reason, which answers nothing any more.
#[test]
fn the_answer_guard_note_is_present_and_carries_no_literal_tag() {
    let items = working_contract();
    let note = items
        .iter()
        .find(|i| i.id == model::store::SETUP_NOTE_ID)
        .expect("the first-session answer-guard note must be part of the working contract");
    assert_eq!(note.kind, model::item::Kind::Rule);
    assert!(note.bindings.contains(&model::item::Binding::Always));
    assert!(note.falsifier.is_some());
    assert_eq!(
        note.tags,
        vec!["working-contract".to_string()],
        "a seed carries no reason tag"
    );
}

/// The first-session note is the one thing a fresh agent reads before it
/// has seen AGENTS.md, so it has to carry the way out by itself: say the
/// defaults, and that nothing waits for an answer.
#[test]
fn the_first_session_note_carries_the_defaults_in_its_own_words() {
    let note = working_contract().into_iter().find(|i| i.id == model::store::SETUP_NOTE_ID).unwrap();
    let lowered = note.text.to_lowercase();
    assert!(lowered.contains("default"), "{}", note.text);
    assert!(lowered.contains("owner-setup-answers"), "{}", note.text);
    assert!(note.text.chars().count() <= 300, "{} characters", note.text.chars().count());
}

/// Every seed is written with only its own tag - no `no-literal:`
/// reason (it answers nothing now) - and the one install command a seed
/// spells out names the store it registers into (`--db`, F7).
#[test]
fn no_seed_carries_a_reason_tag_and_the_install_seed_names_its_store() {
    for item in working_contract() {
        assert_eq!(item.tags, vec!["working-contract".to_string()], "{}", item.id);
        assert!(model::gate::unnamed_literals(&item).is_empty(), "{}", item.id);
    }
    let install = working_contract().into_iter().find(|i| i.id == "a-new-project-is-one-command").unwrap();
    assert!(install.text.contains("ONE command") && install.text.contains("first-session-questions"), "{}", install.text);
    // No flag and no backtick span: THOR builds no tooth from its own words.
    assert!(!install.text.contains("--") && !install.text.contains('`'), "{}", install.text);
}
