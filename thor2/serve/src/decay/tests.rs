#![cfg(test)]

use super::*;
use model::item::{Binding, Item, Kind};

fn item_of(id: &str, bindings: Vec<Binding>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: format!("rule {id}"),
        bindings,
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

fn bound(id: &str) -> Item {
    item_of(
        id,
        vec![Binding::Target { kind: model::item::TargetKind::Path, value: format!("src/{id}.rs") }],
    )
}

fn pinned(id: &str) -> Item {
    item_of(id, vec![Binding::Always])
}

fn ranked_from(item: Item) -> RankedItem {
    RankedItem { id: item.id.clone(), item, via: None }
}

/// A context where `id` was called noise `n` times and served a lot.
fn called_noise(id: &str, n: usize) -> DecayContext {
    let mut noise = HashMap::new();
    noise.insert(id.to_string(), NoiseTally::placeless(n));
    DecayContext { ever_marked_useful: HashSet::new(), noise, flow_off: HashSet::new() }
}

/// What is kept between calls is what the log says, after every kind of write that can
/// change it: a verdict, a verdict at a place, a mark of usefulness, and a rewrite of the
/// note (which starts its verdicts again). The kept file is really used in between.
#[test]
fn the_kept_folds_follow_every_verdict_and_every_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let kept = dir.path().join("thor.db.verdict-folds.json");
    let mut store = EventStore::new(&db).unwrap();
    let mut note = bound("i1");
    note.falsifier = Some("the rule turns out wrong".to_string());
    note.project = Some("demo".to_string());
    model::store::declare(&mut store, "s", "l", "a", &note).unwrap();
    let same = |store: &EventStore, what: &str| {
        let (kept_useful, kept_noise) = kept_folds(store);
        let (useful, noise) = DecayContext::folds(store);
        assert_eq!((kept_useful, kept_noise), (useful, noise), "{what}");
    };
    same(&store, "a new memory");
    assert!(kept.exists(), "the folds are kept beside the memory");
    for n in 0..NOISE_MARKS_BEFORE_STALE {
        crate::mark::record_noise(&mut store, "s", "l", "a", &format!("2026-08-0{}T00:00:00Z", n + 1), "i1", None).unwrap();
        same(&store, "after a noise mark");
    }
    assert!(DecayContext::load(&store).is_stale(&note), "the marks count through the kept folds");
    let stamp = std::fs::read_to_string(&kept).unwrap();
    same(&store, "asked again with nothing written");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), stamp, "nothing written, nothing worked out again");
    let mut rewritten = note.clone();
    rewritten.text = "rule i1, said another way".to_string();
    model::store::revise(&mut store, "s", "l", "a", &note, &rewritten).unwrap();
    same(&store, "after the note was rewritten");
    assert!(!DecayContext::load(&store).is_stale(&rewritten), "a rewrite starts its verdicts again");
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-08-09T00:00:00Z", "i1", None).unwrap();
    same(&store, "after a mark of usefulness");
    // A kept file that does not belong to this state of the log is not used.
    std::fs::write(&kept, stamp).unwrap();
    same(&store, "with a kept file of an older state");
}

#[test]
fn one_noise_judgement_is_not_enough() {
    assert!(
        !called_noise("i1", NOISE_MARKS_BEFORE_STALE - 1).is_stale(&bound("i1")),
        "a rule can fire once in the wrong place and still be right"
    );
}

#[test]
fn the_second_noise_judgement_retires_it() {
    assert!(called_noise("i1", NOISE_MARKS_BEFORE_STALE).is_stale(&bound("i1")));
}

/// A store in which `id` was delivered in `sessions` different sessions and nobody judged it.
fn served_and_never_judged(id: &str, sessions: usize) -> DecayContext {
    let mut store = EventStore::in_memory().unwrap();
    for n in 0..sessions {
        let session = format!("s{n}");
        crate::deliver::record_delivery(
            &mut store,
            &session,
            &session,
            crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
            "2026-08-01T00:00:00Z",
            &[id.to_string()],
        );
    }
    DecayContext::load(&store)
}

