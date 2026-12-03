use super::*;

fn a_read_only_copy() -> (tempfile::TempDir, ThorMcpServer) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("copy.db");
    EventStore::new(&db).unwrap();
    thor_core::copy_mode::write_marker(&db, &thor_core::copy_mode::Marker::default()).unwrap();
    let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());
    (dir, srv)
}

fn mark_args(id: &str) -> MarkArgs {
    MarkArgs { id: id.to_string(), noise: false, place: None }
}

/// A write that was not queued saved nothing, so it is a failed call - and `mark` must not
/// remember a verdict that was never taken, or the next try answers "already judged".
#[tokio::test]
async fn a_mark_on_a_read_only_copy_fails_and_a_repeat_fails_the_same_way() {
    let (_dir, srv) = a_read_only_copy();
    let (first, failed) = called(srv.mark(Meta::new(), RawArgs::default(), Parameters(mark_args("x")))).await;
    assert_eq!(first, READ_ONLY_COPY_LINE);
    assert!(failed, "nothing was saved, so the call failed");
    let (second, failed) = called(srv.mark(Meta::new(), RawArgs::default(), Parameters(mark_args("x")))).await;
    assert_eq!(second, READ_ONLY_COPY_LINE, "a verdict that was never taken is not 'already judged'");
    assert!(failed);
}

#[tokio::test]
async fn every_writing_tool_on_a_read_only_copy_is_a_failed_call() {
    let (_dir, srv) = a_read_only_copy();
    let no_meta = || (Meta::new(), RawArgs::default());
    let (m, r) = no_meta();
    let remember = called(srv.remember(m, r, Parameters(base_remember("copy-note")))).await;
    let (m, r) = no_meta();
    let revise = called(srv.revise(m, r, Parameters(bare_revise("x")))).await;
    let (m, r) = no_meta();
    let retract = called(srv.retract(m, r, Parameters(RetractArgs { id: "x".into(), reason: "no longer true on this copy".into() }))).await;
    let (m, r) = no_meta();
    let pin = called(srv.pin(m, r, Parameters(PinArgs { id: "x".into(), because: None }))).await;
    let (m, r) = no_meta();
    let unpin = called(srv.unpin(m, r, Parameters(UnpinArgs { id: "x".into(), because: None }))).await;
    let (m, r) = no_meta();
    let resolve = called(srv.resolve(m, r, Parameters(ResolveArgs { id: "x".into(), keep: "a".into(), discard: vec!["b".into()], because: None }))).await;
    let shelve = called(srv.shelve(RawArgs::default(), Parameters(ShelveArgs { shelf: "eten".into(), ..Default::default() }))).await;
    for (tool, (reply, failed)) in [
        ("remember", remember),
        ("revise", revise),
        ("retract", retract),
        ("pin", pin),
        ("unpin", unpin),
        ("resolve", resolve),
        ("shelve", shelve),
    ] {
        assert_eq!(reply, READ_ONLY_COPY_LINE, "{tool}");
        assert!(failed, "{tool}: nothing was saved, so the call failed");
    }
}

/// An inbox that cannot be written to (here: a folder where the file belongs) is a failed call
/// and leaves no verdict behind.
#[tokio::test]
async fn a_capture_that_could_not_be_queued_is_a_failed_call_and_leaves_no_verdict() {
    let dir = tempfile::tempdir().unwrap();
    let srv = replica(dir.path());
    let (first, failed) = called(srv.mark(Meta::new(), RawArgs::default(), Parameters(mark_args("x")))).await;
    assert!(first.contains("could NOT be queued"), "{first}");
    assert!(failed);
    let (second, _) = called(srv.mark(Meta::new(), RawArgs::default(), Parameters(mark_args("x")))).await;
    assert!(second.contains("could NOT be queued"), "a verdict that was never queued is not 'already judged': {second}");
}

/// A queued write is a success, not a failure.
#[tokio::test]
async fn a_queued_write_is_not_a_failed_call() {
    let dir = tempfile::tempdir().unwrap();
    let srv = replica(&dir.path().join("inbox.jsonl"));
    let (reply, failed) = called(srv.mark(Meta::new(), RawArgs::default(), Parameters(mark_args("x")))).await;
    assert!(reply.starts_with("queued for the main machine"), "{reply}");
    assert!(!failed);
}

/// A replica's refusal on the spot is a failed call, whatever word it opens with.
#[tokio::test]
async fn a_replica_refusal_on_the_spot_is_a_failed_call() {
    let dir = tempfile::tempdir().unwrap();
    let srv = replica(&dir.path().join("inbox.jsonl"));
    let mut args = base_remember("evaluation-start-forged");
    args.always = false;
    let (reply, failed) = called(srv.remember(Meta::new(), RawArgs::default(), Parameters(args))).await;
    assert!(reply.contains("evaluation-start-"), "{reply}");
    assert!(failed, "{reply}");
}

#[tokio::test]
async fn a_code_question_the_index_cannot_answer_is_a_failed_call() {
    let dir = tempfile::tempdir().unwrap();
    let broken = CodeIndexPaths { index_db: dir.path().join("no-such-index.db"), repo: dir.path().to_path_buf() };
    let srv = ThorMcpServer::with_code_index(EventStore::in_memory().unwrap(), broken);
    let (reply, failed) = called(srv.where_used(Parameters(WhereUsedArgs { name: "x".into(), limit: None }))).await;
    assert!(reply.starts_with("where_used failed"), "{reply}");
    assert!(failed);
    let (reply, failed) = called(srv.search_code(Parameters(SearchCodeArgs { query: "x".into(), limit: None }))).await;
    assert!(reply.starts_with("code search failed"), "{reply}");
    assert!(failed);
}

#[tokio::test]
async fn a_library_that_cannot_be_read_is_a_failed_call() {
    let dir = tempfile::tempdir().unwrap();
    // A folder where the library file belongs.
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_library(dir.path().to_path_buf());
    let (reply, failed) = called(srv.library(Parameters(LibraryArgs { shelf: None, query: None, label: None, id: None }))).await;
    assert!(failed, "{reply}");
    let (reply, failed) = called(srv.shelve(RawArgs::default(), Parameters(ShelveArgs { shelf: "eten".into(), title: "t".into(), ..Default::default() }))).await;
    assert!(failed, "{reply}");
}

#[tokio::test]
async fn a_server_with_no_library_or_index_says_so_as_a_failed_call() {
    let srv = server();
    let (_, failed) = called(srv.library(Parameters(LibraryArgs { shelf: None, query: None, label: None, id: None }))).await;
    assert!(failed);
    let (_, failed) = called(srv.where_used(Parameters(WhereUsedArgs { name: "x".into(), limit: None }))).await;
    assert!(failed);
}

/// `shelve` carries the same secret refusal as every other writing tool: the library keeps what
/// it is given for good.
#[tokio::test]
async fn shelve_refuses_a_real_secret_and_files_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("notes", "").unwrap();
    let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let args = ShelveArgs { shelf: "notes".into(), title: "a token".into(), body: format!("my token is {token}"), ..Default::default() };
    let raw = RawArgs(serde_json::to_value(&args).unwrap());
    let (reply, failed) = called(srv.shelve(raw, Parameters(args))).await;
    assert!(reply.starts_with("REFUSED") && reply.contains("real secret"), "{reply}");
    assert!(!reply.contains(&token), "the value is never said back");
    assert!(failed);
    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert!(lib.entries("notes", None).unwrap().is_empty(), "nothing was filed");
}
