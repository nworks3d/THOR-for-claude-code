use super::*;

#[tokio::test]
async fn status_counts_every_kind_including_zero() {
    let srv = server();
    srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("status-1"))).await;
    let reply = srv.status().await;
    assert!(reply.contains("Rule: 1"), "{reply}");
    assert!(reply.contains("Report: 0"), "a kind with nothing declared must still show 0: {reply}");
    assert!(reply.contains("fireable total (Rule + Orientation): 1"), "{reply}");
    assert!(reply.contains("declared, never fired: 1"), "{reply}");
}

/// Why: a pasted `status` reply carried no build
/// number at all, so a bug report could not say which THOR was running
/// except by build log or git tag. Fails if the version line is
/// reverted: the reply would then start directly with the first kind's
/// count line instead of naming a build at all.
#[tokio::test]
async fn status_reply_starts_with_the_thor_version_line() {
    let srv = server();
    let reply = srv.status().await;
    assert!(
        reply.starts_with(&format!("THOR {}\n", env!("CARGO_PKG_VERSION"))),
        "expected the version line first, got: {reply}"
    );
}

// ------------------------------------------------------- input validation

#[tokio::test]
async fn an_unknown_kind_is_refused_by_name_not_a_panic() {
    let srv = server();
    let mut args = base_remember("bad-kind-1");
    args.kind = "bogus".to_string();
    let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
    assert!(reply.contains("bogus"), "{reply}");
    assert!(reply.contains("rule"), "expects the valid list to be named: {reply}");
}

// ---- Replica capture and replay -------------------------------------
//
// The half of the round trip that lives in this crate: a write arriving
// at a replica is captured instead of applied, and the authority replays
// that capture into its own log. The HTTP hop between the two halves is
// proven separately in ops::transport.

/// Why: a connector that comes up healthy, logs
/// nothing, and answers every real request with 403 because its Host
/// allow-list defaults to loopback. Deployed to a NAS and
/// found only by calling it from another machine - which is exactly the
/// class of failure this project keeps saying it will not ship.
#[test]
fn a_remote_bind_without_an_allowed_host_refuses_to_start() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    thor_core::event_store::EventStore::new(&db).unwrap();
    let err = run_http(&db, "0.0.0.0:5557", None, Some(dir.path().join("inbox.jsonl")), vec![])
        .expect_err("a bind beyond loopback with no allowed host must not start");
    let msg = err.to_string();
    assert!(msg.contains("403"), "the message must name what would go wrong: {msg}");
    assert!(msg.contains("--allowed-host"), "and how to fix it: {msg}");
}

#[test]
fn loopback_binds_are_recognised_and_anything_else_is_remote() {
    for local in ["127.0.0.1:5557", "localhost:5557", "[::1]:5557", "127.0.0.1"] {
        assert!(is_loopback_bind(local), "{local} is local");
    }
    for remote in ["0.0.0.0:5557", "10.0.0.50:5557", "nas:5557"] {
        assert!(!is_loopback_bind(remote), "{remote} reaches beyond this machine");
    }
}

/// Why: on the public directory's
/// scoring of this server: every one of the sixteen tools scored "No
/// annotations are provided, so the description carries the full
/// transparency burden" - none had a title, readOnlyHint, destructiveHint,
/// idempotentHint or openWorldHint at all. Clients use readOnlyHint in
/// particular to treat a read-only tool more lightly, so this reads
/// through `ToolRouter::list_all` - the exact call `#[tool_handler]`'s
/// generated `list_tools` makes (`tools: #router.list_all()`, see
/// rmcp-macros' `tool_handler` macro) - never a text scrape of this file, so
/// a tool whose `#[tool(...)]` attribute forgets `annotations(...)` fails
/// HERE, on the same path a real `tools/list` answers from.
///
/// Table-driven on purpose: a seventeenth tool added without a row here
/// fails on the length check below before its missing annotations could
/// even be read, and a row naming a tool the router does not have fails
/// just as loudly the other way.
#[test]
fn every_tool_carries_its_five_annotation_hints_and_a_title() {
    // name, read_only_hint, destructive_hint, idempotent_hint, open_world_hint
    const EXPECTED: &[(&str, bool, bool, bool, bool)] = &[
        ("get", true, false, true, false),
        ("history", true, false, true, false),
        ("lookup", true, false, true, false),
        ("status", true, false, true, false),
        ("search_code", true, false, true, false),
        ("where_used", true, false, true, false),
        ("outline", true, false, true, false),
        ("library", true, false, true, false),
        ("remember", false, false, false, false),
        ("revise", false, false, false, false),
        ("retract", false, true, true, false),
        ("resolve", false, true, true, false),
        ("pin", false, false, true, false),
        ("unpin", false, false, true, false),
        ("mark", false, false, false, false),
        ("shelve", false, false, false, false),
    ];

    let tools = ThorMcpServer::tool_router().list_all();
    assert_eq!(
        tools.len(),
        EXPECTED.len(),
        "the router lists {} tools but this table expects {} - a tool added or removed without \
             updating this table is exactly the drift this test exists to catch",
        tools.len(),
        EXPECTED.len()
    );

    for &(name, read_only, destructive, idempotent, open_world) in EXPECTED {
        let tool = tools
            .iter()
            .find(|t| t.name.as_ref() == name)
            .unwrap_or_else(|| panic!("'{name}' is in this table but the router does not list it"));
        let annotations = tool.annotations.as_ref().unwrap_or_else(|| {
            panic!("'{name}' has no annotations at all - every tool needs a title and all five hints")
        });
        assert!(
            matches!(annotations.title.as_deref(), Some(t) if !t.trim().is_empty()),
            "'{name}' must carry a non-empty human title"
        );
        assert_eq!(annotations.read_only_hint, Some(read_only), "'{name}' readOnlyHint");
        assert_eq!(annotations.destructive_hint, Some(destructive), "'{name}' destructiveHint");
        assert_eq!(annotations.idempotent_hint, Some(idempotent), "'{name}' idempotentHint");
        assert_eq!(annotations.open_world_hint, Some(open_world), "'{name}' openWorldHint");
    }
}

// ------------------------------------------------------- server identity

/// Why: `ServerInfo::new` alone falls back to rmcp's
/// own `Implementation::from_build_env`, which names the SDK build
/// (verified against rmcp 1.8.0's own source), never a way to tell which
/// THOR build answered. Fails if `get_info`'s `.with_server_info(...)`
/// call is reverted: the name would read back "rmcp" (from
/// `CARGO_CRATE_NAME`) and the version rmcp's own crate version, neither
/// of which is "thor" or this crate's own `CARGO_PKG_VERSION`.
#[test]
fn server_info_names_thor_and_this_crates_own_version() {
    let srv = server();
    let info = srv.get_info();
    assert_eq!(info.server_info.name, "thor");
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
}

// ------------------------------------- the real-call note at the write gate
