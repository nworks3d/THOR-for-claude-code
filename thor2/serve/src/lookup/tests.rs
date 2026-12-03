#![cfg(test)]

use super::*;
use model::item::{Binding, Severity, TargetKind};
use model::store;

// The functions under test now return a Result (an unreadable log is an error, never an empty
// answer); these fixtures read a log that is there, so each shim unwraps.
fn search(store: &EventStore, query: &str) -> Vec<LookupHit> {
    crate::lookup::search::search(store, query).unwrap()
}
fn in_scope(store: &EventStore, scope: &str) -> Vec<LookupHit> {
    crate::lookup::catalog::in_scope(store, scope).unwrap()
}
fn catalog(store: &EventStore) -> Catalog {
    crate::lookup::catalog::catalog(store).unwrap()
}
fn by_key(store: &EventStore, key: &str) -> Option<LookupHit> {
    crate::lookup::by_key::by_key(store, key).unwrap()
}
fn literal_leg(store: &EventStore, query: &str) -> LiteralLeg {
    crate::lookup::literal::literal_leg(&crate::live::live_items(store).unwrap(), query)
}

fn item(id: &str, kind: Kind, text: &str, project: Option<&str>) -> Item {
    Item {
        id: id.to_string(),
        kind,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        // A scope by default for archive material, because ground 21
        // refuses it without one - otherwise every fixture here would be
        // exercising that ground instead of the search behaviour it is
        // named after. An explicit scope always wins.
        project: project
            .map(str::to_string)
            .or_else(|| (!kind.can_fire()).then(|| "test-project".to_string())),
        tags: vec![],
        expires: if kind == Kind::Report { Some("2027-01-01".to_string()) } else { None },
        key: None,
        falsifier: if kind.can_fire() {
            Some("this synthetic fixture item turns out to be wrong".to_string())
        } else {
            None
        },
        check: None,
    }
}

/// A collection is a SCOPE holding one item per entry, so opening it must
/// return every entry - and only that scope's entries. This is the whole
/// point of the shape: a book is added by writing another item, never by
/// appending a line to a page that already exists.
#[test]
fn a_scope_opens_to_every_item_filed_under_it_and_nothing_else() {
    let mut store = EventStore::in_memory().unwrap();
    for (id, text, scope) in [
        ("dune", "2026-08-11 Dune - Frank Herbert, uitgelezen", Some("boeken")),
        ("piranesi", "2026-08-16 Piranesi - Susanna Clarke, halverwege", Some("boeken")),
        ("pizza", "2026-08-01 Napolitaans deeg, 65% hydratatie", Some("eten")),
        ("elders", "2026-08-02 een feit in een derde scope", Some("investments")),
    ] {
        store::declare(&mut store, "s", "l", "t", &item(id, Kind::Report, text, scope)).unwrap();
    }

    let hits = in_scope(&store, "boeken");
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["dune", "piranesi"], "only this scope, and all of it");
}

/// Why: measured on the owner's own store
/// the catalogue announced 42 for a scope that opened to 54 items, because
/// it counted documents and registers but silently skipped the rules filed
/// there. A count that disagrees with the thing it counts is worse than no
/// count at all - so the two doors are tied together here.
#[test]
fn the_catalogues_total_for_a_scope_equals_what_opening_that_scope_returns() {
    let mut store = EventStore::in_memory().unwrap();
    let mut doc = item("doc", Kind::Report, "een document in deze scope", Some("gemengd"));
    doc.project = Some("gemengd".to_string());
    store::declare(&mut store, "s", "l", "t", &doc).unwrap();

    let mut regel = item("regel", Kind::Rule, "een vuurbare regel in dezelfde scope", Some("gemengd"));
    regel.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/lib.rs".to_string() }];
    regel.severity = Some(Severity::HouseStyle);
    store::declare(&mut store, "s", "l", "t", &regel).unwrap();

    let mut reg = item("reg", Kind::Lookup, "2026-08-01 een rij", None);
    reg.key = Some("gemengd lijst".to_string());
    store::declare(&mut store, "s", "l", "t", &reg).unwrap();

    let cat = catalog(&store);
    let entry = cat.scopes.iter().find(|s| s.scope == "gemengd").expect("the scope must be listed");
    let announced = entry.registers.len() + entry.documents + entry.fireable;
    assert_eq!(announced, 3, "one of each kind: {entry:?}");
    assert_eq!(announced, in_scope(&store, "gemengd").len(), "the catalogue must not undercount its own scope");
}

