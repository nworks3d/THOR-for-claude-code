use super::*;

fn big_report(id: &str, text: String) -> RememberArgs {
    RememberArgs { text, expires: Some("2027-01-01".to_string()), ..blank_report(id) }
}

/// Field case: a lookup returned 115k to 175k characters and Claude Code
/// refused it. Long Report bodies are cut with their id and the way to read
/// the rest; a short rule stays whole and keeps its rank.
#[tokio::test]
async fn a_lookup_answer_is_capped_and_a_short_rule_is_never_pushed_out_by_a_long_report() {
    let srv = server_knowing(&["test-project"]);
    for n in 0..12 {
        let words: Vec<String> = (0..900).map(|i| format!("w{n}x{i}")).collect();
        let text = format!("zebrafish evaluation report {n}: {}", words.join(" "));
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report(&format!("long-report-{n:02}"), text))).await;
        assert!(stored.starts_with("stored"), "{stored}");
    }
    stored(&srv, "short-zebrafish-rule", "A zebrafish rule that is short and must stay whole.").await;

    let reply = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("zebrafish".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.chars().count() <= 20_000, "{} characters", reply.chars().count());
    assert!(reply.contains("A zebrafish rule that is short and must stay whole."), "the short rule stays whole: {reply}");
    assert!(reply.contains("short-zebrafish-rule"), "{reply}");
    assert!(reply.contains("use get with id long-report-"), "a cut hit names its id and get: {reply}");
    let cut_line = reply.lines().last().unwrap_or("");
    assert!(cut_line.contains("12 result(s) above were cut"), "the reply ends with how many were cut: {reply}");
}

#[tokio::test]
async fn a_lookup_answer_that_fits_is_not_changed_and_says_nothing_about_cuts() {
    let srv = server_knowing(&["test-project"]);
    let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report("small-1", "a short octopus note".to_string()))).await;
    assert!(stored.starts_with("stored"), "{stored}");
    let reply = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("octopus".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.contains("small-1 (Report): a short octopus note\n"), "{reply}");
    assert!(!reply.contains("cut"), "{reply}");
}

#[test]
fn the_cap_cuts_only_what_it_must() {
    let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
    // Fits whole: nothing is cut.
    let (lines, cut) = lookup_hit_lines(&[hit("a", 100), hit("b", 200)], 18_500);
    assert_eq!(cut, 0);
    assert!(!lines.contains("cut"), "{lines}");
    // Two long, one short: only the long ones are cut, the short one is whole.
    let hits = [hit("long-1", 50_000), hit("short", 80), hit("long-2", 50_000)];
    let (lines, cut) = lookup_hit_lines(&hits, 18_500);
    assert_eq!(cut, 2);
    assert!(lines.chars().count() <= 18_500, "{} characters", lines.chars().count());
    assert!(lines.contains(&format!("short (Report): {}\n", "x".repeat(80))), "the short hit is whole");
    assert!(lines.contains("use get with id long-1 for the rest") && lines.contains("use get with id long-2 for the rest"));
    assert!(lines.find("long-1").unwrap() < lines.find("short").unwrap() && lines.find("short").unwrap() < lines.find("long-2").unwrap(), "order is kept");
    // The cut keeps the first part, on a character boundary.
    let (lines, _) = lookup_hit_lines(&[("e".to_string(), "e (Report): ".to_string(), "\u{e9}".repeat(40_000))], 1_000);
    assert!(lines.starts_with("e (Report): \u{e9}\u{e9}"), "{}", &lines[..40]);
    // Even 25 huge hits keep a readable first part each.
    let many: Vec<_> = (0..25).map(|n| hit(&format!("r{n:02}"), 100_000)).collect();
    let (lines, cut) = lookup_hit_lines(&many, 18_500);
    assert_eq!(cut, 25);
    assert!(lines.chars().count() <= 20_000, "{} characters", lines.chars().count());
}