/// Decay must not retire on a SERVING count with no mark of usefulness: firing often is what
/// relevance looks like, so the most-used rules would go first.
#[test]
fn a_serving_count_alone_never_retires_anything() {
    let decay = served_and_never_judged("hot-1", NOISE_MARKS_BEFORE_STALE * 50);
    assert!(
        !decay.is_stale(&bound("hot-1")),
        "served constantly, never marked either way - that says nothing bad about it"
    );
}

/// The owner runs several sessions at once, so one restart serves every standing
/// rule several times. A pin is already a mark of usefulness; it comes down by an
/// unpin.
#[test]
fn a_pinned_rule_never_decays_however_often_it_is_called_noise() {
    assert!(
        !called_noise("pin-1", NOISE_MARKS_BEFORE_STALE * 50).is_stale(&pinned("pin-1")),
        "an Always-bound rule is the owner's own standing choice"
    );
}

/// Built from real events, in order, because ORDER is the whole
/// point: a mark of usefulness clears the noise recorded BEFORE it.
fn judged(id: &str, verdicts: &[bool]) -> DecayContext {
    let mut store = EventStore::in_memory().unwrap();
    for (n, useful) in verdicts.iter().enumerate() {
        let at = format!("2026-08-{:02}T00:00:00Z", n + 1);
        if *useful {
            crate::mark::record_useful(&mut store, "s", "l", "a", &at, id, None).unwrap();
        } else {
            crate::mark::record_noise(&mut store, "s", "l", "a", &at, id, None).unwrap();
        }
    }
    DecayContext::load(&store)
}

#[test]
fn a_mark_of_usefulness_clears_the_noise_recorded_before_it() {
    let mut verdicts = vec![false; NOISE_MARKS_BEFORE_STALE * 20];
    verdicts.push(true);
    assert!(!judged("i1", &verdicts).is_stale(&bound("i1")), "a later verdict settles it");
}

/// Why: found independently by two reviews on
/// "Ever marked useful" made one verdict permanent, and the
/// judgement debt asks first about the items served most often - the ones
/// already winning every place. So the only maintenance loop in the
/// system quietly made the dominant items immortal, and the cheapest
/// answer was the one that did it. The latest verdict counts now.
#[test]
fn noise_after_a_mark_of_usefulness_still_retires_it() {
    let mut verdicts = vec![true];
    verdicts.extend(std::iter::repeat_n(false, NOISE_MARKS_BEFORE_STALE));
    assert!(
        judged("i1", &verdicts).is_stale(&bound("i1")),
        "a verdict from before must not outrank one made later with better information"
    );
}

/// A rule stored for real, so its revisions are on the log in order.
fn stored_rule(store: &mut EventStore, id: &str, text: &str, check: Option<model::item::Check>) -> Item {
    let mut item = item_of(id, vec![Binding::Moment(intent::Action::Commit)]);
    item.text = text.to_string();
    item.falsifier = Some("it stops being true".to_string());
    item.check = check;
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    item
}

/// A revision written raw, as an older binary could have written it: the
/// write gate's own view of the change is not what is under test here.
fn revise_raw(store: &mut EventStore, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    store.append_mutate_checked("s", "l", "a", thor_core::event_store::EventKind::FactRevised, &item.id, None, &body).unwrap();
}

fn noise_n(store: &mut EventStore, id: &str, n: usize) {
    for i in 0..n {
        let at = format!("2026-09-{:02}T00:00:00Z", i + 1);
        crate::mark::record_noise(store, "s", "l", "a", &at, id, None).unwrap();
    }
}

/// The control: nothing changes the rule, so two noise marks still retire
/// a plain note: a revision check must not weaken decay for an unrevised note.
#[test]
fn an_unrevised_plain_note_with_two_noise_marks_still_decays() {
    let mut store = EventStore::in_memory().unwrap();
    let item = stored_rule(&mut store, "plain", "a plain note", None);
    noise_n(&mut store, "plain", NOISE_MARKS_BEFORE_STALE);
    assert!(DecayContext::load(&store).is_stale(&item));
}

