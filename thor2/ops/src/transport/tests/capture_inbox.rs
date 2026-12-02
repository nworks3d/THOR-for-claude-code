use super::*;

async fn start_capture_receiver(inbox: PathBuf, token: &str) -> (String, tokio::task::JoinHandle<()>) {
    let store = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let app = receiver_router(store, token.to_string(), Some(inbox));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), handle)
}

/// Why: an hourly drain against a receiver that was
/// never switched into capture mode reporting "0 captured" forever, which
/// is indistinguishable from a quiet week. The answer has to say which of
/// the two it is.
#[tokio::test]
async fn a_receiver_without_an_inbox_says_so_instead_of_answering_an_empty_batch() {
    let replica = Arc::new(Mutex::new(EventStore::in_memory().unwrap()));
    let (base, server) = start_test_receiver(replica, "secret").await;

    let resp = tokio::task::spawn_blocking(move || pull_inbox(&base, "secret").unwrap())
        .await
        .unwrap();

    assert!(!resp.capture_enabled, "a mirror must report that it captures nothing");
    assert!(resp.ops.is_empty());
    server.abort();
}

#[tokio::test]
async fn a_captured_call_survives_the_hop_and_the_ack_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    inbox::append(
        &path,
        &InboxOp::new("remember", serde_json::json!({ "id": "from-the-phone", "kind": "rule" })),
    )
    .unwrap();
    let (base, server) = start_capture_receiver(path.clone(), "secret").await;

    let b = base.clone();
    let first = tokio::task::spawn_blocking(move || pull_inbox(&b, "secret").unwrap()).await.unwrap();
    assert!(first.capture_enabled);
    assert_eq!(first.ops.len(), 1);
    assert_eq!(first.ops[0].tool, "remember");
    assert_eq!(first.ops[0].args["id"], "from-the-phone");
    assert!(
        inbox::draining_path(&path).exists(),
        "the batch stays on the receiver until the authority acks it"
    );

    let b = base.clone();
    let after_ack = tokio::task::spawn_blocking(move || {
        ack_inbox(&b, "secret").unwrap();
        pull_inbox(&b, "secret").unwrap()
    })
    .await
    .unwrap();
    assert!(after_ack.ops.is_empty(), "an acked batch is not served twice");
    assert!(!inbox::draining_path(&path).exists());
    server.abort();
}

/// A damaged line comes back as a count and a place, not as a failure,
/// and a queue the receiver cannot read at all says why instead of a bare 500.
#[tokio::test]
async fn a_damaged_line_is_counted_and_an_unreadable_queue_says_why() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    inbox::append(&path, &InboxOp::new("remember", serde_json::json!({ "id": "kept" }))).unwrap();
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"not json at all\n").unwrap();
    let (base, server) = start_capture_receiver(path.clone(), "secret").await;

    let b = base.clone();
    let pulled = tokio::task::spawn_blocking(move || pull_inbox(&b, "secret").unwrap()).await.unwrap();
    assert_eq!(pulled.ops.len(), 1, "the readable call still arrives");
    assert_eq!(pulled.unreadable, 1);
    assert!(pulled.set_aside_in.ends_with("inbox.jsonl.unreadable"), "{}", pulled.set_aside_in);
    server.abort();

    // A queue that is a folder cannot be read at all: the answer carries the reason.
    let blocked = dir.path().join("blocked.jsonl");
    std::fs::create_dir(&blocked).unwrap();
    let (base, server) = start_capture_receiver(blocked, "secret").await;
    let err = tokio::task::spawn_blocking(move || pull_inbox(&base, "secret")).await.unwrap().unwrap_err().to_string();
    assert!(err.contains("could not read its capture inbox"), "{err}");
    server.abort();
}

/// Why: an unauthenticated request rotating the
/// inbox. The rotation is a side effect on the READ, so a 401 that still
/// ran it would let anyone move captures into a draining slot that only
/// the real authority can drain - a silent denial of service on the
/// owner's own writes.
#[tokio::test]
async fn a_wrong_secret_neither_reads_nor_rotates_the_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    inbox::append(&path, &InboxOp::new("remember", serde_json::json!({ "id": "mine" }))).unwrap();
    let (base, server) = start_capture_receiver(path.clone(), "right").await;

    let b = base.clone();
    let err = tokio::task::spawn_blocking(move || pull_inbox(&b, "WRONG")).await.unwrap();
    assert!(err.is_err(), "a wrong secret must not be served the inbox");
    assert!(path.exists(), "the live inbox must not have been rotated by an unauthorized pull");
    assert!(!inbox::draining_path(&path).exists());

    // And the real authority still gets its batch.
    let b = base.clone();
    let ok = tokio::task::spawn_blocking(move || pull_inbox(&b, "right").unwrap()).await.unwrap();
    assert_eq!(ok.ops.len(), 1);
    server.abort();
}

/// The at-least-once guarantee over the wire: no ack means the same batch
/// comes back, rather than being lost with the process that pulled it.
#[tokio::test]
async fn a_batch_pulled_but_never_acked_comes_back_on_the_next_pull() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.jsonl");
    inbox::append(&path, &InboxOp::new("retract", serde_json::json!({ "id": "x" }))).unwrap();
    let (base, server) = start_capture_receiver(path, "secret").await;

    let both = tokio::task::spawn_blocking(move || {
        let first = pull_inbox(&base, "secret").unwrap();
        // The authority dies here, before the ack.
        let second = pull_inbox(&base, "secret").unwrap();
        (first.ops.len(), second.ops.len(), second.ops[0].tool.clone())
    })
    .await
    .unwrap();

    assert_eq!(both, (1, 1, "retract".to_string()), "the un-acked batch must be re-served");
    server.abort();
}

/// The timeout half of the defect `CONNECT_TIMEOUT`/`REQUEST_TIMEOUT`
/// close: a receiver that accepts the connection and then answers
/// nothing at all must not hang the caller forever.
///
/// Bounded TWICE so a reverted fix cannot hang this suite: the client
/// under test is built with a small timeout via
/// `build_client_with_timeouts`, and the request itself runs on a
/// background thread this test joins through a channel with its OWN,
/// separate bound - so even a client built with no timeout at all fails
/// this test loudly (the `expect` below) rather than blocking `cargo
/// test` indefinitely.
#[test]
fn a_receiver_that_never_answers_is_timed_out_not_hung_forever() {
    use std::sync::mpsc;

    // Accepts the one connection the client below makes, then holds it
    // open without ever reading or writing - answering nothing at all,
    // for longer than this test's own bound, so the client genuinely has
    // nothing to receive rather than a fast connection-reset.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            std::thread::sleep(Duration::from_secs(10));
            drop(stream);
        }
    });

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let client = build_client_with_timeouts(Duration::from_millis(300), Duration::from_millis(300)).unwrap();
        let started = std::time::Instant::now();
        let result = client.get(format!("http://{addr}/sync/cursor")).send();
        let _ = tx.send((result.is_err(), started.elapsed()));
    });

    let (returned_err, elapsed) = rx.recv_timeout(Duration::from_secs(5)).expect(
        "the request must return well inside 5s - a hang here means CONNECT_TIMEOUT/REQUEST_TIMEOUT regressed",
    );
    assert!(returned_err, "a receiver that never answers must be reported as an error, not silently succeed");
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?} - the configured timeout did not fire promptly");
}