/// A lookup of a whole id shows that item whole and the items that only mention it short.
#[test]
fn a_lookup_of_a_whole_id_shows_that_item_whole_and_the_rest_short() {
    let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
    let hits = [hit("the-rule", 290), hit("long-report-1", 9_000), hit("long-report-2", 9_000), hit("short-note", 120)];
    let (plain, _) = lookup_lines_for(&hits, 18_500, false);
    assert!(plain.chars().count() > 15_000, "without an exact id the long reports fill the answer");
    let (lines, cut) = lookup_lines_for(&hits, 18_500, true);
    assert!(lines.starts_with(&format!("the-rule (Report): {}\n(the query is this item's own id", "x".repeat(290))), "{}", &lines[..120]);
    assert!(lines.chars().count() < 1_700, "{} characters", lines.chars().count());
    assert_eq!(cut, 2, "the two long reports are cut, the short note is whole");
    assert!(lines.contains("use get with id long-report-1") && lines.contains(&format!("short-note (Report): {}\n", "x".repeat(120))));
    // A huge item under its own id is still held to the limit.
    let (huge, _) = lookup_lines_for(&[hit("big", 60_000), hit("other", 5_000)], 18_500, true);
    assert!(huge.chars().count() <= 18_700, "{}", huge.chars().count());
}

#[tokio::test]
async fn lookup_finds_across_project_boundaries() {
    // Named after the defect it prevents: session start scopes to a
    // project on purpose, but lookup (surface 4) must not - an item
    // declared under a DIFFERENT project must still come back.
    let srv = server_knowing(&["project-a", "project-b"]);
    let mut a = RememberArgs {
        kind: "report".to_string(),
        expires: Some("2027-01-01".to_string()),
        falsifier: None,
        always: false,
        project: Some("project-a".to_string()),
        ..blank_report("cross-proj-a")
    };
    // Distinct text on purpose (past the near-duplicate refusal in
    // model::store::declare, which is keyed on kind + text and does not
    // itself look at project) - "filament" is what the lookup query
    // below matches on, and it appears in both without the two texts
    // being the same fact reworded.
    a.text = "shared filament tuning notes for PLA nozzle temperature".to_string();
    let mut b = RememberArgs { project: Some("project-b".to_string()), ..blank_report("cross-proj-b") };
    b.text = "shared filament tuning notes for ABS bed adhesion settings".to_string();
    b.expires = Some("2027-01-01".to_string());

    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(a)).await.starts_with("stored"));
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(b)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("filament".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.contains("cross-proj-a"), "{reply}");
    assert!(reply.contains("cross-proj-b"), "expected an item from a different project too: {reply}");
}

/// The agent's tool and the CLI's `search` finish an answer through one function
/// (`serve::lookup::finish`): evaluation reports are left out and counted, and come back on
/// `kind: report`, on `include_evaluations`, and on an exact id.
#[tokio::test]
async fn both_doors_onto_lookup_leave_out_evaluation_reports_alike() {
    let srv = server_knowing(&["test-project"]);
    let mut weekly = blank_report("eval-shop-2026-12-01");
    weekly.text = "weekly review of the shop notes".to_string();
    let mut plain = blank_report("shop-notes");
    plain.text = "plain notes about the shop".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(plain)).await.starts_with("stored"));
    let filed = remembered_item(&weekly).unwrap();
    let mut filed = filed;
    filed.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
    srv.store.lock().unwrap().append_created_unless_live("s", "l", "a", &filed.id, &model::store::canonical_body(&filed).unwrap()).unwrap();

    let ask = |kind: Option<&str>, include: Option<bool>, query: &str| LookupArgs {
        scope: None,
        query: Some(query.to_string()),
        key: None,
        kind: kind.map(str::to_string),
        include_evaluations: include,
    };
    let plain_reply = srv.lookup(Parameters(ask(None, None, "shop"))).await;
    assert!(!plain_reply.contains("eval-shop-2026-12-01"), "{plain_reply}");
    assert!(plain_reply.contains("(1 evaluation report(s) left out; pass kind: report or include_evaluations: true)"), "{plain_reply}");
    let flagged = srv.lookup(Parameters(ask(None, Some(true), "shop"))).await;
    assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
    let by_kind = srv.lookup(Parameters(ask(Some("report"), None, "shop"))).await;
    assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
    let by_id = srv.lookup(Parameters(ask(None, None, "eval-shop-2026-12-01"))).await;
    assert!(by_id.starts_with("eval-shop-2026-12-01"), "{by_id}");
    let empty = srv.lookup(Parameters(ask(None, None, "weekly review"))).await;
    assert!(empty.contains("no matches") && empty.contains("1 evaluation report(s) left out"), "{empty}");
}