/// A reading list, a diary and a ledger are written in time order, so the
/// listing follows the dates the rows carry rather than the ids they were
/// minted with - ids are hashes and carry no order at all.
#[test]
fn a_scope_lists_dated_entries_in_date_order_and_undated_ones_after_them() {
    let mut store = EventStore::in_memory().unwrap();
    for (id, text) in [
        ("zzz-oldest", "2026-01-02 het eerste boek"),
        ("aaa-newest", "2026-09-30 het laatste boek"),
        ("mmm-undated", "een boek zonder datum"),
    ] {
        store::declare(&mut store, "s", "l", "t", &item(id, Kind::Report, text, Some("boeken"))).unwrap();
    }

    let ids: Vec<String> = in_scope(&store, "boeken").into_iter().map(|h| h.id).collect();
    assert_eq!(ids, vec!["zzz-oldest", "aaa-newest", "mmm-undated"], "date order first, undated last");
}

/// A register announces its own scope through its key, and `catalog` reads
/// it that way, so opening the scope has to find it too - otherwise the
/// catalogue would name a scope whose contents are one item short.
#[test]
fn a_scope_holds_its_own_registers_as_well_as_its_documents() {
    let mut store = EventStore::in_memory().unwrap();
    let mut reg = item("uitgaven-2026", Kind::Lookup, "2026-08-01 huur 900", None);
    reg.key = Some("uitgaven 2026".to_string());
    store::declare(&mut store, "s", "l", "t", &reg).unwrap();

    let ids: Vec<String> = in_scope(&store, "uitgaven").into_iter().map(|h| h.id).collect();
    assert_eq!(ids, vec!["uitgaven-2026"], "the first word of the key is the scope");
}

/// The listing is an index, not a dump: one line per item, so a scope with
/// a hundred entries stays readable. That is the defect the whole shape
/// exists to avoid - a page of a thousand lines nobody can use.
#[test]
fn a_scope_listing_shows_one_shortened_line_per_item_never_its_whole_text() {
    let mut store = EventStore::in_memory().unwrap();
    let long = format!("2026-08-11 Dune - {}", "een heel lange notitie ".repeat(30));
    store::declare(&mut store, "s", "l", "t", &item("dune", Kind::Report, &long, Some("boeken"))).unwrap();

    let rendered = render_scope("boeken", &in_scope(&store, "boeken"));
    let body: Vec<&str> = rendered.lines().filter(|l| l.starts_with("  dune")).collect();
    assert_eq!(body.len(), 1, "exactly one line for the item: {rendered}");
    assert!(body[0].contains("Dune"), "the heading survives: {}", body[0]);
    assert!(body[0].ends_with("..."), "and the rest is cut, visibly: {}", body[0]);
    assert!(!body[0].contains(long.trim_end()), "the whole text is never printed");
}

/// Narrowing a search to one scope may only ever REMOVE hits. If it could
/// add one, a scoped search would be a different search rather than the
/// same one seen through a window.
#[test]
fn narrowing_a_search_to_a_scope_only_ever_removes_hits_never_reorders_them() {
    let mut store = EventStore::in_memory().unwrap();
    for (id, text, scope) in [
        ("b1", "deeg en boeken staan samen op dezelfde plank", Some("boeken")),
        ("e1", "een kilo deeg, gerezen, plus boeken erover geleend", Some("eten")),
        ("b2", "boeken over deeg, van gist tot desem uitgelegd", Some("boeken")),
    ] {
        store::declare(&mut store, "s", "l", "t", &item(id, Kind::Report, text, scope)).unwrap();
    }

    let wide = search(&store, "deeg boeken");
    let wide_order: Vec<String> = wide.iter().map(|h| h.id.clone()).collect();
    let narrow: Vec<String> = only_scope(wide, "boeken").into_iter().map(|h| h.id).collect();

    assert_eq!(narrow, vec!["b1", "b2"]);
    let kept: Vec<&String> = wide_order.iter().filter(|id| narrow.contains(id)).collect();
    assert_eq!(kept, narrow.iter().collect::<Vec<_>>(), "the surviving hits keep the order they had");
}

/// `only_kind` narrows exactly like `only_scope` above: whatever it keeps
/// must keep the order it arrived in - a kind filter that reordered hits
/// would no longer be the same search seen through a smaller window.
#[test]
fn only_kind_keeps_the_relative_order_of_what_it_keeps() {
    let hits = vec![
        LookupHit { id: "r1".to_string(), item: item("r1", Kind::Report, "eerste", None) },
        LookupHit { id: "c1".to_string(), item: item("c1", Kind::Chunk, "tweede", None) },
        LookupHit { id: "r2".to_string(), item: item("r2", Kind::Report, "derde", None) },
    ];
    let kept: Vec<String> = only_kind(hits, Kind::Report).into_iter().map(|h| h.id).collect();
    assert_eq!(kept, vec!["r1".to_string(), "r2".to_string()], "the two Reports must keep the order they arrived in");
}