/// THE LIVE CASE (mechanische-agentbrief-verbiedt-subagenten): two noise
/// marks judged an OLD text; the rule was then rewritten. The verdict
/// judged the old version, so it must not retire the new one.
#[test]
fn noise_marks_from_before_a_text_revision_do_not_count() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = stored_rule(&mut store, "rewritten", "the old text", None);
    noise_n(&mut store, "rewritten", NOISE_MARKS_BEFORE_STALE);
    assert!(DecayContext::load(&store).is_stale(&item), "fixture sanity: retired before the revision");
    item.text = "a better text".to_string();
    revise_raw(&mut store, &item);
    assert!(!DecayContext::load(&store).is_stale(&item), "a verdict on the old text retired the new one");
    // Noise on the NEW version counts again, from zero.
    noise_n(&mut store, "rewritten", NOISE_MARKS_BEFORE_STALE);
    assert!(DecayContext::load(&store).is_stale(&item));
}

#[test]
fn noise_marks_from_before_a_check_or_binding_change_do_not_count() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = stored_rule(&mut store, "gains-teeth", "same text", None);
    noise_n(&mut store, "gains-teeth", NOISE_MARKS_BEFORE_STALE);
    item.bindings = vec![Binding::Moment(intent::Action::Push)];
    revise_raw(&mut store, &item);
    assert!(!DecayContext::load(&store).is_stale(&item), "a binding change must clear older verdicts");

    let mut store = EventStore::in_memory().unwrap();
    let mut item = stored_rule(&mut store, "gains-check", "same text", None);
    noise_n(&mut store, "gains-check", NOISE_MARKS_BEFORE_STALE);
    item.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
    revise_raw(&mut store, &item);
    // Compare through a plain note's own view: the count itself, not the
    // refusing-rule exemption (which the next test covers).
    let mut as_note = item.clone();
    as_note.check = None;
    assert!(!DecayContext::load(&store).is_stale(&as_note), "a check change must clear older verdicts");
}

/// A revision that changes neither text, check nor bindings (a tag, a
/// severity, the falsifier) judged the same rule: the verdicts stand.
#[test]
fn a_revision_that_changes_only_tags_keeps_the_verdicts() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = stored_rule(&mut store, "retagged", "same text", None);
    noise_n(&mut store, "retagged", NOISE_MARKS_BEFORE_STALE);
    item.tags = vec!["housekeeping".to_string()];
    revise_raw(&mut store, &item);
    assert!(DecayContext::load(&store).is_stale(&item));
}

/// The decay context as it was loaded before the verdict-only pass: two
/// folds over the whole log (`usefulness::ever_marked_useful`,
/// `noise_since_last_useful`, both still there) and a look at the revisions
/// of every id at the threshold. Kept here as the oracle.
fn load_by_the_old_folds(store: &EventStore) -> (HashSet<String>, HashMap<String, usize>) {
    let mut noise = crate::usefulness::noise_since_last_useful(store);
    for (id, count) in noise.iter_mut() {
        if *count < NOISE_MARKS_BEFORE_STALE {
            continue;
        }
        *count = crate::usefulness::tally_since_last_change(store, id).total();
    }
    (crate::usefulness::ever_marked_useful(store), noise)
}

/// What the context holds, as the plain counts the old folds produced (a
/// store with no place in any verdict has only placeless marks).
fn counts_of(decay: &DecayContext) -> HashMap<String, usize> {
    decay.noise.iter().map(|(id, tally)| (id.clone(), tally.total())).collect()
}

fn serve_n(store: &mut EventStore, id: &str, n: usize) {
    for _ in 0..n {
        store
            .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, id, None, "{}")
            .unwrap();
    }
}