#[tokio::test]
async fn lookup_by_key_answers_only_the_exact_lookup() {
    let srv = server_knowing(&["release-checklist", "test-project"]);
    let mut lookup_item = blank_report("release-checklist-item");
    lookup_item.kind = "lookup".to_string();
    lookup_item.text = "the release checklist lives in RELEASE.md".to_string();
    lookup_item.key = Some("release-checklist".to_string());
    lookup_item.expires = None;
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(lookup_item)).await.starts_with("stored"));

    let hit = srv
        .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("release-checklist".to_string()), kind: None, include_evaluations: None }))
        .await;
    assert!(hit.contains("RELEASE.md"), "{hit}");

    let miss = srv
        .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("no-such-key".to_string()), kind: None, include_evaluations: None }))
        .await;
    assert!(miss.contains("no lookup found"), "{miss}");
}

/// CHANGED DELIBERATELY and the old promise is written out
/// so the change is not silent: calling `lookup` with neither argument used
/// to be a named error telling you to pass one. It now answers the question
/// that error made unanswerable - which addresses exist.
///
/// Why: the store held 2 `Lookup` items out of 3523 and
/// neither had ever been served. `search` filters that kind out by design,
/// so the only way in is an exact key - and nothing could ask which keys
/// there are. A holder nobody can discover is a write-only holder, which is
/// why lists ended up stored as loose facts instead, where an answer is
/// capped and still looks complete.
#[tokio::test]
async fn lookup_with_neither_query_nor_key_returns_the_catalogue() {
    let srv = server_knowing(&["boeken", "test-project"]);
    let mut register = blank_report("reg-boeken");
    register.kind = "lookup".to_string();
    register.key = Some("boeken 2026-08".to_string());
    register.text = "2026-08-11 Dune\n2026-08-16 Piranesi".to_string();
    register.expires = None;
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

    let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
    assert!(reply.contains("boeken"), "the scope must be named: {reply}");
    assert!(reply.contains("2 rows"), "the row count must be exact: {reply}");
    assert!(reply.contains("2026-08-11"), "the span must show when it starts: {reply}");
}

/// The register's own key decides its scope, so opening a lane costs
/// nothing but writing the register - there is no table to keep in step.
#[tokio::test]
async fn a_register_announces_its_own_scope() {
    let srv = server_knowing(&["uitgaven"]);
    let mut register = blank_report("reg-uitgaven-2026-08");
    register.kind = "lookup".to_string();
    register.key = Some("uitgaven 2026-08".to_string());
    register.text = "2026-08-16 tandarts 85 euro".to_string();
    register.expires = None;
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

    let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
    assert!(reply.contains("scope uitgaven"), "the first word of the key is the scope: {reply}");
}

