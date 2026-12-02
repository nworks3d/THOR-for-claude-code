//! HTTP transport for replicating the append-only log to a remote replica.
//!
//! The log is append-only with a hash chain, so replication reduces to one
//! question asked over and over: "where does the receiver's chain end?" - and
//! one answer: "here is everything after that point, in order." The receiver
//! (this module's `run_receiver`) never accepts anything that does not
//! continue its own chain; a gap, a fork, or a tampered payload is refused
//! with a reason and writes nothing (`EventStore::ingest_batch` already
//! guarantees the batch is atomic - see core/src/event_store/ingest.rs). The shipper
//! (`push_once`) asks the receiver where it stands (`remote_cursor`) and
//! sends only the events after that point.
//!
//! Auth is a single shared secret, presented as an HTTP bearer token and
//! compared in constant time so a wrong guess cannot be narrowed down by
//! response timing. The token is the ONLY protection this transport has: run
//! it on a LAN or a private tunnel, never expose it to the open internet.

use anyhow::bail;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thor_core::event_store::{EventStore, IngestOutcome, ShippedEvent};
use thor_core::inbox::{self, InboxOp};



#[cfg(test)]
mod tests;

/// Default upper bound on events per shipment; a lone oversized event still
/// ships alone rather than stalling replication forever (see `plan_batch`).
pub const DEFAULT_BATCH: usize = 256;

#[derive(Clone)]
struct ReceiverState {
    store: Arc<Mutex<EventStore>>,
    token: Arc<String>,
    /// Where this receiver's capture inbox lives, when it is running as a
    /// replica that accepts writes (see `thor_core::inbox`). `None` on a
    /// plain mirror: it then answers the pull with `capture_enabled: false`
    /// rather than an empty batch, so a drain against the wrong receiver is
    /// reported instead of looking like a healthy nothing-to-do.
    inbox: Option<Arc<PathBuf>>,
}

/// The receiver's resume cursor: its hole-proof contiguous tip.
#[derive(Debug, Serialize, Deserialize)]
pub struct CursorResponse {
    pub contiguous_seq: i64,
    pub tip_hash: String,
}

/// A shipment: a batch of events in chain order.
#[derive(Serialize, Deserialize)]
pub struct ShipRequest {
    pub events: Vec<ShippedEvent>,
}

/// The receiver's answer to a shipment.
#[derive(Debug, Serialize, Deserialize)]
pub struct ShipResponse {
    pub status: String,
    #[serde(default)]
    pub applied: usize,
    #[serde(default)]
    pub skipped: usize,
    pub contiguous_seq: i64,
    pub tip_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_seq: Option<i64>,
}

/// What a receiver answers to an inbox pull.
///
/// `capture_enabled` is the field that matters as much as the batch: a
/// receiver with no inbox configured can never hold a capture, and saying so
/// is a different answer from "nothing was captured this hour". Without it,
/// forgetting to switch a replica into capture mode reads as a permanently
/// healthy drain - the same defect class `push_once` catches with its AHEAD
/// and DIFFERENT-tip refusals.
#[derive(Debug, Serialize, Deserialize)]
pub struct InboxPullResponse {
    pub capture_enabled: bool,
    #[serde(default)]
    pub ops: Vec<InboxOp>,
    /// How many lines of the queue were damaged and so could not be replayed
    /// They are kept on the receiver; the drain says so.
    #[serde(default)]
    pub unreadable: usize,
    /// Where the receiver keeps those lines (a path on the receiver's machine).
    #[serde(default)]
    pub set_aside_in: String,
}

/// Constant-time byte compare so a wrong token cannot be narrowed down by
/// early-exit timing. The length check leaks only the token LENGTH.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// True iff `headers` carries `Authorization: Bearer <token>` matching
/// `token`. An empty configured token NEVER authorizes - a blank secret must
/// not become a skeleton key even if it somehow got configured that way.
fn authorized(headers: &HeaderMap, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, tok)| tok);
    match presented {
        Some(p) => ct_eq(p.as_bytes(), token.as_bytes()),
        None => false,
    }
}

/// A 500 that says what failed, in the answer and on the receiver's own output: a bare 500
/// tells nobody what to look at.
fn internal_error(what: &str, why: impl std::fmt::Display) -> (StatusCode, String) {
    let said = format!("the receiver could not {what}: {why}");
    eprintln!("{said}");
    (StatusCode::INTERNAL_SERVER_ERROR, said)
}

