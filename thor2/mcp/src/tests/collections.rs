use super::*;

/// A rule filed under a subject that has no folder says so in its reply.
#[tokio::test]
async fn a_note_filed_under_a_project_with_no_folder_says_so() {
    let (_dir, _db, srv) = unpin_fixture();
    let mut args = plain_pin("sub-1", "The tiles come from the shop on the corner.", None);
    args.always = false;
    args.targets = vec![TargetArg { kind: "project".to_string(), value: "some-project".to_string() }];
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "{reply}");
    assert!(reply.contains("'some-project' has 1 note but no folder of its own"), "{reply}");
    assert!(reply.contains("run the installer with --topic from inside it"), "{reply}");
}

/// THE FRICTION THIS REMOVES. Without the list attached, a fresh agent
/// needs three calls to file one everyday fact: write, get refused, look up
/// the scopes, write again. The refusal has to carry the choice, because
/// the gate that produces it is handed an item and never the store.
#[tokio::test]
async fn a_write_with_no_scope_is_refused_with_the_existing_scopes_named() {
    let srv = server_knowing(&["eten"]);
    let mut filed = blank_report("recept-1");
    filed.project = Some("eten".to_string());
    filed.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(filed)).await.starts_with("stored"));

    let mut loose = blank_report("sportschema-1");
    loose.project = None;
    loose.text = "Push/pull/legs, drie keer per week.".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(loose)).await;

    assert!(reply.contains("REFUSED"), "a write with no scope must not land: {reply}");
    assert!(reply.contains("scopes that already exist"), "the choice must come with the refusal: {reply}");
    assert!(reply.contains("eten"), "and it must name the real ones: {reply}");
    assert!(reply.contains("ask the owner"), "if none fits, asking beats inventing: {reply}");
}

/// Why: measured twice in two days: an agent filed the
/// owner's personal profile under a collection nobody had ever named, and
/// the next session proposed a second one beside it. Both were about his
/// own life and belonged in the library; nothing asked, because nothing
/// could.
#[tokio::test]
async fn opening_a_collection_nobody_named_is_refused_and_names_both_lanes() {
    let srv = server_knowing(&["eten"]);
    let mut invented = blank_report("voeding-1");
    invented.project = Some("voeding-fitness".to_string());
    invented.text = "140 g eiwit per dag, wei na de training.".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(invented)).await;

    assert!(reply.contains("REFUSED"), "an invented collection must not land: {reply}");
    assert!(reply.contains("voeding-fitness"), "it must say which name it refused: {reply}");
    assert!(reply.contains("scopes that already exist"), "the work lane, to pick from: {reply}");
    assert!(reply.contains("shelves in the library"), "and the other lane, which is often the right one: {reply}");
    assert!(reply.contains("ASK HIM"), "asking beats inventing: {reply}");
    assert!(
        reply.contains("new_collection_named_by_owner"),
        "and the refusal has to say how to finish once he answers: {reply}"
    );
}

/// A register carries its collection in its own key, so an agent writing
/// one is opening a collection whatever it looks like - that is exactly how
/// the profile got in.
///
/// an agent hit this exact refusal for a Lookup,
/// could not tell what field it was even about (nothing said the KEY was
/// the thing to change), and abandoned the write. The refusal must now
/// say plainly that a Lookup's key IS the place it opens, alongside the
/// key it refused.
#[tokio::test]
async fn a_register_on_an_unnamed_key_is_refused_too() {
    let srv = server_knowing(&["eten"]);
    let mut register = blank_report("profiel-1");
    register.kind = "lookup".to_string();
    register.key = Some("profiel".to_string());
    register.project = None;
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await;
    assert!(reply.contains("REFUSED"), "a register opens a collection too: {reply}");
    assert!(reply.contains("profiel"), "{reply}");
    assert!(
        reply.contains("a Lookup's key IS the place it opens"),
        "a Lookup's refusal must say plainly that the key is what to change: {reply}"
    );
}