/// THE COMPLAINT THIS ANSWERS, from the owner a collection
/// must work like an index, not like one page with a thousand lines on it.
///
/// So a collection GROWS by writing another ordinary item carrying the same
/// scope - never by appending to a page that already exists - and opening
/// the scope lists them, one line each. Two books, two items, two lines,
/// with the second one not glued onto the first.
#[tokio::test]
async fn a_second_entry_in_a_scope_is_its_own_item_not_a_line_glued_onto_the_first() {
    let srv = server_knowing(&["boeken"]);
    for (id, text) in [
        ("boek-dune", "2026-08-11 Dune - Frank Herbert, uitgelezen"),
        ("boek-piranesi", "2026-08-16 Piranesi - Susanna Clarke, halverwege"),
    ] {
        let mut book = blank_report(id);
        book.project = Some("boeken".to_string());
        book.text = text.to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(book)).await.starts_with("stored"));
    }

    let reply = srv
        .lookup(Parameters(LookupArgs { scope: Some("boeken".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.contains("scope boeken: 3 item(s)"), "the true size comes first, seed included: {reply}");
    let listed: Vec<&str> = reply.lines().filter(|l| l.starts_with("  boek-")).collect();
    assert_eq!(listed.len(), 2, "one line per book, in date order: {reply}");
    assert!(listed[0].contains("Dune") && listed[1].contains("Piranesi"), "{reply}");
}

/// A scope narrows a search; it can never widen one. The unscoped answer
/// holds both books, the scoped answer holds only the one filed there.
#[tokio::test]
async fn a_scope_narrows_a_query_to_that_scope_alone() {
    let srv = server_knowing(&["boeken", "eten"]);
    for (id, text, scope) in [
        ("boek-desem", "Desem - het complete handboek over gist", "boeken"),
        ("recept-desem", "Desembrood bakken: 20 uur rijzen op kamertemperatuur", "eten"),
    ] {
        let mut it = blank_report(id);
        it.project = Some(scope.to_string());
        it.text = text.to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(it)).await.starts_with("stored"));
    }

    let wide = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("desem".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(wide.contains("boek-desem") && wide.contains("recept-desem"), "{wide}");

    let narrow = srv
        .lookup(Parameters(LookupArgs {
            scope: Some("boeken".to_string()),
            query: Some("desem".to_string()),
            key: None,
            kind: None,
            include_evaluations: None,
        }))
        .await;
    assert!(narrow.contains("boek-desem"), "the hit filed here survives: {narrow}");
    assert!(!narrow.contains("recept-desem"), "the one filed elsewhere is gone: {narrow}");
}

/// The list is attached to THAT refusal only. Every other refusal stays as
/// short as it was - a menu stapled to an unrelated complaint is noise.
#[tokio::test]
async fn any_other_refusal_does_not_get_the_scope_list_stapled_to_it() {
    let srv = server();
    let mut too_long = blank_report("rule-too-long");
    too_long.kind = "rule".to_string();
    too_long.project = None;
    too_long.text = "x".repeat(400);
    too_long.always = true;
    too_long.falsifier = Some("this turns out to be wrong".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(too_long)).await;

    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(!reply.contains("scopes that already exist"), "only the no-scope refusal carries the list: {reply}");
}

/// An empty scope says so and points back at the catalogue, rather than
/// looking like a memory that holds nothing at all.
#[tokio::test]
async fn an_unknown_scope_names_itself_and_points_back_at_the_catalogue() {
    let srv = server();
    let reply = srv
        .lookup(Parameters(LookupArgs { scope: Some("bestaatniet".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.contains("bestaatniet"), "{reply}");
    assert!(reply.contains("no arguments"), "the way back is named: {reply}");
}

/// Guards the cached embedder: the server keeps a loaded embedder (see `ThorMcpServer`'s own
/// `embedder_cache` field and `serve::lookup::search_best_effort_cached`) instead of reloading the
/// ONNX model from disk on every `lookup`. This wires a (fresh, empty) vectors sidecar so `lookup`
/// takes the SAME code path production does (`Some(path) =>
/// search_best_effort_cached`/`search`, see the `lookup` tool's own
/// match), then calls it twice and asserts the two answers agree - the
/// regression guard this workspace's own convention prefers when a
/// direct load-count is not practical to assert (see
/// `serve/src/lookup/semantic_search_tests.rs`'s `search_best_effort_cached_reuses_the_same_
/// cache_slot_across_two_calls` for why a genuine "loaded exactly once"
/// counter needs a real ONNX model this test suite deliberately does not
/// ship, feature build or not).
#[tokio::test]
async fn two_consecutive_lookups_on_the_same_server_answer_identically() {
    let vectors_dir = tempfile::tempdir().unwrap();
    let vectors_path = vectors_dir.path().join("v.db");
    let srv = ThorMcpServer::new(file_store()).with_vectors(vectors_path);
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("cache-regression-1"))).await;

    let first = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    let second = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert_eq!(first, second, "two consecutive lookups on the same server must answer identically");
    assert!(first.contains("cache-regression-1"), "{first}");
}

// ------------------------------------------------------ lookup: kind

/// Why: three
/// natural-language questions returned 8 to 9 long Reports out of every 10
/// hits, with the short Rule that actually answered the question nowhere
/// in the top ten - a caller had no way to say "rules and orientations
/// only". `kind` is tolerant of an obvious plural, so this also proves
/// "rules" (not just "rule") is accepted.
#[tokio::test]
async fn lookup_kind_returns_only_the_requested_kind() {
    let srv = server_knowing(&["test-project"]);
    let mut rule = base_remember("widget-rule");
    rule.text = "never ship a widget without a size chart".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));
    let mut report = blank_report("widget-report");
    report.text = "a long report about the widget rollout last quarter".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: None,
            query: Some("widget".to_string()),
            key: None,
            kind: Some("rules".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("widget-rule"), "the rule must be found: {reply}");
    assert!(!reply.contains("widget-report"), "the report must be filtered out by the kind filter: {reply}");
}

