use super::*;

fn bound_to(id: &str, nth: usize, moment: intent::Action, severity: Option<Severity>) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Moment(moment)];
    item.severity = severity;
    item
}

/// Why: an item every one of whose bindings is already full of heavier
/// rivals would be stored, fire nowhere, and nothing would say so (CONTRACT
/// R1 names this case). Severity
/// is compared before closeness, so no future moment can lift it in - it
/// is not unlucky, it is unreachable.
#[test]
fn an_item_that_can_never_reach_a_block_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let heavy = bound_to(&format!("heavy-{i}"), i, intent::Action::Commit, Some(Severity::Irreversible));
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let light = bound_to("light-one", 8, intent::Action::Commit, Some(Severity::HouseStyle));
    let err = declare(&mut store, "s", "l", "t", &light).expect_err("it can never be shown");
    let msg = format!("{err}");
    assert!(msg.contains("never reach a block"), "the refusal must say why: {msg}");
    assert!(msg.contains("heavy-"), "and name what holds the places: {msg}");
    // The fix text must not float "or raise its severity
    // if that is honestly what it is" as one of the ways out - exactly
    // the compensating knob the evaluation routine forbids (it pushes a
    // heavier warning out to show a lighter one). That INVITATION must
    // be gone; the new text still names the same three words, but only
    // inside a PROHIBITION ("Do not raise its severity"), which is why
    // this checks the old lead-in specifically rather than banning the
    // phrase outright.
    assert!(!msg.contains("or raise its severity"), "must not invite winning the place by raising severity: {msg}");
    assert!(
        msg.contains("Do not raise its severity to win the place"),
        "must say plainly why not, instead: {msg}"
    );
}

/// The other half, and the reason the refusal is narrow: a rival of the
/// SAME weight might still lose to this item on closeness at some future
/// moment. Refusing on that would be refusing on a guess, which is how a
/// gate teaches people to route around it.
#[test]
fn a_full_pool_of_equals_is_a_note_and_never_a_refusal() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS + 2 {
        let peer = bound_to(&format!("peer-{i}"), i, intent::Action::Commit, Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &peer).expect("fixture must store");
    }
    let another = bound_to("another-peer", 8, intent::Action::Commit, Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &another).expect("an equal must still be storable");

    match capacity(&store, &another).unwrap() {
        Capacity::Crowded(note) => assert!(note.contains("same weight or heavier"), "{note}"),
        other => panic!("a full pool of equals must be reported, got {other:?}"),
    }
}

/// A second binding that is free saves the item: it is only dead when
/// EVERY door is shut. Refusing while one is open would delete a fact that
/// works perfectly well somewhere else.
#[test]
fn one_free_binding_is_enough_to_be_storable() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let heavy = bound_to(&format!("h-{i}"), i, intent::Action::Commit, Some(Severity::Irreversible));
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let mut light = bound_to("two-doors", 8, intent::Action::Commit, Some(Severity::HouseStyle));
    light.bindings.push(Binding::Target { kind: TargetKind::Path, value: "src/lonely.rs".to_string() });
    declare(&mut store, "s", "l", "t", &light).expect("the free target binding must save it");
}

/// Why: a Dir-bound rival must not compete with a Path-bound item. The
/// opposite belief rests on a file touch offering the parent directory as a
/// second target, and it does not: `ServeInput::add_file` adds
/// one target, a Path, and `normalize::target_matches` refuses a kind
/// mismatch, so that pool is never assembled anywhere. (The false sentence
/// itself is not repeated here; `serve/tests/
/// a_comment_never_claims_what_the_code_does_not_do.rs` fails if it comes
/// back, because copying it from one file to another is how it spread.)
///
/// This count decides a REFUSAL, so an over-count is not an error in the
/// safe direction: it refuses an honest write for rivals it will never
/// meet. Two independent reviews found it the same evening, both by
/// reading `input.rs` rather than the comment that claimed otherwise.
///
/// FOUR RIVALS, NOT SIX. This fixture over-provisions the Dir
/// anchor on purpose, to prove a refusal survives more rivals than the cap
/// needs. Since `full_reliable_anchor` now refuses a FIFTH Dir-bound
/// arrival at the very same anchor too - the same "no crowding" rule this
/// test is not about - the fixture can no longer be built past the cap
/// through the front door, so it stops at exactly `MAX_ITEMS`, which is
/// still every bit as full.
#[test]
fn a_directory_bound_rival_now_shares_the_pool_of_a_file_inside_it() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let mut heavy = sample_with(&format!("dir-{i}"), DISTINCT[i % DISTINCT.len()]);
        heavy.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];
        heavy.severity = Some(Severity::Irreversible);
        declare(&mut store, "s", "l", "t", &heavy).expect("fixture must store");
    }
    let mut light = sample_with("newcomer", "a webhook retry backs off before it gives up entirely");
    light.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/deep/mod.rs".to_string() }];
    light.severity = Some(Severity::HouseStyle);

    // BEFORE this write went through, because a directory
    // anchor could not reach a file inside it at all - which also meant
    // those four rules were silent at every file they were written for.
    // Now they do reach it, so they are real rivals and the count says
    // so. The refusal names them, and a heavier or more precise binding
    // is the way past it.
    let refused = declare(&mut store, "s", "l", "t", &light)
        .expect_err("four heavier rivals at a place with four seats is exactly what crowding means");
    let said = format!("{refused:?}");
    assert!(said.contains("src/deep/mod.rs"), "the place it could not get into: {said}");
    assert!(said.contains("dir-0"), "and who is holding it: {said}");
}