/// Why: measured in a sandbox on a freshly installed
/// store: the Stop hook (`serve::setup_debt`) holds every turn until
/// `model::store::OWNER_SETUP_ANSWERS_ID` exists as a live item, but a
/// brand-new store names zero scopes - `server()` below, not
/// `server_knowing`, is the point - so the one write setup is waiting on
/// is exactly the write both the collection gate and gate ground 21
/// would otherwise refuse. Proven through `remember` itself, the real
/// tool path an agent actually calls, not only `model::gate::declare`.
#[tokio::test]
async fn the_owner_setup_answers_land_on_a_store_with_zero_scopes() {
    let srv = server();
    let mut args = blank_report(model::store::OWNER_SETUP_ANSWERS_ID);
    args.project = None;
    args.text = "reply length: short. language: Dutch. lanes: work only.".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.starts_with("stored"), "the setup answer must land on a store with no scopes at all: {reply}");
}

/// THE NARROW SCOPE THIS EXEMPTION MUST KEEP, at the collection gate
/// too: any other project-less Report is refused exactly as before, and
/// never by way of an invented `new_collection_named_by_owner`.
#[tokio::test]
async fn any_other_id_with_no_project_is_still_refused_on_a_store_with_zero_scopes() {
    let srv = server();
    let mut args = blank_report("some-other-report");
    args.project = None;
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("REFUSED"), "only the setup answer id is exempt: {reply}");
    assert!(reply.contains(model::gate::NO_SCOPE_PROBLEM), "ground 21 must still be the one speaking: {reply}");
    assert!(
        !reply.contains("new_collection_named_by_owner"),
        "an empty store refuses through ground 21, never by inviting an invented collection: {reply}"
    );
}

/// The way through when nothing fits: the agent asked, the owner named it,
/// and the name he gave comes back on the next call. Without this the
/// refusal is a dead end - it tells the agent to ask and then has nothing
/// for the answer.
#[tokio::test]
async fn a_collection_the_owner_named_himself_is_opened_on_the_next_call() {
    let srv = server_knowing(&["eten"]);
    let mut asked = blank_report("loop-1");
    asked.project = Some("hardlopen".to_string());
    asked.new_collection_named_by_owner = Some("hardlopen".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(asked)).await.starts_with("stored"));
}

/// The name has to be the one being written, or the field is just a box
/// that was ticked - which is exactly the enforcement this workspace
/// refuses to build.
#[tokio::test]
async fn a_name_that_does_not_match_what_is_being_written_is_still_refused() {
    let srv = server_knowing(&["eten"]);
    let mut sneaky = blank_report("loop-2");
    sneaky.project = Some("sport".to_string());
    sneaky.new_collection_named_by_owner = Some("hardlopen".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(sneaky)).await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("have to be the same word"), "{reply}");
}

/// Filing into a collection that EXISTS is the whole point, and stays one
/// call. A door that made every write ask would be friction, not a gate.
#[tokio::test]
async fn filing_into_a_collection_that_already_exists_still_lands_in_one_call() {
    let srv = server_knowing(&["eten"]);
    let mut fits = blank_report("recept-1");
    fits.project = Some("eten".to_string());
    fits.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fits)).await.starts_with("stored"));
}

/// ANOTHER SPELLING OF A COLLECTION THAT EXISTS IS NOT A NEW COLLECTION
/// ('Acme tool tracking' and 'Acme-tool-tracking' both existed): the write
/// is refused with the spelling to use and nothing is written; the exact
/// spelling, and a spelling the owner named himself, still land.
#[tokio::test]
async fn another_spelling_of_an_existing_collection_is_refused_with_the_spelling_to_use() {
    let srv = server_knowing(&["Acme-tool-tracking"]);
    let other_spelling = |named_by_owner: Option<&str>| {
        let mut other = blank_report("acme-1");
        other.project = Some("Acme tool tracking".to_string());
        other.text = "The tracker prints one label per tool.".to_string();
        other.new_collection_named_by_owner = named_by_owner.map(str::to_string);
        other
    };
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other_spelling(None))).await;
    assert!(reply.starts_with("REFUSED"), "{reply}");
    assert!(reply.contains("another spelling of 'Acme-tool-tracking'") && reply.contains("project: 'Acme-tool-tracking'"), "{reply}");
    assert!(reply.contains("Nothing was written"), "{reply}");
    assert!(!srv.store.lock().unwrap().get_all_events().unwrap().iter().any(|e| e.entity_id == "acme-1"), "nothing was stored");

    let mut exact = blank_report("acme-2");
    exact.project = Some("Acme-tool-tracking".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(exact)).await.starts_with("stored"));

    let named = other_spelling(Some("Acme tool tracking"));
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(named)).await.starts_with("stored"), "the owner has the final word");
}