/// `kind` narrows on top of `scope`, which narrows on top of the ranked
/// `query` hits - all three must compose rather than only the last one
/// given taking effect. THE FIXTURE ON PURPOSE puts the Rule in the SAME
/// scope as the matching Report: `scope` alone would already exclude a
/// same-scope Rule from a different lane, so proving composition (rather
/// than just proving scope narrowing works) needs a same-scope, same-query
/// hit of the wrong kind for `kind` to be the one thing that drops it.
#[tokio::test]
async fn lookup_kind_composes_with_scope_and_query() {
    let srv = server_knowing(&["boeken", "eten"]);
    let mut in_scope_report = blank_report("widget-in-boeken");
    in_scope_report.project = Some("boeken".to_string());
    in_scope_report.text = "widget assembly notes filed under boeken".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(in_scope_report)).await.starts_with("stored"));

    let mut other_scope_report = blank_report("widget-in-eten");
    other_scope_report.project = Some("eten".to_string());
    other_scope_report.text = "widget shaped cookie cutter notes filed under eten".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(other_scope_report)).await.starts_with("stored"));

    // Same scope as `in_scope_report` above, on purpose - see this test's
    // own doc comment for why that is the point.
    let mut rule = base_remember("widget-rule-in-boeken");
    rule.project = Some("boeken".to_string());
    rule.text = "never ship a widget without testing it first".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: Some("boeken".to_string()),
            query: Some("widget".to_string()),
            key: None,
            kind: Some("report".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("widget-in-boeken"), "the matching report inside the scope must survive: {reply}");
    assert!(!reply.contains("widget-in-eten"), "a report outside the scope must be dropped by scope narrowing: {reply}");
    assert!(
        !reply.contains("widget-rule-in-boeken"),
        "the same-scope rule must be dropped by the kind filter, not by scope narrowing: {reply}"
    );
}

/// `Kind::Lookup` is the one kind `serve::lookup::search` always filters
/// out - asking for it here must be refused, loudly, and point at `key`
/// (the door that actually answers one), never silently answer "no
/// matches" as if it had searched and simply found nothing.
#[tokio::test]
async fn lookup_kind_of_lookup_itself_is_refused_and_points_at_key() {
    let srv = server();
    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: None,
            query: Some("anything".to_string()),
            key: None,
            kind: Some("lookup".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("kind 'lookup' is never searchable"), "{reply}");
    assert!(reply.contains("'key' argument"), "the refusal must point at the 'key' argument: {reply}");
}