/// A note, never a refusal: a directory anchor is a legitimate thing to
/// write. But its breadth has to be SAID, because a rule about a whole
/// tree reads like a rule about the file you are touching, and is served
/// after one.
///
/// `Capacity::Broad`, not `Capacity::Crowded`, - see
/// `Capacity::Broad`'s own doc comment for the measured case a shared
/// shape with `Crowded` caused: `crowding_debt` (`bin/serve/crowding.rs`) read
/// this exact note as a rival pool being full and nagged the writer to
/// fold, re-anchor, or tag the item crowded-on-purpose, for a place that
/// was never actually full.
#[test]
fn a_directory_only_item_is_told_how_broadly_it_reaches() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = sample_with("dir-only", "a webhook retry backs off before it gives up entirely");
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];

    match capacity(&store, &item).unwrap() {
        Capacity::Broad(note) => {
            assert!(note.contains("DIRECTORY"), "{note}");
            assert!(note.contains("every file inside that directory"), "how far it reaches: {note}");
            assert!(note.contains("read AFTER"), "and where that puts it in the order: {note}");
        }
        other => panic!("a directory-only item must be warned about, with Broad specifically, got {other:?}"),
    }
    declare(&mut store, "s", "l", "t", &item).expect("a note never refuses the write");

    // A Path binding beside it takes the note away, because then the item
    // really is reachable at a file touch.
    let mut reachable = sample_with("dir-plus-path", "the estimator rounds a quote up to whole cents");
    reachable.bindings = vec![
        Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() },
        Binding::Target { kind: TargetKind::Path, value: "src/deep/mod.rs".to_string() },
    ];
    assert!(
        matches!(capacity(&store, &reachable).unwrap(), Capacity::Fine),
        "a path binding beside the directory makes it reachable"
    );
}

/// A pinned item is never in a pool: session start serves every pin in
/// full and caps nothing, so a pin cannot take another pin's place.
/// Counting them would refuse writes for crowding that does not exist.
#[test]
fn a_pinned_item_is_never_refused_for_crowding() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS + 3 {
        let mut pin = sample_with(&format!("pin-{i}"), DISTINCT[i % DISTINCT.len()]);
        pin.bindings = vec![Binding::Always];
        pin.severity = Some(Severity::Irreversible);
        declare(&mut store, "s", "l", "t", &pin).expect("fixture must store");
    }
    let mut another = sample_with("pin-more", "a webhook retry backs off before it gives up entirely");
    another.bindings = vec![Binding::Always];
    another.severity = Some(Severity::HouseStyle);
    declare(&mut store, "s", "l", "t", &another).expect("a pin never competes for a place");
}

/// Why: a gate that only NOTES a full pool of equals, and never refuses it,
/// lets an agent ignore the note and move on. A Path binding's sitting
/// rivals are countable exactly the way `full_reliable_anchor` requires, so
/// a refusal is provable, not a guess -
/// see that function's own doc comment for why a Moment binding still
/// only gets the note (`a_full_pool_of_equals_is_a_note_and_never_a_refusal`
/// above proves that half is unchanged).
#[test]
fn a_fifth_equal_weight_fact_on_a_full_path_anchor_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/config.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("newcomer", 8, "src/shared/config.rs", Some(Severity::Costly));
    let err = declare(&mut store, "s", "l", "t", &newcomer).expect_err("the anchor already holds the cap");
    let msg = format!("{err}");
    assert!(msg.contains("src/shared/config.rs"), "names the place: {msg}");
    assert!(msg.contains("sit-0"), "names a sitting fact so the agent can choose: {msg}");
    assert!(msg.contains("fold"), "says how to make room: {msg}");
    assert!(msg.contains("no crowding, no loose ends"), "names the rule by its own words: {msg}");
    // Field test 14 (collect C1): an agent stored the refused fact as an
    // unbound Report instead. A Report never fires, so the refusal says so.
    assert!(msg.contains("A Report never fires"), "warns that a Report is no way out: {msg}");
    // Field test 2: each occupant's severity AND whether it
    // carries a check, so the writer can tell a description from a guard.
    assert!(msg.contains("'sit-0' (costly, no check)"), "severity and check status per occupant: {msg}");
}