/// The hook loads the decay context on every call, so it reads only the
/// verdict events now. It must find exactly what the two whole-log folds
/// found: the same ids ever marked useful, the same noise counts (a useful
/// mark resets, a revision of text, check or bindings resets, a tag change
/// does not), with firings and revisions interleaved.
#[test]
fn the_verdict_only_pass_equals_the_old_whole_log_folds() {
    let mut store = EventStore::in_memory().unwrap();
    stored_rule(&mut store, "a", "text a", None);
    let mut b = stored_rule(&mut store, "b", "text b", None);
    let mut c = stored_rule(&mut store, "c", "text c", None);
    stored_rule(&mut store, "d", "text d", None);
    stored_rule(&mut store, "e", "text e", None);
    serve_n(&mut store, "a", 3);
    noise_n(&mut store, "a", 3);
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-10-01T00:00:00Z", "a", None).unwrap();
    serve_n(&mut store, "b", 2);
    noise_n(&mut store, "b", 2);
    b.text = "text b rewritten".to_string();
    revise_raw(&mut store, &b);
    noise_n(&mut store, "b", 1);
    serve_n(&mut store, "a", 2);
    noise_n(&mut store, "a", 1);
    noise_n(&mut store, "c", 2);
    c.tags = vec!["only-a-tag".to_string()];
    revise_raw(&mut store, &c);
    noise_n(&mut store, "d", 4);
    crate::mark::record_useful(&mut store, "s", "l", "a", "2026-10-02T00:00:00Z", "e", None).unwrap();
    noise_n(&mut store, "ghost", 2);
    serve_n(&mut store, "d", 5);

    let now = DecayContext::load(&store);
    let old = load_by_the_old_folds(&store);
    assert_eq!(now.ever_marked_useful, old.0);
    assert_eq!(counts_of(&now), old.1);
    // And the fixture really exercises each branch.
    assert!(now.was_ever_marked_useful("a") && now.was_ever_marked_useful("e") && !now.was_ever_marked_useful("d"));
    let counts = counts_of(&now);
    assert_eq!(counts.get("a"), Some(&1), "noise after the useful mark");
    assert_eq!(counts.get("b"), Some(&1), "a text revision cleared the older verdicts");
    assert_eq!(counts.get("c"), Some(&2), "a tag change keeps them");
    assert_eq!(counts.get("d"), Some(&4));
    assert_eq!(counts.get("e"), Some(&0));
}

/// The same equality on a store file opened the way the hook opens it
/// (read-only), so the connection that runs the narrow query is the real one.
#[test]
fn the_verdict_only_pass_equals_the_old_folds_on_a_read_only_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    {
        let mut store = EventStore::new(&path).unwrap();
        stored_rule(&mut store, "a", "text a", None);
        serve_n(&mut store, "a", 4);
        noise_n(&mut store, "a", 2);
        crate::mark::record_useful(&mut store, "s", "l", "a", "2026-10-01T00:00:00Z", "a", None).unwrap();
        noise_n(&mut store, "a", 2);
    }
    let reader = EventStore::open_read_only(&path).unwrap();
    let now = DecayContext::load(&reader);
    let old = load_by_the_old_folds(&reader);
    assert_eq!(now.ever_marked_useful, old.0);
    assert_eq!(counts_of(&now), old.1);
    assert_eq!(counts_of(&now).get("a"), Some(&2));
}

/// FIX 2: a rule whose check can refuse is never retired from showing,
/// however many noise marks it has. The guard refuses with it whether or
/// not decay hides it, so hiding it means a refusal from a rule the user
/// is never shown.
#[test]
fn a_rule_whose_check_can_refuse_never_decays() {
    for check in [
        model::item::Check::Forbidden { literals: vec!["--force".to_string()] },
        model::item::Check::Requires { when: "Agent".to_string(), required: vec!["model".to_string()], exempt: Vec::new() },
        model::item::Check::Absent { path: "a.txt".to_string(), literal: "x".to_string() },
        model::item::Check::AbsentAll { path: "a.txt".to_string(), literals: vec!["x".to_string()] },
        model::item::Check::Contains { path: "a.txt".to_string(), literal: "x".to_string() },
    ] {
        let mut item = bound("armed");
        item.check = Some(check.clone());
        assert!(
            !called_noise("armed", NOISE_MARKS_BEFORE_STALE * 10).is_stale(&item),
            "a refusing rule must stay shown: {check:?}"
        );
    }
}