/// An unknown `kind` value is a caller mistake, not an empty result - it
/// must be refused, naming the four kinds that do work, and it must never
/// fall back to running the search unfiltered.
#[tokio::test]
async fn lookup_kind_unknown_value_is_refused_and_names_the_four_that_work() {
    let srv = server_knowing(&["test-project"]);
    let mut report = blank_report("findable-1");
    report.text = "this findable item must never be reached because the kind argument is invalid".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: None,
            query: Some("findable".to_string()),
            key: None,
            kind: Some("bogus".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("unknown 'kind' value 'bogus'"), "{reply}");
    assert!(
        reply.contains("rule") && reply.contains("orientation") && reply.contains("report") && reply.contains("chunk"),
        "the four searchable kinds must all be named: {reply}"
    );
    assert!(
        !reply.contains("findable-1"),
        "an invalid kind must search nothing at all, not fall back to an unfiltered search: {reply}"
    );
}

/// A thin answer must say "nothing of THIS kind", not read as though the
/// memory holds nothing at all - the same courtesy an empty scope already
/// gets from `an_unknown_scope_names_itself_and_points_back_at_the_catalogue`.
#[tokio::test]
async fn lookup_no_matches_names_the_kind_that_was_asked_for() {
    let srv = server_knowing(&["test-project"]);
    let mut report = blank_report("gizmo-1");
    report.text = "a gizmo has nothing to do with the other word".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: None,
            query: Some("gizmo".to_string()),
            key: None,
            kind: Some("rule".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("no matches for 'gizmo'"), "{reply}");
    assert!(reply.contains("Rule"), "a thin answer must name the kind that was asked for: {reply}");
}

/// Why: a kind-filtered search that finds nothing
/// reads exactly like an empty memory unless it also says how many hits
/// of OTHER kinds the very same (unfiltered) ranking found - a bare "no
/// matches" there is a lie by omission about what the ranking actually
/// did.
#[tokio::test]
async fn lookup_kind_filtered_empty_reply_names_how_many_other_kind_hits_there_were() {
    let srv = server_knowing(&["test-project"]);
    let mut report = blank_report("gizmo-1");
    report.text = "a gizmo has nothing to do with the other word".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs {
            scope: None,
            query: Some("gizmo".to_string()),
            key: None,
            kind: Some("rule".to_string()),
            include_evaluations: None,
        }))
        .await;
    assert!(reply.contains("1 hit(s) of other kind(s)"), "must name how many other-kind hits the ranking found: {reply}");
}

/// A literal text match must never carry the "this came from meaning
/// search" note - that note exists only to explain an ANSWER BUILT
/// PURELY FROM SEMANTIC EXTRAS, and attaching it to a real text match
/// would cast doubt on a hit that needs none.
#[tokio::test]
async fn lookup_reply_never_carries_the_meaning_only_note_when_a_literal_hit_was_found() {
    let srv = server_knowing(&["test-project"]);
    let mut report = blank_report("gizmo-1");
    report.text = "a gizmo has nothing to do with the other word".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

    let reply = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("gizmo".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    assert!(reply.contains("gizmo-1"), "{reply}");
    assert!(
        !reply.contains("no wording in the store literally matched"),
        "a literal hit must never carry the meaning-only note: {reply}"
    );
}

async fn lookup_reply_for(text: &str, query: &str) -> String {
    let srv = server_knowing(&["test-project"]);
    let mut report = blank_report("gizmo-1");
    report.text = text.to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));
    srv.lookup(Parameters(LookupArgs { scope: None, query: Some(query.to_string()), key: None, kind: None, include_evaluations: None }))
        .await
}