async fn cursor_handler(
    State(st): State<ReceiverState>,
    headers: HeaderMap,
) -> Result<Json<CursorResponse>, (StatusCode, String)> {
    if !authorized(&headers, &st.token) {
        return Err((StatusCode::UNAUTHORIZED, String::new()));
    }
    let store = st.store.clone();
    let (contiguous_seq, tip_hash) = tokio::task::spawn_blocking(move || {
        let s = store.lock().unwrap_or_else(|p| p.into_inner());
        s.contiguous_tip()
    })
    .await
    .map_err(|e| internal_error("read its cursor", e))?
    .map_err(|e| internal_error("read its cursor", e))?;
    Ok(Json(CursorResponse { contiguous_seq, tip_hash }))
}

async fn append_handler(
    State(st): State<ReceiverState>,
    headers: HeaderMap,
    Json(req): Json<ShipRequest>,
) -> Result<(StatusCode, Json<ShipResponse>), (StatusCode, String)> {
    if !authorized(&headers, &st.token) {
        return Err((StatusCode::UNAUTHORIZED, String::new()));
    }
    let store = st.store.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
        s.ingest_batch(&req.events)
    })
    .await
    .map_err(|e| internal_error("take in a batch", e))?
    .map_err(|e| internal_error("take in a batch", e))?;

    let (code, resp) = match outcome {
        IngestOutcome::Applied { applied, skipped, contiguous_seq, tip_hash } => (
            StatusCode::OK,
            ShipResponse {
                status: "applied".to_string(),
                applied,
                skipped,
                contiguous_seq,
                tip_hash,
                reason: None,
                at_seq: None,
            },
        ),
        IngestOutcome::Rejected { reason, at_seq, contiguous_seq, tip_hash } => (
            StatusCode::CONFLICT,
            ShipResponse {
                status: "rejected".to_string(),
                applied: 0,
                skipped: 0,
                contiguous_seq,
                tip_hash,
                reason: Some(reason),
                at_seq: Some(at_seq),
            },
        ),
    };
    Ok((code, Json(resp)))
}

/// GET /inbox/pull - rotate the capture inbox and serve the pending batch so
/// the authority can replay it. Bearer-gated like everything else here.
///
/// The rotation happens on the READ, not on the ack: captures arriving while
/// the authority is applying this batch land in a fresh file and are never
/// swept into a batch that is already being processed. See
/// `thor_core::inbox::rotate_and_read` for why an un-acked batch is served
/// again rather than dropped.
async fn inbox_pull_handler(
    State(st): State<ReceiverState>,
    headers: HeaderMap,
) -> Result<Json<InboxPullResponse>, (StatusCode, String)> {
    if !authorized(&headers, &st.token) {
        return Err((StatusCode::UNAUTHORIZED, String::new()));
    }
    let Some(path) = st.inbox.clone() else {
        return Ok(Json(InboxPullResponse { capture_enabled: false, ops: Vec::new(), unreadable: 0, set_aside_in: String::new() }));
    };
    let failed = |e: String| internal_error("read its capture inbox", e);
    let kept_in = inbox::unreadable_path(&path);
    let batch = tokio::task::spawn_blocking(move || inbox::rotate_and_read(&path))
        .await
        .map_err(|e| failed(e.to_string()))?
        .map_err(|e| failed(e.to_string()))?;
    let unreadable = batch.unreadable.len();
    Ok(Json(InboxPullResponse {
        capture_enabled: true,
        ops: batch.ops,
        unreadable,
        set_aside_in: if unreadable > 0 { kept_in.display().to_string() } else { String::new() },
    }))
}