/// A check that cannot refuse (a path_exists currency proof) is not an
/// exemption: that rule can only inform, and decay still applies.
#[test]
fn a_rule_whose_check_cannot_refuse_still_decays() {
    let mut item = bound("informs");
    item.check = Some(model::item::Check::PathExists { path: "a.txt".to_string() });
    assert!(called_noise("informs", NOISE_MARKS_BEFORE_STALE).is_stale(&item));
}

/// Noise called on one item says nothing about another that nobody judged.
#[test]
fn an_item_nobody_judged_is_never_stale() {
    assert!(!DecayContext::empty().is_stale(&bound("never-judged")));
    let decay = judged("noisy", &vec![false; NOISE_MARKS_BEFORE_STALE * 3]);
    assert!(decay.is_stale(&bound("noisy")), "the fixture's judged item does retire");
    assert!(!decay.is_stale(&bound("never-judged")), "the one nobody judged stays");
}

#[test]
fn retain_live_drops_only_the_retired_item_and_keeps_order() {
    let mut noise = HashMap::new();
    noise.insert("noisy-1".to_string(), NoiseTally::placeless(NOISE_MARKS_BEFORE_STALE));
    let decay = DecayContext { ever_marked_useful: HashSet::new(), noise, flow_off: HashSet::new() };
    let items = vec![ranked_from(bound("first")), ranked_from(bound("noisy-1")), ranked_from(bound("last"))];
    let ids: Vec<String> = retain_live(items, &decay).iter().map(|r| r.id.clone()).collect();
    assert_eq!(ids, vec!["first".to_string(), "last".to_string()]);
}

/// Reversible by design: this is a fold over the log re-evaluated every
/// call, never a persisted flag, so a later mark of usefulness simply
/// yields a different answer with nothing to undo.
#[test]
fn decay_is_reversible_a_mark_after_the_fact_un_stales_it() {
    let mut verdicts = vec![false; NOISE_MARKS_BEFORE_STALE];
    assert!(judged("i1", &verdicts).is_stale(&bound("i1")), "fixture sanity: retired before any mark");
    verdicts.push(true);
    assert!(!judged("i1", &verdicts).is_stale(&bound("i1")));
}

// ---------------------------------------------------- noise per place

fn two_files() -> Item {
    let mut item = item_of(
        "two-files",
        vec![
            Binding::Target { kind: model::item::TargetKind::Path, value: "src/a.rs".to_string() },
            Binding::Target { kind: model::item::TargetKind::Path, value: "src/b.rs".to_string() },
        ],
    );
    item.project = Some("p".to_string());
    item
}

fn touching(path: &str) -> ServeInput {
    let mut input = ServeInput::default();
    input.add_file(path);
    input
}

fn mark_at(store: &mut EventStore, id: &str, noise: bool, n: usize, place: Option<&str>) {
    for i in 0..n {
        let at = format!("2026-11-{:02}T00:00:00Z", i + 1);
        if noise {
            crate::mark::record_noise_at(store, "s", "l", "a", &crate::mark::MarkVerdict { marked_at: &at, id, att: None, place }).unwrap();
        } else {
            crate::mark::record_useful_at(store, "s", "l", "a", &crate::mark::MarkVerdict { marked_at: &at, id, att: None, place }).unwrap();
        }
    }
}

fn declared_two_files(store: &mut EventStore) -> Item {
    let mut item = two_files();
    item.falsifier = Some("it stops being true".to_string());
    model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    item
}