/// The other half of the same defect: a HEAVIER newcomer is not a free
/// pass either. Neither the hopeless check (needs rivals STRICTLY
/// heavier) nor the equal-or-heavier note (needs rivals AT LEAST as
/// heavy) ever looks at a rival LIGHTER than the newcomer, so before this
/// fix a heavier arrival on a full anchor of lighter facts sailed through
/// both unmentioned, silently bumping the lightest one.
#[test]
fn a_heavier_fact_on_a_full_path_anchor_is_also_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("light-{i}"), i, "src/shared/legacy.rs", Some(Severity::HouseStyle));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("heavy-newcomer", 8, "src/shared/legacy.rs", Some(Severity::Irreversible));
    let err = declare(&mut store, "s", "l", "t", &newcomer)
        .expect_err("a heavier arrival must not silently displace a lighter sitting fact");
    assert!(format!("{err}").contains("light-0"), "{err}");
}

/// A place under the cap is exactly as free as it looks - three sitting
/// facts leave a fourth seat open, no fold or archive required.
#[test]
fn a_path_anchor_with_room_accepts_one_more() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS - 1 {
        let sitting = path_bound(&format!("room-{i}"), i, "src/shared/roomy.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("fits", 8, "src/shared/roomy.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &newcomer).expect("three sitting facts leave a fourth seat open");
}

/// The scope is "Path, Dir or Command", not "Path alone" - a Command
/// anchor at capacity is counted and refused the same way.
#[test]
fn a_command_anchor_at_capacity_is_also_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let mut sitting = sample_with(&format!("cmd-{i}"), DISTINCT[i % DISTINCT.len()]);
        sitting.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: "terraform apply".to_string() }];
        // Heavy and anchored to a command, so ground 11 (continued) asks
        // its own sharper question here - this fixture is about a FULL
        // anchor, not about teeth, and answers it so the two grounds stay
        // testable apart.
        sitting.tags.push(format!(
            "{}this fixture fills an anchor where 'the same text' is also legitimate",
            crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
        ));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let mut newcomer = sample_with("cmd-newcomer", "a webhook retry backs off before it gives up entirely");
    newcomer.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "terraform apply".to_string() }];
    newcomer.tags.push(format!(
        "{}this fixture fills an anchor where 'the same text' is also legitimate",
        crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
    ));
    declare(&mut store, "s", "l", "t", &newcomer).expect_err("a full Command anchor refuses too");
}

/// Clearing room first, then writing, is exactly the order the refusal's
/// own fix text asks for - retracting one sitting fact is enough on its
/// own for the write that was refused a moment ago to go through
/// untouched.
#[test]
fn retracting_a_sitting_fact_clears_room_for_the_next_write() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/queue.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let newcomer = path_bound("newcomer", 8, "src/shared/queue.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &newcomer).expect_err("fixture sanity: the anchor starts full");

    retract(&mut store, "s", "l", "t", "sit-0", "folded into 'sit-1'", None).unwrap();
    declare(&mut store, "s", "l", "t", &newcomer).expect("one retraction is enough room");
}

/// The fold order the refusal itself recommends - revise the survivor to
/// carry the point BEFORE retracting the one it absorbs - must not be
/// refused for standing exactly where it already stood: `full_reliable_
/// anchor` only judges a binding new to this write, never one the item
/// already carried, so the survivor can be revised while the anchor is
/// still at capacity.
#[test]
fn revising_a_sitting_fact_in_place_on_a_full_anchor_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/worker.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let existing = show(&store, "sit-0").unwrap();
    let mut folded = existing.clone();
    folded.text = format!("{} - and also covers the point sit-1 made", existing.text);
    revise(&mut store, "s", "l", "t", &existing, &folded)
        .expect("revising a sitting fact in place must not be refused for a crowd it did not add to");
}