/// POST /inbox/ack - the authority applied the pulled batch, so the draining
/// file may go. Acking a receiver that has no inbox, or acking twice, is
/// success: the delivery is at-least-once, and an ack that errors on a
/// repeat would turn a harmless retry into a stuck drain.
async fn inbox_ack_handler(
    State(st): State<ReceiverState>,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, String)> {
    if !authorized(&headers, &st.token) {
        return Err((StatusCode::UNAUTHORIZED, String::new()));
    }
    let Some(path) = st.inbox.clone() else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let failed = |e: String| internal_error("clear its capture inbox", e);
    tokio::task::spawn_blocking(move || inbox::drop_draining(&path))
        .await
        .map_err(|e| failed(e.to_string()))?
        .map_err(|e| failed(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The receiver's axum router: GET /sync/cursor (where do you stand) + POST
/// /sync/append (here is what comes next), plus GET /inbox/pull and POST
/// /inbox/ack when this receiver also captures writes. Exposed separately
/// from `run_receiver` so tests can drive it without a live socket.
fn receiver_router(store: Arc<Mutex<EventStore>>, token: String, inbox: Option<PathBuf>) -> Router {
    let state = ReceiverState { store, token: Arc::new(token), inbox: inbox.map(Arc::new) };
    Router::new()
        .route("/sync/cursor", get(cursor_handler))
        .route("/sync/append", post(append_handler))
        .route("/inbox/pull", get(inbox_pull_handler))
        .route("/inbox/ack", post(inbox_ack_handler))
        .with_state(state)
}

/// Run the receiver on `bind` (e.g. `0.0.0.0:5555`), ingesting shipped
/// batches into the store at `db`. Blocking - owns its own tokio runtime.
/// Refuses to start on an empty token so an endpoint is never accidentally
/// opened with no auth in front of it.
pub fn run_receiver(db: &Path, bind: &str, token: String, inbox: Option<PathBuf>) -> anyhow::Result<()> {
    if token.trim().is_empty() {
        bail!("a receiver needs a non-empty shared secret - refusing to open an unauthenticated endpoint");
    }
    let store = Arc::new(Mutex::new(EventStore::new(db)?));
    let capture = inbox.clone();
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let app = receiver_router(store, token, inbox);
        let listener = tokio::net::TcpListener::bind(bind).await?;
        println!("thor sync receiver listening on http://{bind}/sync (bearer-gated)");
        match &capture {
            Some(p) => println!("capture inbox enabled at {} - writes arriving here are queued for the authority to drain", p.display()),
            None => println!("capture inbox NOT enabled - this receiver is a mirror only, and a write reaching it has nowhere to go"),
        }
        axum::serve(listener, app).await?;
        Ok::<(), anyhow::Error>(())
    })
}

/// Bounds on every HTTP call this transport makes to a receiver, so one that
/// is slow, unreachable, or silently dropping packets fails the call in
/// seconds - never as a process that simply never returns.
///
/// TWO SEPARATE BOUNDS, because they guard two different phases. `CONNECT`
/// covers only reaching the receiver at all: this transport is LAN/tailnet
/// only (see this module's own top comment), so a TCP handshake with a
/// machine on the same network either completes in a fraction of a second or
/// the receiver simply is not there to answer - 5 seconds is already
/// generous slack for a NAS waking from sleep. `REQUEST` covers everything
/// after that, including the receiver validating and answering a batch of up
/// to `DEFAULT_BATCH` events, which legitimately takes longer than a
/// handshake.
///
/// Why: On the receiver on the owner's NAS
/// began refusing the hourly `sync ship`, and the scheduled task sat in a
/// ghost "Running" state for four weeks: the run never returned, so it never
/// reached the error handling `sync.rs`'s `main` already has (print one line
/// to stderr, exit non-zero - see this crate's own tests for proof that path
/// works once it is reached). A bound that is never set cannot fire, no
/// matter how correct the code past it is.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// `build_client`, with both bounds given explicitly - the seam a test uses
/// to shrink them, so proving the timeout fires does not cost the suite 30
/// real seconds per test (see `a_receiver_that_never_answers_is_timed_out_not_hung_forever`).
fn build_client_with_timeouts(connect: Duration, request: Duration) -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().connect_timeout(connect).timeout(request).build()?)
}

fn build_client() -> anyhow::Result<reqwest::blocking::Client> {
    build_client_with_timeouts(CONNECT_TIMEOUT, REQUEST_TIMEOUT)
}

/// One receiver as the shipping side talks to it: the address, one HTTP client for all calls
/// and the bearer header every call carries.
struct Link {
    base: String,
    client: reqwest::blocking::Client,
    auth: String,
}

impl Link {
    fn open(base: &str, token: &str) -> anyhow::Result<Link> {
        Ok(Link { base: base.trim_end_matches('/').to_string(), client: build_client()?, auth: format!("Bearer {token}") })
    }

    fn get(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.client.get(format!("{}{path}", self.base)).header(header::AUTHORIZATION, &self.auth)
    }

    fn post(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.client.post(format!("{}{path}", self.base)).header(header::AUTHORIZATION, &self.auth)
    }
}

/// Refuse a 401 with the one sentence that tells what to fix; `when` says at which step.
fn reject_unauthorized(resp: &reqwest::blocking::Response, when: &str) -> anyhow::Result<()> {
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!("receiver rejected the shared secret (401){when} - it must match on both sides");
    }
    Ok(())
}