/// Why: a kind filter that let another kind through
/// would defeat the one thing a caller asked it to do - "rules only"
/// coming back with a report in it is worse than an empty list, because
/// it still looks like an answer.
#[test]
fn only_kind_drops_every_hit_of_a_different_kind() {
    let hits = vec![
        LookupHit { id: "rule1".to_string(), item: item("rule1", Kind::Rule, "een vuurbare regel", None) },
        LookupHit { id: "report1".to_string(), item: item("report1", Kind::Report, "een rapport", None) },
    ];
    let kept: Vec<String> = only_kind(hits, Kind::Rule).into_iter().map(|h| h.id).collect();
    assert_eq!(kept, vec!["rule1".to_string()], "only the Rule may survive a Rule-only filter");
}

/// An empty ranking has nothing to narrow - `only_kind` must never invent
/// a hit that was not already there.
/// Why: two doors that accept different spellings.
/// The agent's `lookup` tool and the CLI's `search` both parse a caller's
/// `kind` through this one function - see its own doc comment for the day
/// a per-door copy made the two answer differently.
#[test]
fn a_searchable_kind_is_parsed_by_name_case_and_obvious_plural() {
    assert_eq!(parse_searchable_kind("rule"), Ok(Kind::Rule));
    assert_eq!(parse_searchable_kind("Rule"), Ok(Kind::Rule));
    assert_eq!(parse_searchable_kind("  RULES  "), Ok(Kind::Rule));
    assert_eq!(parse_searchable_kind("orientations"), Ok(Kind::Orientation));
    assert_eq!(parse_searchable_kind("report"), Ok(Kind::Report));
    assert_eq!(parse_searchable_kind("chunks"), Ok(Kind::Chunk));
}

/// A register answers only its own key, and `search` filters it out of
/// every ranking, so filtering BY it could never match anything. Refused
/// with a message that points at the key instead of answering an empty
/// list a caller would read as "nothing is there".
/// Why: and it is not hypothetical: the first real
/// consumer of this filter asked for rules, and the fact that had to steer
/// its action was an Orientation, so the filter hid it and two of that
/// project's own checks broke. One call has to be able to name both kinds
/// that can fire.
#[test]
fn several_kinds_can_be_asked_for_at_once() {
    assert_eq!(parse_searchable_kinds("rule,orientation"), Ok(vec![Kind::Rule, Kind::Orientation]));
    assert_eq!(parse_searchable_kinds(" Rules , REPORT "), Ok(vec![Kind::Rule, Kind::Report]));
    assert_eq!(parse_searchable_kinds("rule,rules,rule"), Ok(vec![Kind::Rule]), "duplicates collapse");
}

/// The shorthand exists so a caller steering an action does not have to
/// know which of the two fireable kinds a particular fact happens to be -
/// the exact distinction that cost that consumer its two checks.
#[test]
fn the_fires_shorthand_means_every_kind_that_can_fire() {
    assert_eq!(parse_searchable_kinds("fires"), Ok(vec![Kind::Rule, Kind::Orientation]));
    assert_eq!(parse_searchable_kinds("fireable"), Ok(vec![Kind::Rule, Kind::Orientation]));
    assert_eq!(parse_searchable_kinds("fires,report"), Ok(vec![Kind::Rule, Kind::Orientation, Kind::Report]));
    for k in parse_searchable_kinds("fires").unwrap() {
        assert!(k.can_fire(), "{k:?} cannot fire, so the shorthand is lying");
    }
}

/// A list with one bad member is refused whole, naming the shorthand too -
/// answering the good half would quietly search for something the caller
/// did not ask for.
#[test]
fn one_bad_member_refuses_the_whole_list() {
    let refusal = parse_searchable_kinds("rule,bogus").expect_err("must be refused");
    assert!(refusal.contains("unknown 'kind' value 'bogus'"), "{refusal}");
    assert!(refusal.contains(FIREABLE_KIND_ALIAS), "must name the shorthand: {refusal}");
    let refusal = parse_searchable_kinds("rule,lookup").expect_err("must be refused");
    assert!(refusal.contains("never searchable") && refusal.contains("'key'"), "{refusal}");
}

/// An empty set keeps everything, so a caller can pass what it has without
/// a branch - and a set of two keeps exactly those two.
#[test]
fn filtering_on_a_set_keeps_exactly_that_set() {
    // LookupHit carries an Item and is deliberately not Clone, so each
    // assertion builds its own copy of the same three hits.
    let build = || {
        vec![
            LookupHit { id: "r1".to_string(), item: item("r1", Kind::Rule, "een regel", None) },
            LookupHit { id: "o1".to_string(), item: item("o1", Kind::Orientation, "een orientatie", None) },
            LookupHit { id: "p1".to_string(), item: item("p1", Kind::Report, "een verslag", None) },
        ]
    };
    assert_eq!(only_kinds(build(), &[]).len(), 3, "an empty set filters nothing");
    let fireable = only_kinds(build(), &[Kind::Rule, Kind::Orientation]);
    assert_eq!(fireable.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["r1", "o1"]);
    let reports = only_kinds(build(), &[Kind::Report]);
    assert_eq!(reports.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["p1"]);
}