/// THE POINT: two noise marks at one place silence the note THERE and
/// nowhere else.
#[test]
fn two_noise_marks_at_one_place_silence_it_there_only() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, NOISE_MARKS_BEFORE_STALE, Some("path:src/a.rs"));
    let decay = DecayContext::load(&store);
    assert!(decay.is_stale_at(&item, &touching("src/a.rs")), "silenced at the place it was called noise at");
    assert!(!decay.is_stale_at(&item, &touching("src/b.rs")), "still served at its other place");
    assert!(!decay.is_stale(&item), "and not stale everywhere");
    let ids = |input: &ServeInput| -> Vec<String> {
        retain_live_at(vec![ranked_from(item.clone())], &decay, input).iter().map(|r| r.id.clone()).collect()
    };
    assert!(ids(&touching("src/a.rs")).is_empty());
    assert_eq!(ids(&touching("src/b.rs")), vec!["two-files".to_string()]);
}

#[test]
fn one_noise_mark_per_place_silences_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, 1, Some("path:src/a.rs"));
    mark_at(&mut store, "two-files", true, 1, Some("path:src/b.rs"));
    let decay = DecayContext::load(&store);
    assert!(!decay.is_stale_at(&item, &touching("src/a.rs")) && !decay.is_stale_at(&item, &touching("src/b.rs")));
}

/// OLD STORES BEHAVE AS BEFORE: two marks with no place silence the note
/// everywhere, whatever the place.
#[test]
fn two_placeless_noise_marks_still_silence_it_everywhere() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, NOISE_MARKS_BEFORE_STALE, None);
    let decay = DecayContext::load(&store);
    assert!(decay.is_stale(&item));
    assert!(decay.is_stale_at(&item, &touching("src/a.rs")) && decay.is_stale_at(&item, &touching("src/b.rs")));
    assert!(decay.is_stale_at(&item, &touching("somewhere/else.rs")));
}

#[test]
fn one_placeless_mark_and_one_placed_mark_do_not_add_up() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, 1, None);
    mark_at(&mut store, "two-files", true, 1, Some("path:src/a.rs"));
    let decay = DecayContext::load(&store);
    assert!(!decay.is_stale_at(&item, &touching("src/a.rs")));
}

/// Marks at three different places say the note is wrong in general.
#[test]
fn noise_at_three_different_places_silences_it_everywhere() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    for place in ["path:src/a.rs", "path:src/b.rs", "command:cargo"] {
        mark_at(&mut store, "two-files", true, 1, Some(place));
    }
    let decay = DecayContext::load(&store);
    assert!(decay.is_stale(&item), "three places, one mark each");
    assert!(decay.is_stale_at(&item, &touching("src/never-seen.rs")));
    // Two places are not enough.
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    for place in ["path:src/a.rs", "path:src/b.rs"] {
        mark_at(&mut store, "two-files", true, 1, Some(place));
    }
    assert!(!DecayContext::load(&store).is_stale(&item));
}

/// A useful mark at a place clears that place's noise only; a placeless one
/// clears them all, as it always did.
#[test]
fn a_useful_mark_at_a_place_clears_that_places_noise() {
    let mut store = EventStore::in_memory().unwrap();
    let item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, NOISE_MARKS_BEFORE_STALE, Some("path:src/a.rs"));
    mark_at(&mut store, "two-files", true, NOISE_MARKS_BEFORE_STALE, Some("path:src/b.rs"));
    let decay = DecayContext::load(&store);
    assert!(decay.is_stale_at(&item, &touching("src/a.rs")) && decay.is_stale_at(&item, &touching("src/b.rs")));
    mark_at(&mut store, "two-files", false, 1, Some("path:src/a.rs"));
    let decay = DecayContext::load(&store);
    assert!(!decay.is_stale_at(&item, &touching("src/a.rs")), "brought back where it was confirmed");
    assert!(decay.is_stale_at(&item, &touching("src/b.rs")), "the other place stays silenced");
    mark_at(&mut store, "two-files", false, 1, None);
    let decay = DecayContext::load(&store);
    assert!(!decay.is_stale_at(&item, &touching("src/b.rs")), "a placeless useful mark clears every place");
}