/// A revise that ADDS a Path/Dir/Command binding the item did not already
/// carry is a genuinely new arrival at that anchor, and `revise` judges it
/// exactly like `declare` would.
#[test]
fn revise_adding_a_new_binding_onto_a_full_anchor_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = path_bound(&format!("sit-{i}"), i, "src/shared/gateway.rs", Some(Severity::Costly));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let elsewhere = path_bound("elsewhere", 8, "src/shared/other.rs", Some(Severity::Costly));
    declare(&mut store, "s", "l", "t", &elsewhere).expect("fixture must store");

    let existing = show(&store, "elsewhere").unwrap();
    let mut widened = existing.clone();
    widened.bindings.push(Binding::Target { kind: TargetKind::Path, value: "src/shared/gateway.rs".to_string() });
    revise(&mut store, "s", "l", "t", &existing, &widened)
        .expect_err("adding a binding to a full anchor is a new arrival there, judged as one");
}

fn command_bound(id: &str, nth: usize, command: &str) -> Item {
    let mut item = sample_with(id, DISTINCT[nth % DISTINCT.len()]);
    item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: command.to_string() }];
    item
}

/// Why: a full command anchor (`node tools/push.mjs`, four facts) could be
/// dodged by binding the new rule to the narrower `node tools/push.mjs
/// 10.0.0.5`. Counting rivals as path strings would make the broad anchor no
/// rival; at runtime (`shell::reaches_any`) the broad anchor reaches every
/// call the narrow one is meant for, so the new rule would be crowded out the
/// moment it lands.
#[test]
fn a_narrower_command_anchor_under_a_full_broader_one_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let narrow = command_bound("narrow", 8, "node tools/push.mjs 10.0.0.5");
    let err = declare(&mut store, "s", "l", "t", &narrow).expect_err("the broad anchor reaches every call the narrow one does");
    let msg = format!("{err}");
    assert!(msg.contains("sit-0"), "the refusal must name the occupants: {msg}");
    assert!(msg.contains("fold, move or archive"), "and the three exits: {msg}");
}

/// The other direction of the same runtime relation: a new BROAD anchor
/// fires on the calls four existing narrower rules fire on.
#[test]
fn a_broader_command_anchor_over_four_narrower_ones_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs 10.0.0.5");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let broad = command_bound("broad", 8, "node tools/push.mjs");
    declare(&mut store, "s", "l", "t", &broad).expect_err("the narrow anchors fire on calls the broad one fires on");
}

/// Narrower anchors only crowd a broad one when a single call reaches them
/// all: four DIFFERENT `node tools/push.mjs <host>` anchors never fire on
/// the same call, so a broad `node tools/push.mjs` rule is not displaced.
#[test]
fn a_broad_command_anchor_over_unrelated_narrower_ones_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, &format!("node tools/push.mjs host-{i}"));
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    let broad = command_bound("broad", 8, "node tools/push.mjs");
    declare(&mut store, "s", "l", "t", &broad).expect("no single call reaches all four narrower anchors");
}

/// A command that shares only its first word, and is not a word prefix of
/// the other, never fires on the same calls: not a rival.
#[test]
fn a_command_anchor_that_is_not_a_word_prefix_is_not_a_rival() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    for (n, other) in ["node other.mjs", "node tools/push.mjs.bak", "node tools/push", "nodejs tools/push.mjs"].iter().enumerate() {
        let unrelated = command_bound(&format!("unrelated-{n}"), 4 + n, other);
        declare(&mut store, "s", "l", "t", &unrelated)
            .unwrap_or_else(|e| panic!("'{other}' is no word prefix of 'node tools/push.mjs': {e}"));
    }
}

/// An existing crowded item is never demoted or re-checked: revising it in
/// place (same command binding) is judged only for bindings new to the
/// write.
#[test]
fn an_existing_crowded_command_item_is_untouched() {
    let mut store = EventStore::in_memory().unwrap();
    for i in 0..crate::item::MAX_ITEMS {
        let sitting = command_bound(&format!("sit-{i}"), i, "node tools/push.mjs");
        declare(&mut store, "s", "l", "t", &sitting).expect("fixture must store");
    }
    // Crowded already: stored through a back door, as a pre-fix write.
    let crowded = command_bound("crowded", 8, "node tools/push.mjs 10.0.0.5");
    seed_live(&mut store, &crowded);
    let existing = show(&store, "crowded").unwrap();
    let mut reworded = existing.clone();
    reworded.text = format!("{} - reworded", existing.text);
    revise(&mut store, "s", "l", "t", &existing, &reworded).expect("a binding the item already stood on is never refused");
}
