use super::*;

#[tokio::test]
async fn remember_accepts_a_path_exists_check_and_it_round_trips() {
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("CHANGELOG.md", "# Changelog\n")]);
    let mut args = base_remember("check-pathexists-1");
    args.text = "the changelog lives in CHANGELOG.md at the repo root".to_string();
    args.check_kind = Some("path_exists".to_string());
    args.check_path = Some("CHANGELOG.md".to_string());
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "CHANGELOG.md".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-pathexists-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, Some(Check::PathExists { path: "CHANGELOG.md".to_string() }));
}

#[tokio::test]
async fn remember_accepts_a_contains_check_and_it_round_trips() {
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("LICENSE.md", "GPLv3 or later\n")]);
    let mut args = base_remember("check-contains-1");
    // A contains check answers the teeth question itself: no "nothing can
    // catch this" reason beside it.
    args.tags = vec![];
    args.text = "the license file must always mention GPLv3 somewhere in it".to_string();
    args.check_kind = Some("contains".to_string());
    args.check_path = Some("LICENSE.md".to_string());
    args.check_literal = Some("GPLv3".to_string());
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "LICENSE.md".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-contains-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(item.check, Some(Check::Contains { path: "LICENSE.md".to_string(), literal: "GPLv3".to_string() }));
}

#[tokio::test]
async fn remember_accepts_an_absent_check_and_it_round_trips() {
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("config/app.toml", "name = \"app\"\n")]);
    let mut args = base_remember("check-absent-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "the main config file must never contain a hardcoded api_key= line".to_string();
    args.check_kind = Some("absent".to_string());
    args.check_path = Some("config/app.toml".to_string());
    args.check_literal = Some("api_key=".to_string());
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "config/app.toml".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(Check::Absent { path: "config/app.toml".to_string(), literal: "api_key=".to_string() })
    );
}

#[tokio::test]
async fn remember_refuses_check_kind_without_check_path_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-1");
    args.text = "a rule that names a check kind but no path at all".to_string();
    args.check_kind = Some("path_exists".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_path"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_contains_without_check_literal_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-2");
    args.text = "a rule that names contains but gives no literal to find".to_string();
    args.check_kind = Some("contains".to_string());
    args.check_path = Some("README.md".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_absent_without_check_literal_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-3");
    args.text = "a rule that names absent but gives no literal to forbid".to_string();
    args.check_kind = Some("absent".to_string());
    args.check_path = Some("README.md".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_path_exists_with_a_check_literal_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-4");
    args.text = "a rule that names path_exists but also gives a literal".to_string();
    args.check_kind = Some("path_exists".to_string());
    args.check_path = Some("README.md".to_string());
    args.check_literal = Some("GPLv3".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literal"), "expected the reason to name the conflicting field: {reply}");
    assert!(reply.contains("path_exists"), "{reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_check_path_with_no_check_kind_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-5");
    args.text = "a rule that names a check path but no check kind at all".to_string();
    args.check_path = Some("README.md".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_kind"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_an_unknown_check_kind_name_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-6");
    args.text = "a rule that misspells its own check kind".to_string();
    args.check_kind = Some("bogus".to_string());
    args.check_path = Some("README.md".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("bogus"), "expected the reason to name the bad value: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_accepts_an_absent_all_check_and_it_round_trips() {
    let srv = server_knowing(&["docs-fixture"]);
    let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
    let mut args = base_remember("check-absent-all-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
    args.check_kind = Some("absent_all".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
    args.project = Some("docs-fixture".to_string());
    args.always = false;
    args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-all-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(Check::AbsentAll {
            path: "docs/STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
        }),
        "the stored item must carry the full literal set, not just one entry of it"
    );
}

#[tokio::test]
async fn remember_refuses_absent_all_with_no_check_literals_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-7");
    args.text = "a rule that names absent_all but gives no literals to forbid".to_string();
    args.check_kind = Some("absent_all".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_giving_both_check_literal_and_check_literals_and_writes_nothing() {
    // One of the two refusal grounds this task adds at the argument-shape
    // layer (model::gate::build_check): a single literal and a set are
    // mutually exclusive ways to describe a check, never given together.
    let srv = server();
    let mut args = base_remember("check-refuse-8");
    args.text = "a rule that confuses the single and set literal forms".to_string();
    args.check_kind = Some("absent_all".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literal = Some("TODO".to_string());
    args.check_literals = vec!["FIXME".to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literal"), "expected the reason to name both conflicting fields: {reply}");
    assert!(reply.contains("check_literals"), "expected the reason to name both conflicting fields: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_check_literals_on_contains_and_writes_nothing() {
    // The other refusal ground this task adds: a SET given to a
    // check_kind that only ever takes a single literal.
    let srv = server();
    let mut args = base_remember("check-refuse-9");
    args.text = "a rule that gives contains a whole set instead of one literal".to_string();
    args.check_kind = Some("contains".to_string());
    args.check_path = Some("LICENSE".to_string());
    args.check_literals = vec!["GPLv3".to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literal"), "expected the reason to name check_literal: {reply}");
    assert!(reply.contains("contains"), "expected the reason to name the offending kind: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_accepts_a_forbidden_check_and_it_round_trips() {
    let srv = server();
    let mut args = base_remember("check-forbidden-1");
    // A check that refuses and a reason that nothing can catch the
    // mistake may not be introduced together: this rule
    // answers the teeth question with its check.
    args.tags = vec![];
    args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");

    let get_reply = srv.get(Parameters(GetArgs { id: "check-forbidden-1".to_string(), fired: None })).await;
    let item: Item = serde_json::from_str(&get_reply).unwrap();
    assert_eq!(
        item.check,
        Some(Check::Forbidden {
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
        }),
        "the stored item must carry the full literal set, and no check_path at all"
    );
}

#[tokio::test]
async fn remember_refuses_forbidden_with_no_check_literals_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-10");
    args.text = "a rule that names forbidden but gives no literals to forbid".to_string();
    args.check_kind = Some("forbidden".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_forbidden_given_a_check_path_and_writes_nothing() {
    // THE GROUND UNIQUE TO THIS KIND: forbidden carries no path at all -
    // a check_path given alongside check_kind "forbidden" must be
    // refused by name, never silently accepted and dropped, and never
    // silently accepted and misread as an anchor it will never be.
    let srv = server();
    let mut args = base_remember("check-refuse-11");
    args.text = "a rule that gives forbidden a check_path it has no use for".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_path = Some("docs/STYLE.md".to_string());
    args.check_literals = vec!["TODO".to_string()];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_path"), "expected the reason to name the offending field: {reply}");
    assert!(reply.contains("forbidden"), "expected the reason to name the offending kind: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}

#[tokio::test]
async fn remember_refuses_forbidden_given_a_single_check_literal_instead_of_a_list_and_writes_nothing() {
    let srv = server();
    let mut args = base_remember("check-refuse-12");
    args.text = "a rule that gives forbidden one literal instead of a set".to_string();
    args.check_kind = Some("forbidden".to_string());
    args.check_literal = Some("TODO".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("check_literals"), "expected the reason to name the field to use instead: {reply}");
    assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
}