/// The receiver's reason after its status, for a failure message (`: <body>`, or nothing).
fn said_by(resp: reqwest::blocking::Response) -> String {
    let said = resp.text().unwrap_or_default();
    if said.trim().is_empty() {
        String::new()
    } else {
        format!(": {}", said.trim())
    }
}

/// Ask the receiver at `base` where it stands: its hole-proof contiguous tip.
pub fn remote_cursor(base: &str, token: &str) -> anyhow::Result<CursorResponse> {
    remote_cursor_over(&Link::open(base, token)?)
}

fn remote_cursor_over(link: &Link) -> anyhow::Result<CursorResponse> {
    let resp = link.get("/sync/cursor").send()?;
    reject_unauthorized(&resp, "")?;
    Ok(resp.error_for_status()?.json::<CursorResponse>()?)
}

/// Pull (and rotate) the capture inbox of the receiver at `base`.
///
/// The batch is NOT gone from the receiver after this: it sits in the
/// draining slot until `ack_inbox` confirms the authority applied it. Call
/// the ack only after the writes actually landed, never before.
pub fn pull_inbox(base: &str, token: &str) -> anyhow::Result<InboxPullResponse> {
    let link = Link::open(base, token)?;
    let resp = link.get("/inbox/pull").send()?;
    reject_unauthorized(&resp, "")?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!(
            "the receiver at {} has no /inbox/pull route - it is running a build from before \
             capture existed, so nothing written there can ever reach this store. Update it.",
            link.base
        );
    }
    let status = resp.status();
    if !status.is_success() {
        bail!("the receiver at {} answered {status}{}", link.base, said_by(resp));
    }
    Ok(resp.json::<InboxPullResponse>()?)
}

/// Tell the receiver at `base` that the pulled batch was applied, so it may
/// drop the draining copy.
pub fn ack_inbox(base: &str, token: &str) -> anyhow::Result<()> {
    let link = Link::open(base, token)?;
    let resp = link.post("/inbox/ack").send()?;
    reject_unauthorized(&resp, " on the ack - the batch stays queued")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("the receiver at {} answered {status} to the ack, so the batch stays queued{}", link.base, said_by(resp));
    }
    Ok(())
}

/// The most bytes of events one shipment carries. The receiver takes a request
/// body of about 2 MiB (axum's default, which it never changes), and the JSON
/// around the events adds to what they weigh, so a shipment stays at half of it.
/// A count alone is not enough: 256 events of a few KB fit, but 256 events
/// of a long evaluation report do not, and the receiver would answer 413 to
/// the same batch every hour for ever.
pub const MAX_BATCH_BYTES: usize = 1_000_000;

/// How many events from the front of `events` fit in one shipment - at most
/// `count_cap` and at most `MAX_BATCH_BYTES` of JSON, but always at least 1 so a
/// lone oversized event still ships instead of stalling replication forever.
fn plan_batch(events: &[ShippedEvent], count_cap: usize) -> usize {
    let mut bytes = 0usize;
    let mut taken = 0usize;
    for event in events.iter().take(count_cap.max(1)) {
        // The event as it travels, and the comma after it.
        let size = serde_json::to_vec(event).map(|json| json.len() + 1).unwrap_or(0);
        if taken > 0 && bytes + size > MAX_BATCH_BYTES {
            break;
        }
        bytes += size;
        taken += 1;
    }
    taken
}

/// Summary of a completed push.
#[derive(Debug, Clone, Copy)]
pub struct PushSummary {
    pub applied: usize,
    pub skipped: usize,
    pub batches: usize,
    pub final_cursor: i64,
}