/// A spelling only THOR's own records use (an evaluation start) is not an
/// existing project beside a spelling with real items: a write under it is
/// refused with the real spelling. A project with ONLY THOR's own records
/// and no other spelling still takes a write, as before.
#[tokio::test]
async fn a_spelling_only_thors_own_records_use_is_not_an_existing_project() {
    let srv = server_knowing(&["Acme tool tracking"]);
    let own = |id: &str, project: &str| {
        let item = model::item::Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: "THOR's own record".to_string(),
            bindings: Vec::new(),
            severity: None,
            project: Some(project.to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let event = (id.to_string(), model::store::canonical_body(&item).unwrap());
        srv.store
            .lock()
            .unwrap()
            .append_event("s", "s", "eval-machine", thor_core::event_store::EventKind::FactCreated, &event.0, None, &event.1)
            .unwrap();
    };
    own("evaluation-start-acme-tool-tracking-7", "Acme-tool-tracking");
    let blocker = model::store::Blocker::WorkingTreeDiffers { path: "a.md".to_string() };
    own(&model::store::machine_point_id("Acme-tool-tracking", &blocker), "Acme-tool-tracking");
    own("evaluation-start-fresh-3", "Fresh");

    let mut other = blank_report("acme-3");
    other.project = Some("Acme-tool-tracking".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("another spelling of 'Acme tool tracking'"), "{reply}");

    let mut fresh = blank_report("fresh-1");
    fresh.project = Some("Fresh".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fresh)).await.starts_with("stored"));
}

/// The one new name this door allows: the checkout's own project key, which
/// the owner wrote himself when he gave the repository a memory. Refusing
/// that would mean no new project could ever record its first fact.
#[tokio::test]
async fn the_checkouts_own_project_key_may_still_be_used_the_first_time() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".thor-project"), "verse-repo\n").unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

    let mut first = blank_report("eerste-feit");
    first.project = Some("verse-repo".to_string());
    assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(first)).await.starts_with("stored"));
}

/// Why: the hint must not send the owner
/// to `install --project <name>`, back when the plain command indexed
/// nothing without that flag. `install` now reads a checkout's code (and
/// records it in the memory, see `ops::install::record_project_opened`)
/// under its own resolved name whether or not `--project` is given, so
/// the flag is no longer what opens the scope - the hint must say so.
#[tokio::test]
async fn the_unscoped_hint_points_at_plain_install_never_the_project_flag() {
    let dir = tempfile::tempdir().unwrap();
    // No.thor-project marker: the "checkout never opened" case the hint
    // exists for.
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

    let mut item = blank_report("first-note");
    item.project = Some("brand-new-project".to_string());
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(item)).await;

    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(!reply.contains("install --project"), "the retired --project advice must be gone: {reply}");
    assert!(
        reply.contains("run from inside this repository") && reply.contains("`install"),
        "the hint must point at running install from inside the checkout instead: {reply}"
    );
    assert!(reply.contains(" --db \""), "the printed command names the store to install into (F7): {reply}");
    assert!(
        reply.contains("This folder has no memory of its own yet")
            && reply.contains("makes every later write land under that name"),
        "the rest of what the hint teaches must survive untouched: {reply}"
    );
}