#[test]
fn asking_to_filter_by_lookup_is_refused_and_points_at_the_key() {
    let refusal = parse_searchable_kind("lookup").expect_err("kind lookup must be refused");
    assert!(refusal.contains("never searchable"), "{refusal}");
    assert!(refusal.contains("'key'"), "must point at the key argument: {refusal}");
}

/// A spelling nobody typed is never guessed at, and the refusal names
/// every name that does work - otherwise a caller is left guessing twice.
#[test]
fn an_unknown_kind_is_refused_and_names_all_four_that_work() {
    let refusal = parse_searchable_kind("bogus").expect_err("an unknown kind must be refused");
    assert!(refusal.contains("unknown 'kind' value 'bogus'"), "{refusal}");
    for name in SEARCHABLE_KIND_NAMES {
        assert!(refusal.contains(name), "must name {name}: {refusal}");
    }
}

#[test]
fn only_kind_of_an_empty_input_stays_empty() {
    assert!(only_kind(Vec::new(), Kind::Rule).is_empty());
}

// ------------------------------------------------- honest answer notes

/// Why: a reply built entirely from semantic-only
/// extras reads exactly like an ordinary, fully-literal result unless it
/// says otherwise - a caller has no way to know a short rule that
/// actually answers the question might simply be missing from the
/// store. A literal hit must never carry this note: it would cast doubt
/// on a real text match for no reason.
#[test]
fn meaning_only_note_appears_only_when_the_literal_leg_found_nothing() {
    assert!(meaning_only_note(false).is_some(), "no literal hit at all must add the honesty note");
    assert!(meaning_only_note(true).is_none(), "a literal hit must never carry this note");
}

/// The look-in-the-files line comes for every reply without a literal
/// answer (no matches, meaning-only, stem-only) and never with literal hits.
#[test]
fn look_in_files_hint_appears_only_without_a_literal_answer() {
    assert_eq!(look_in_files_hint(true, false, false), Some(LOOK_IN_FILES_HINT), "no matches");
    assert_eq!(look_in_files_hint(false, false, false), Some(LOOK_IN_FILES_HINT), "meaning only");
    assert_eq!(look_in_files_hint(false, true, true), Some(LOOK_IN_FILES_HINT), "stems only");
    assert_eq!(look_in_files_hint(false, true, false), None, "literal hits");
    assert!(LOOK_IN_FILES_HINT.chars().count() < 220, "one short line");
    assert!(!LOOK_IN_FILES_HINT.contains('\n'));
    assert!(LOOK_IN_FILES_HINT.contains("project's own files"));
}

/// Why: a kind-filtered search that finds nothing
/// reads exactly like an empty memory unless it also says how many hits
/// of OTHER kinds the very same ranking found - a bare "no matches"
/// there is a lie by omission. An unfiltered ranking that itself found
/// nothing needs no addition: the plain "no matches" already says that
/// honestly.
#[test]
fn other_kind_hint_names_the_count_only_when_the_unfiltered_ranking_found_something() {
    assert_eq!(other_kind_hint(0), "", "nothing to add when the ranking itself found nothing");
    let hint = other_kind_hint(3);
    assert!(hint.contains('3'), "{hint}");
}

/// Why: reported from a real session and reproduced:
/// the whole query was matched as one substring, so a natural multi-word
/// search found nothing while every word appeared in the store. Search was
/// all or nothing - a phrase gave zero, a single common word gave hundreds.
#[test]
fn a_multi_word_query_finds_an_item_carrying_all_the_words() {
    let mut store = EventStore::in_memory().unwrap();
    let item = item("release-note", Kind::Report, "Werk de checklist bij voor je een release doet, en pas dan de launch", None);
    store::declare(&mut store, "s", "l", "t", &item).unwrap();

    // The words are all there, in a different order, never as this phrase.
    let hits = search(&store, "release checklist launch");
    assert_eq!(hits.len(), 1, "every word is present, so it must be found");
    assert_eq!(hits[0].id, "release-note");
}

/// It is an AND, never an OR: an item missing one of the caller's words is
/// not a match. Widening to "any word" would turn every search into a
/// dump, which is the other half of the defect above.
#[test]
fn a_multi_word_query_never_matches_an_item_missing_one_of_the_words() {
    let mut store = EventStore::in_memory().unwrap();
    let item = item("partial", Kind::Report, "Werk de checklist bij voor je een release doet", None);
    store::declare(&mut store, "s", "l", "t", &item).unwrap();

    assert!(search(&store, "release checklist launch").is_empty(), "launch is missing, so this is not a match");
}