/// No literal answer: the reply tells the assistant to look in the files too.
#[tokio::test]
async fn lookup_without_a_literal_answer_says_to_look_in_the_projects_files() {
    let hint = serve::lookup::LOOK_IN_FILES_HINT;
    // (a) no matches at all
    let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "zzzqqq").await;
    assert!(reply.contains("no matches for 'zzzqqq'"), "{reply}");
    assert!(reply.contains(hint), "{reply}");
    // (c) word stems only
    let reply = lookup_reply_for("Checking happens before the release", "checkings release").await;
    assert!(reply.contains("word stems"), "{reply}");
    assert!(reply.contains(hint), "{reply}");
    assert!(reply.len() < LOOKUP_MAX_CHARS, "the reply keeps its size limit");
    // literal hit: no line
    let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "gizmo").await;
    assert!(reply.contains("gizmo-1"), "{reply}");
    assert!(!reply.contains(hint), "a literal hit must not carry the line: {reply}");
}

/// The hint rides on the meaning-only note too, and stays inside the size
/// limit even when the hits fill the budget.
#[test]
fn the_look_in_files_line_fits_in_the_notes_room() {
    assert!(serve::lookup::LOOK_IN_FILES_HINT.len() * 3 < LOOKUP_NOTES_ROOM);
}

/// The tool description tells the assistant once that no clear hit is not an answer.
#[test]
fn the_lookup_description_says_no_clear_hit_is_not_an_answer() {
    let tools = ThorMcpServer::tool_router().list_all();
    let tool = tools.iter().find(|t| t.name.as_ref() == "lookup").expect("lookup");
    let description = tool.description.as_deref().unwrap_or("");
    assert!(
        description.contains("A lookup with no clear hit is not an answer: check the project's own files, and say 'not found' rather than guess."),
        "{description}"
    );
}

/// An unreadable log is an error the caller sees, never "no matches": a guard or an assistant that
/// reads "no matches" from a memory it could not read would go on as if nothing were stored.
#[tokio::test]
async fn a_lookup_says_the_memory_could_not_be_read_instead_of_no_matches() {
    let srv = server_knowing(&["test-project"]);
    stored(&srv, "octopus-rule", "An octopus rule that is stored before the log breaks.").await;
    srv.store.lock().unwrap().conn_mut().execute_batch("DROP TABLE event").unwrap();

    let ask = |scope: Option<&str>, query: Option<&str>, key: Option<&str>| LookupArgs {
        scope: scope.map(str::to_string),
        query: query.map(str::to_string),
        key: key.map(str::to_string),
        kind: None,
        include_evaluations: None,
    };
    for (what, args) in [
        ("a query", ask(None, Some("octopus"), None)),
        ("a key", ask(None, None, Some("octopus-key"))),
        ("the catalogue", ask(None, None, None)),
        ("a scope", ask(Some("test-project"), None, None)),
    ] {
        let reply = srv.lookup(Parameters(args)).await;
        assert!(reply.contains("could not be read"), "{what}: {reply}");
        assert!(!reply.contains("no matches"), "{what}: an unreadable memory is not an empty one: {reply}");
    }
}

/// One fold per lookup: the same slice of live items feeds the literal search and its
/// meaning-aware companion, so the answer is what the plain search gives for the same store.
/// (There is no counter seam on the fold, so this proves equal behaviour, not the count: that
/// `literal_leg` takes `&[LiveItem]` and cannot fold is the type-level half of the proof.)
#[tokio::test]
async fn a_lookup_answers_what_one_search_over_the_same_store_answers() {
    let srv = server_knowing(&["test-project"]);
    stored(&srv, "walrus-rule", "A walrus rule that the lookup must find.").await;
    let reply = srv
        .lookup(Parameters(LookupArgs { scope: None, query: Some("walrus".to_string()), key: None, kind: None, include_evaluations: None }))
        .await;
    let direct = serve::lookup::search(&srv.store.lock().unwrap(), "walrus").unwrap();
    assert_eq!(direct.len(), 1);
    assert!(reply.contains(&direct[0].id) && reply.contains("A walrus rule that the lookup must find."), "{reply}");
}