/// Push `store`'s backlog to a remote receiver at `base`. Reads the
/// receiver's contiguous cursor, then ships `events_since(cursor)` in
/// `batch`-sized chunks, advancing the cursor on every 200 and resuming from
/// the receiver's returned tip on a 409. A 409 whose reported tip does not
/// strictly advance (or lands outside our own log) means the gap or fork
/// cannot be healed by shipping more - that is reported plainly, never
/// retried silently.
pub fn push_once(store: &EventStore, base: &str, token: &str, batch: usize) -> anyhow::Result<PushSummary> {
    let link = Link::open(base, token)?;
    let batch = batch.max(1);

    let remote = remote_cursor_over(&link)?;
    let (our_seq, our_hash) = store.contiguous_tip()?;

    // Two ways for this to be a no-op that reports success, and an hourly
    // scheduled ship would write "0 applied" into a log for weeks either way.
    // Both are caught here, before a single event moves, because the loop
    // below can only ever see "nothing to send" and break.
    if remote.contiguous_seq > our_seq {
        bail!(
            "the receiver is AHEAD of this store (it is at seq {}, we are at {}) - it is not a \
             replica of this store, and shipping cannot make it one. Check that --db and --to \
             are the pair you meant before doing anything else.",
            remote.contiguous_seq, our_seq
        );
    }
    if remote.contiguous_seq == our_seq && remote.tip_hash != our_hash {
        bail!(
            "the receiver is at the same height (seq {our_seq}) but a DIFFERENT tip ({} vs our \
             {}) - the two logs forked and there is nothing left to ship, so this would look \
             like a healthy no-op forever. Run the health check on both stores.",
            remote.tip_hash, our_hash
        );
    }

    let mut cursor = remote.contiguous_seq;
    let mut total_applied = 0usize;
    let mut total_skipped = 0usize;
    let mut batches = 0usize;

    // The backlog is read once; each batch starts after the cursor in it.
    let backlog = store.events_since(cursor)?;
    loop {
        let pending = &backlog[backlog.partition_point(|e| e.seq <= cursor)..];
        if pending.is_empty() {
            break;
        }
        let our_tip = store.get_next_seq()? - 1;
        let candidates: Vec<ShippedEvent> = pending.iter().take(batch).map(|e| e.to_shipped()).collect();
        let take = plan_batch(&candidates, batch);
        let chunk: Vec<ShippedEvent> = candidates[..take].to_vec();
        let first_seq = chunk.first().map(|e| e.seq).unwrap_or(0);
        let (chunk_len, chunk_bytes) = (chunk.len(), serde_json::to_vec(&chunk).map(|json| json.len()).unwrap_or(0));

        let resp = link.post("/sync/append").json(&ShipRequest { events: chunk }).send()?;
        batches += 1;
        let status = resp.status();

        if status == reqwest::StatusCode::OK {
            let body: ShipResponse = resp.json()?;
            total_applied += body.applied;
            total_skipped += body.skipped;
            if body.contiguous_seq <= cursor || body.contiguous_seq > our_tip {
                bail!(
                    "protocol violation: receiver acked 200 but reported contiguous_seq {} (our cursor was {}, our tip is {}) - refusing to loop or skip data",
                    body.contiguous_seq, cursor, our_tip
                );
            }
            cursor = body.contiguous_seq;
        } else if status == reqwest::StatusCode::CONFLICT {
            let body: ShipResponse = resp.json()?;
            if body.contiguous_seq <= cursor || body.contiguous_seq > our_tip {
                bail!(
                    "receiver refused at seq {:?}: {} (its tip is seq {}, our cursor was {}, our tip is {}) - shipping cannot heal a fork or a hole; run the health check on both stores",
                    body.at_seq, body.reason.unwrap_or_default(), body.contiguous_seq, cursor, our_tip
                );
            }
            cursor = body.contiguous_seq;
        } else if status == reqwest::StatusCode::UNAUTHORIZED {
            reject_unauthorized(&resp, " mid-push")?;
        } else if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
            bail!(
                "the receiver refused a shipment as too large (413): {} event(s) from seq {first_seq}, about {} bytes, while the receiver takes about 2 MB in one request. Nothing was lost. When it is one single event of that size, nothing after it can be shipped until it is smaller",
                chunk_len,
                chunk_bytes
            );
        } else {
            bail!("receiver returned {status}{}", said_by(resp));
        }
    }

    Ok(PushSummary { applied: total_applied, skipped: total_skipped, batches, final_cursor: cursor })
}

/// Local + (optionally) remote sync status, as data - `ops::install`'s CLI
/// and the health check both render this into their own wording, so the two
/// never have to agree on phrasing, only on the numbers.
pub struct SyncStatus {
    pub local_contiguous_seq: i64,
    pub local_tip_hash: String,
    pub remote: Option<Result<CursorResponse, String>>,
}

/// Live probe of sync status: this store's contiguous tip and, when a
/// receiver base URL is given, the replica's tip too. Never persists
/// anything - a fresh read every time, like `thor_core::event_store`'s own
/// `contiguous_tip`. Reports on a store without ever creating one
/// (`EventStore::open_existing`).
pub fn sync_status(db: &Path, remote: Option<(&str, &str)>) -> anyhow::Result<SyncStatus> {
    let store = EventStore::open_existing(db)?;
    let (local_contiguous_seq, local_tip_hash) = store.contiguous_tip()?;
    let remote = remote.map(|(base, token)| remote_cursor(base, token).map_err(|e| e.to_string()));
    Ok(SyncStatus { local_contiguous_seq, local_tip_hash, remote })
}