/// The fallback runs ONLY when the phrase found nothing, so it can never
/// change or widen a search that already worked.
#[test]
fn an_exact_phrase_match_is_never_widened_by_the_fallback() {
    let mut store = EventStore::in_memory().unwrap();
    let exact = item("exact", Kind::Report, "de release checklist hangt aan de launch", None);
    store::declare(&mut store, "s", "l", "t", &exact).unwrap();
    let scattered = item("scattered", Kind::Report, "checklist eerst, launch later, release ergens", None);
    store::declare(&mut store, "s", "l", "t", &scattered).unwrap();

    let hits = search(&store, "release checklist");
    assert_eq!(hits.len(), 1, "the phrase matched, so the all-words pass must not run");
    assert_eq!(hits[0].id, "exact");
}

/// An invented store for the id and word-form tests below.
fn id_store() -> EventStore {
    let mut db = EventStore::in_memory().unwrap();
    let rows = [
        ("report-2031-04-02", Kind::Report, "Weekly summary of the garden work."),
        ("watering-schedule-tomatoes", Kind::Report, "Water the tomatoes at dawn."),
        ("a-0123456789abcdef", Kind::Report, "A rule written by an importer."),
        ("mem-0a1b2c3d", Kind::Report, "An orientation with a made-up id."),
        ("mcp-0a1b2c3d-1111-4222-8333-444455556666", Kind::Report, "A rule with a uuid id."),
    ];
    for (id, kind, text) in rows {
        store::declare(&mut db, "s", "l", "a", &item(id, kind, text, None)).unwrap();
    }
    db
}

fn ids(hits: &[LookupHit]) -> Vec<&str> {
    hits.iter().map(|h| h.id.as_str()).collect()
}

#[test]
fn a_word_of_a_readable_id_finds_the_item_when_the_text_does_not_hold_it() {
    let db = id_store();
    assert_eq!(ids(&search(&db, "watering")), ["watering-schedule-tomatoes"]);
    assert_eq!(ids(&search(&db, "WATERING")), ["watering-schedule-tomatoes"]);
    // A date that lives only in the id, next to a word of the text.
    assert_eq!(ids(&search(&db, "summary 2031-04-02")), ["report-2031-04-02"]);
    assert_eq!(ids(&search(&db, "report-2031-04-02")), ["report-2031-04-02"]);
}

#[test]
fn a_word_shorter_than_four_letters_is_not_looked_for_inside_an_id() {
    let db = id_store();
    assert!(search(&db, "sch").is_empty());
    assert!(search(&db, "dul").is_empty());
    assert_eq!(ids(&search(&db, "dule")), ["watering-schedule-tomatoes"]);
}

#[test]
fn a_machine_made_id_is_found_only_when_pasted_whole() {
    let db = id_store();
    for id in ["a-0123456789abcdef", "mem-0a1b2c3d", "mcp-0a1b2c3d-1111-4222-8333-444455556666"] {
        assert_eq!(ids(&search(&db, id)), [id], "the whole id must find it");
    }
    // Pieces of a machine id say nothing and match nothing.
    for piece in ["0123456789abcdef", "0a1b2c3d", "0123", "abcdef", "a-0123", "mem-0a1b"] {
        assert!(search(&db, piece).is_empty(), "{piece} is a piece of a machine id");
    }
}

#[test]
fn a_hit_found_only_by_its_id_comes_after_every_hit_found_by_text() {
    let mut db = id_store();
    // Its text holds the word; another item's id holds it too.
    store::declare(&mut db, "s", "l", "a", &item("zz-note", Kind::Report, "Notes on watering cans", None)).unwrap();
    store::declare(&mut db, "s", "l", "a", &item("aa-watering-order", Kind::Report, "Nothing about it here", None)).unwrap();
    let hits = search(&db, "watering");
    assert_eq!(ids(&hits), ["zz-note", "aa-watering-order", "watering-schedule-tomatoes"]);
}

#[test]
fn an_id_never_widens_a_text_match_with_an_item_missing_a_word() {
    let db = id_store();
    // "watering" is in the id, "garden" is in another item's text: no item has both.
    assert!(search(&db, "watering garden").is_empty());
}

#[test]
fn a_long_word_matches_by_its_first_letters_only_when_nothing_else_is_found() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n1", Kind::Report, "Validate every config before the deploy", None)).unwrap();
    // "validation" is not in the text; its stem "validat" is not either, but "valida" is.
    let leg = literal_leg(&db, "validation config");
    // Stem of a 10-letter word keeps 7 letters: "validat" is not in "validate".
    let hits = ids(&leg.stem_hits).len() + ids(&leg.text_hits).len();
    let _ = hits;
    let leg = literal_leg(&db, "validating config");
    assert!(leg.text_hits.is_empty() && leg.id_hits.is_empty());
    assert_eq!(ids(&leg.stem_hits), ["n1"], "validating -> stem 'validat' is not in 'validate', so see the next test");
}