/// A verdict judged the version served when it was given: a rewrite clears
/// the marks at every place.
#[test]
fn a_text_change_clears_the_noise_at_every_place() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = declared_two_files(&mut store);
    mark_at(&mut store, "two-files", true, NOISE_MARKS_BEFORE_STALE, Some("path:src/a.rs"));
    assert!(DecayContext::load(&store).is_stale_at(&item, &touching("src/a.rs")));
    item.text = "a better text".to_string();
    revise_raw(&mut store, &item);
    assert!(!DecayContext::load(&store).is_stale_at(&item, &touching("src/a.rs")));
}

#[test]
fn a_pinned_or_refusing_item_is_never_silenced_at_a_place() {
    let mut armed = two_files();
    armed.check = Some(model::item::Check::Forbidden { literals: vec!["--force".to_string()] });
    let mut decay = DecayContext::empty();
    decay.noise.insert("two-files".to_string(), NoiseTally { placeless: 0, places: [("path:src/a.rs".to_string(), 5)].into() });
    assert!(!decay.is_stale_at(&armed, &touching("src/a.rs")), "a rule whose check can refuse stays shown");
    let mut pinned = two_files();
    pinned.bindings.push(Binding::Always);
    assert!(!decay.is_stale_at(&pinned, &touching("src/a.rs")), "a pinned note is never hidden");
}

/// A command place, as a serving records it: the command text reaches the
/// binding, so the place a mark derives from the trigger is the binding's.
#[test]
fn a_trigger_names_the_binding_it_reached() {
    let item = item_of(
        "cmd",
        vec![
            Binding::Target { kind: model::item::TargetKind::Command, value: "git push".to_string() },
            Binding::Target { kind: model::item::TargetKind::Path, value: "src/a.rs".to_string() },
        ],
    );
    assert_eq!(crate::rank::places_of_trigger(&item, "git push origin main"), vec!["command:git push".to_string()]);
    assert_eq!(crate::rank::places_of_trigger(&item, "src/a.rs"), vec!["path:src/a.rs".to_string()]);
    assert!(crate::rank::places_of_trigger(&item, "ls -la").is_empty());
    assert_eq!(crate::rank::resolve_place(&item, "src\\a.rs").unwrap(), "path:src/a.rs");
    assert_eq!(crate::rank::resolve_place(&item, "command:git push").unwrap(), "command:git push");
    assert!(crate::rank::resolve_place(&item, "src/zzz.rs").unwrap_err().contains("command:git push"));
}

/// The session start, the overflow pins and the doctor's standing block select pinned notes only, and
/// decay never retires a pinned note, so none of them filters through `retain_live`.
#[test]
fn what_the_session_start_selects_is_never_retired_by_decay() {
    let overflow = {
        let mut item = pinned("over-1");
        item.tags.push(model::store::OVERFLOW_PIN_TAG.to_string());
        item
    };
    let candidates: Vec<crate::live::LiveItem> = [pinned("pin-1"), overflow, bound("moment-1")]
        .into_iter()
        .map(|item| crate::live::LiveItem { id: item.id.clone(), item })
        .collect();
    let mut noise = HashMap::new();
    for id in ["pin-1", "over-1", "moment-1"] {
        noise.insert(id.to_string(), NoiseTally::placeless(NOISE_MARKS_BEFORE_STALE * 50));
    }
    let decay = DecayContext { ever_marked_useful: HashSet::new(), noise, flow_off: HashSet::new() };
    let selected = crate::session_start::select(&candidates, None);
    let selected_overflow = crate::session_start::select_overflow(&candidates, None);
    assert_eq!(selected.len() + selected_overflow.len(), 2, "only the pinned notes are selected");
    for ranked in selected.iter().chain(&selected_overflow) {
        assert!(!decay.is_stale(&ranked.item), "{} is pinned, so decay must not retire it", ranked.id);
    }
    assert!(decay.is_stale(&bound("moment-1")), "a note bound to a place does decay, which is why the surfaces that select those filter");
}