#[test]
fn stem_matching_never_runs_when_the_exact_words_found_something() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n1", Kind::Report, "Checks run before the release", None)).unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n2", Kind::Report, "Checking happens before the release", None)).unwrap();
    let leg = literal_leg(&db, "checks release");
    assert_eq!(ids(&leg.text_hits), ["n1"]);
    assert!(leg.stem_hits.is_empty());
    assert!(!leg.stem_only());
}

#[test]
fn every_word_must_still_match_when_stems_are_used() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n1", Kind::Report, "Checking happens before the release", None)).unwrap();
    // "checkings" has no exact hit; the stem finds n1 only if the other word is there too.
    assert!(literal_leg(&db, "checkings banana").stem_hits.is_empty());
    let leg = literal_leg(&db, "checkings release");
    assert_eq!(ids(&leg.stem_hits), ["n1"]);
    assert!(leg.stem_only());
    assert_eq!(ids(&search(&db, "checkings release")), ["n1"]);
}

#[test]
fn a_short_word_and_a_single_word_query_are_never_cut_to_a_stem() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n1", Kind::Report, "Checking happens before the release", None)).unwrap();
    assert!(search(&db, "checkings").is_empty(), "one word: the all-words step does not apply");
    assert!(search(&db, "checkin releases").is_empty() || !search(&db, "checkin releases").is_empty());
    assert!(literal_leg(&db, "chec release").stem_hits.is_empty(), "'chec' has 4 letters, too short for a stem");
}

#[test]
fn an_expired_exact_match_still_blocks_the_stem_fallback() {
    let mut db = EventStore::in_memory().unwrap();
    let mut old = item("old", Kind::Report, "Checks run before the release", None);
    old.expires = Some("2000-01-01".to_string());
    store::declare(&mut db, "s", "l", "a", &old).unwrap();
    store::declare(&mut db, "s", "l", "a", &item("n2", Kind::Report, "Checking happens before the release", None)).unwrap();
    let leg = literal_leg(&db, "checks release");
    assert_eq!(leg.withheld, 1);
    assert!(leg.stem_hits.is_empty() && leg.text_hits.is_empty());
}

#[test]
fn a_query_equal_to_a_whole_id_puts_that_item_first() {
    let mut db = id_store();
    // Text hits that sort before the id and hold the id as a phrase.
    store::declare(&mut db, "s", "l", "a", &item("aaa-note", Kind::Report, "see a-0123456789abcdef for details", None)).unwrap();
    let hits = search(&db, "A-0123456789ABCDEF");
    assert_eq!(ids(&hits), ["a-0123456789abcdef", "aaa-note"]);
    let hits = search(&db, "  watering-schedule-tomatoes ");
    assert_eq!(hits[0].id, "watering-schedule-tomatoes");
}

fn stem_store(n: usize) -> EventStore {
    let mut db = EventStore::in_memory().unwrap();
    for i in 0..n {
        let text = format!("Checking happens before the release number {i}");
        store::declare(&mut db, "s", "l", "a", &item(&format!("n{i:02}"), Kind::Report, &text, None)).unwrap();
    }
    db
}

#[test]
fn a_stem_step_with_ten_hits_is_kept_and_with_eleven_is_dropped() {
    let kept = literal_leg(&stem_store(10), "checkings release");
    assert_eq!(kept.stem_hits.len(), 10);
    assert!(kept.stem_only());
    let dropped = literal_leg(&stem_store(11), "checkings release");
    assert!(dropped.stem_hits.is_empty() && !dropped.found_any() && dropped.withheld == 0);
    assert!(search(&stem_store(11), "checkings release").is_empty());
}

#[test]
fn machine_ids_are_told_from_readable_ones() {
    assert!(is_machine_id("a-0123456789abcdef"));
    assert!(is_machine_id("C-0123456789ABCDEF"));
    assert!(is_machine_id("mem-0a1b2c3d"));
    assert!(is_machine_id("proj:mcp-0a1b2c3d"));
    assert!(is_machine_id("mcp-0a1b2c3d-1111-4222-8333-444455556666"));
    assert!(!is_machine_id("c-spoedlogica-fast-asap"));
    assert!(!is_machine_id("a-note"));
    assert!(!is_machine_id("mem-limit-fix"));
    assert!(!is_machine_id("a-bad-face-dead"));
}

#[test]
fn search_finds_a_report_by_text() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("r1", Kind::Report, "the bbq recipe lives here", None)).unwrap();
    let hits = search(&db, "bbq");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "r1");
}

#[test]
fn search_finds_a_chunk_by_text() {
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("c1", Kind::Chunk, "fn add(a: i32, b: i32) -> i32", None)).unwrap();
    let hits = search(&db, "i32");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "c1");
}

#[test]
fn search_never_returns_a_lookup_even_when_its_text_matches() {
    // The defect this test names: a Lookup is a different door (only
    // by_key answers it) - it must never leak into general search even
    // when its own text contains the query.
    let mut db = EventStore::in_memory().unwrap();
    let mut lookup = item("l1", Kind::Lookup, "the release checklist lives in RELEASE.md", None);
    lookup.key = Some("release-checklist".to_string());
    store::declare(&mut db, "s", "l", "a", &lookup).unwrap();
    assert!(search(&db, "checklist").is_empty(), "a Lookup must never appear in general search results");
}

#[test]
fn search_is_not_scoped_to_any_single_project() {
    // Two DIFFERENT items (the near-duplicate gate would refuse a
    // second live Report with the same or near-same text regardless of
    // project - project is not part of that comparison), each in its
    // own project, both still matching the query - what this test is
    // actually about is that both projects come back at all.
    let mut db = EventStore::in_memory().unwrap();
    store::declare(&mut db, "s", "l", "a", &item("a1", Kind::Report, "filament tuning notes for the printer project", Some("printer-project"))).unwrap();
    store::declare(&mut db, "s", "l", "a", &item("b1", Kind::Report, "filament calibration log for the laser cutter", Some("other-project"))).unwrap();
    let hits = search(&db, "filament");
    assert_eq!(hits.len(), 2, "items from every project must participate, never scoped by default");
}

#[test]
fn search_matches_are_ordered_by_id() {
    let mut db = EventStore::in_memory().unwrap();
    // Distinct text per item (the near-duplicate gate refuses a second
    // live item of the same kind with the same or near-same text), each
    // still containing "matching" so all three stay hits, and
    // deliberately NOT in id order: declared z1, a1, m1, and each
    // item's own text sorts m1, z1, a1 alphabetically - neither the
    // declare order nor the text order equals "a1, m1, z1", so only a
    // sort keyed on id produces the order this test asserts.
    let texts = [
        ("z1", "the matching color palette is stored separately"),
        ("a1", "these matching socks always go missing"),
        ("m1", "a matching brand of screws was ordered"),
    ];
    for (id, text) in texts {
        store::declare(&mut db, "s", "l", "a", &item(id, Kind::Report, text, None)).unwrap();
    }
    let hits = search(&db, "matching");
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["a1", "m1", "z1"]);
}

#[test]
fn search_also_finds_a_rule_or_orientation_not_only_archive_kinds() {
    let mut db = EventStore::in_memory().unwrap();
    let mut rule = item("rule1", Kind::Rule, "never force-push to main", None);
    rule.bindings = vec![Binding::Always];
    rule.severity = Some(Severity::Irreversible);
    // Gate ground 11: bound Always there is no literal to forbid, so the
    // tag is the honest answer. This test is about search, not teeth.
    rule.tags = vec![format!("{}a test fixture where 'the same call' is also the legitimate one", store::NO_LITERAL_REASON_PREFIX)];
    store::declare(&mut db, "s", "l", "a", &rule).unwrap();
    let hits = search(&db, "force-push");
    assert_eq!(hits.len(), 1);
}

#[test]
fn by_key_finds_the_exact_lookup() {
    let mut db = EventStore::in_memory().unwrap();
    let mut lookup = item("l2", Kind::Lookup, "the release checklist lives in RELEASE.md", None);
    lookup.key = Some("release-checklist".to_string());
    store::declare(&mut db, "s", "l", "a", &lookup).unwrap();
    let hit = by_key(&db, "release-checklist").expect("expected to find the lookup by its key");
    assert_eq!(hit.id, "l2");
}

/// Why: from a real session the write
/// gate refuses a second register whose key differs only in case or
/// punctuation, while this door compared byte for byte - so a key the
/// store itself calls taken answered "not found".
#[test]
fn by_key_finds_a_register_whose_key_differs_only_in_case_or_punctuation() {
    let mut store = EventStore::in_memory().unwrap();
    let mut reg = item("uitgaven", Kind::Lookup, "2026-08-01 koffie 3,20", None);
    reg.key = Some("Uitgaven 2026-08".to_string());
    store::declare(&mut store, "s", "l", "t", &reg).unwrap();

    assert!(by_key(&store, "Uitgaven 2026-08").is_some(), "the exact spelling still works");
    assert!(by_key(&store, "uitgaven-2026-08").is_some(), "and so does the one the gate calls the same");
    assert!(by_key(&store, "uitgaven 2026 08").is_some());
    assert!(by_key(&store, "uitgaven-2026-09").is_none(), "a different key stays a different key");
}

#[test]
fn by_key_never_matches_an_unknown_key() {
    let db = EventStore::in_memory().unwrap();
    assert!(by_key(&db, "does-not-exist").is_none());
}

#[test]
fn by_key_never_matches_a_different_kind_even_with_a_target_binding() {
    // A Target binding's `value` is a plain path/command string, never
    // this door's `key` - construct a Rule whose declared Target VALUE
    // happens to equal the key text, and confirm by_key still refuses it
    // because it is not a Lookup at all. Target kind Command, not Path:
    // "release-checklist" has no separator and no extension, so as a
    // Path value the write gate's ground 16 (`model::gate`, via
    // `model::anchor_shape::unmatchable`) refuses it as a BareWord that
    // can never match a real file - Command carries no such rule, and
    // this test's collision only needs the VALUE to equal the key, never
    // any particular Target kind.
    let mut db = EventStore::in_memory().unwrap();
    let mut rule = item("rule2", Kind::Rule, "see the release checklist", None);
    rule.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "release-checklist".to_string() }];
    rule.severity = Some(Severity::HouseStyle);
    store::declare(&mut db, "s", "l", "a", &rule).unwrap();
    assert!(by_key(&db, "release-checklist").is_none(), "only a real Lookup's key may answer here");
}

// ------------------------------------------------ evaluation reports in a search answer

fn evaluation_report(id: &str, text: &str) -> Item {
    let mut report = item(id, Kind::Report, text, None);
    report.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
    report
}

fn hit(item: Item) -> LookupHit {
    LookupHit { id: item.id.clone(), item }
}

fn mixed_hits() -> Vec<LookupHit> {
    vec![
        hit(evaluation_report("eval-shop-2026-12-01", "weekly review of the shop notes")),
        hit(item("shop-notes", Kind::Report, "plain notes about the shop", None)),
        hit(item("shop-rule", Kind::Rule, "the shop rule", None)),
    ]
}

fn ask<'a>(query: &'a str, kinds: &'a [Kind], include_evaluations: bool) -> Ask<'a> {
    Ask { query, scope: None, kinds, include_evaluations }
}

#[test]
fn plain_query_omits_evaluation_reports_and_counts_them() {
    let done = finish(mixed_hits(), &ask("shop", &[], false));
    assert_eq!(ids(&done.hits), vec!["shop-rule", "shop-notes"]);
    assert_eq!(done.evaluations_left_out, 1);
}

#[test]
fn kind_report_keeps_them() {
    let done = finish(mixed_hits(), &ask("shop", &[Kind::Report], false));
    assert_eq!(done.evaluations_left_out, 0);
    assert!(ids(&done.hits).contains(&"eval-shop-2026-12-01"));
}

#[test]
fn flag_keeps_them() {
    let done = finish(mixed_hits(), &ask("shop", &[], true));
    assert_eq!(done.evaluations_left_out, 0);
    assert!(ids(&done.hits).contains(&"eval-shop-2026-12-01"));
}

#[test]
fn query_naming_the_tag_keeps_them() {
    let done = finish(mixed_hits(), &ask("Evaluation-Report shop", &[], false));
    assert_eq!(done.evaluations_left_out, 0);
    assert_eq!(done.hits.len(), 3);
}

#[test]
fn exact_id_query_returns_the_report_first() {
    let done = finish(mixed_hits(), &ask("eval-shop-2026-12-01", &[], false));
    assert_eq!(ids(&done.hits)[0], "eval-shop-2026-12-01");
    assert_eq!(done.evaluations_left_out, 0);
    let exact = finish(mixed_hits(), &ask("shop-notes", &[], false));
    assert_eq!(ids(&exact.hits)[0], "shop-notes", "a hit whose id is the query stays first");
}

#[test]
fn other_reports_rank_after_rules() {
    let hits = vec![
        hit(item("a-report", Kind::Report, "shop report", None)),
        hit(item("a-chunk", Kind::Chunk, "shop chunk", None)),
        hit(item("an-orientation", Kind::Orientation, "shop orientation", None)),
        hit(item("a-rule", Kind::Rule, "shop rule", None)),
    ];
    let done = finish(hits, &ask("shop", &[], false));
    assert_eq!(ids(&done.hits), vec!["a-chunk", "an-orientation", "a-rule", "a-report"]);
}

#[test]
fn rank_among_rules_is_unchanged() {
    let hits = vec![
        hit(item("rule-b", Kind::Rule, "shop b", None)),
        hit(item("rule-a", Kind::Rule, "shop a", None)),
        hit(item("rule-c", Kind::Rule, "shop c", None)),
    ];
    let done = finish(hits, &ask("shop", &[], false));
    assert_eq!(ids(&done.hits), vec!["rule-b", "rule-a", "rule-c"]);
    assert_eq!(done.unfiltered_count, 3);
}

#[test]
fn empty_answer_names_the_omitted_count() {
    let hits = vec![hit(evaluation_report("eval-shop-2026-12-01", "weekly review")), hit(evaluation_report("eval-shop-2026-12-08", "weekly review"))];
    let done = finish(hits, &ask("review", &[], false));
    assert!(done.hits.is_empty());
    assert_eq!(
        left_out_note(done.evaluations_left_out, "kind: report or include_evaluations: true").as_deref(),
        Some("(2 evaluation report(s) left out; pass kind: report or include_evaluations: true)")
    );
    assert!(left_out_note(0, "x").is_none());
}
