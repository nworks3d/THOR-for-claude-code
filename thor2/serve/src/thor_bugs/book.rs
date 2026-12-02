use super::*;

/// Where a candidate stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    New,
    Presented,
    Reported,
    Resolved,
}

/// A bug candidate: a finding with its history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub fingerprint: String,
    #[serde(flatten)]
    pub finding: Finding,
    /// "2.5.0 (build <id>, renderer <n>)" of the build that last saw it.
    pub version: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub seen: u32,
    pub status: Status,
    #[serde(default)]
    pub presented_unix: Option<i64>,
    #[serde(default)]
    pub presentations: u32,
    /// Closed because an upgrade came after the evidence (`retire_old_evidence`);
    /// only a NEW sighting by the new build reopens it.
    #[serde(default)]
    pub resolved_by_upgrade: bool,
}

/// The whole sidecar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    /// The log position the last scan read to.
    #[serde(default)]
    pub scanned_seq: i64,
    /// When the last scan ran (unix seconds): a hook never scans twice within
    /// `SCAN_EVERY_SECONDS`.
    #[serde(default)]
    pub last_scan_unix: i64,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
    /// Sessions that were nudged, by unix time: at most one candidate each.
    #[serde(default)]
    pub nudged: BTreeMap<String, i64>,
}

pub fn load(db: &Path) -> Book {
    std::fs::read_to_string(thor_core::sidecar::beside(db, FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn save(db: &Path, book: &Book) {
    if let Ok(text) = serde_json::to_string_pretty(book) {
        let _ = crate::store_dir::write(&thor_core::sidecar::beside(db, FILE), text);
    }
}

/// "2.5.0 (build <id>, renderer <n>)": which THOR this is.
pub fn version_text() -> String {
    format!("{} (build {}, renderer {})", env!("CARGO_PKG_VERSION"), crate::BUILD_ID, model::gate::MACHINE_RENDERER_REV)
}

/// Note a sighting: a new candidate, or one more sighting of a known one.
/// Returns whether the candidate is new. A resolved candidate seen again by a
/// LATER build is reopened; by the same build it stays resolved.
pub fn upsert(book: &mut Book, finding: Finding, now: i64, version: &str) -> bool {
    let finding = finding.capped();
    let fingerprint = finding.fingerprint();
    if let Some(known) = book.candidates.iter_mut().find(|c| c.fingerprint == fingerprint) {
        known.last_seen = now;
        known.seen = known.seen.saturating_add(1);
        if known.status == Status::Resolved && (known.version != version || known.resolved_by_upgrade) {
            known.status = Status::New;
            known.presented_unix = None;
            known.presentations = 0;
            known.resolved_by_upgrade = false;
        }
        known.version = version.to_string();
        known.finding = finding;
        return false;
    }
    book.candidates.push(Candidate {
        fingerprint,
        finding,
        version: version.to_string(),
        first_seen: now,
        last_seen: now,
        seen: 1,
        status: Status::New,
        presented_unix: None,
        presentations: 0,
        resolved_by_upgrade: false,
    });
    true
}

/// THE FIRST THING AN INSTALL DOES TO THE CANDIDATES. Evidence logged up to
/// `head` was left by the builds that ran before this one, so a candidate
/// that is still new or presented and was last seen by another build is
/// closed as resolved by the upgrade, and the scan watermark moves to `head`:
/// the log before this install is never read as evidence of the new build. A
/// candidate that already has a recorded outcome, and one the current build
/// itself found, stay as they are. Only a sighting AFTER this (`upsert` by
/// the new build) can raise one again. Returns how many were closed.
pub fn retire_old_evidence(book: &mut Book, head: i64, version: &str) -> usize {
    let mut closed = 0;
    for c in &mut book.candidates {
        if matches!(c.status, Status::New | Status::Presented) && c.version != version {
            c.status = Status::Resolved;
            c.resolved_by_upgrade = true;
            closed += 1;
        }
    }
    book.scanned_seq = book.scanned_seq.max(head);
    closed
}

/// `retire_old_evidence` on the sidecar beside `db`, as the installer calls it.
/// Best effort: no store to open, nothing retired.
pub fn retire_old_evidence_at(db: &Path) -> usize {
    let Ok(store) = crate::store_dir::open_existing(db) else { return 0 };
    let head = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
    let mut book = load(db);
    let closed = retire_old_evidence(&mut book, head, &version_text());
    save(db, &book);
    closed
}

/// Record one finding at once, from a caller that knows the store (the
/// installer, doctor, the sweep). Returns whether it is a new candidate.
pub fn add(db: &Path, finding: Finding) -> bool {
    let mut book = load(db);
    let new = upsert(&mut book, finding, crate::time::now_unix(), &version_text());
    save(db, &book);
    new
}

// ----------------------------------------------------------------------- mode

/// The mode the install wrote, `None` when it wrote none.
pub fn read_mode(db: &Path) -> Option<Mode> {
    let text = std::fs::read_to_string(thor_core::sidecar::beside(db, MODE_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    match value.get("mode")?.as_str()? {
        "release" => Some(Mode::Release),
        "test" => Some(Mode::Test),
        _ => None,
    }
}

pub fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Release => "release",
        Mode::Test => "test",
    }
}

/// Whether the user switched bug reporting off (`install --set-mode off`,
/// first-session question 7). Nothing is then offered and nothing is sent, and
/// a later plain install keeps it that way.
pub fn bug_reports_off(db: &Path) -> bool {
    std::fs::read_to_string(thor_core::sidecar::beside(db, MODE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("mode").and_then(|m| m.as_str()).map(|m| m == "off"))
        .unwrap_or(false)
}

/// Switch bug reporting off. `read_mode` then answers `None`, which is the
/// state in which THOR offers nothing at all.
pub fn write_bug_reports_off(db: &Path) -> std::io::Result<()> {
    let mut object = std::fs::read_to_string(thor_core::sidecar::beside(db, MODE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    object.insert("mode".to_string(), serde_json::Value::String("off".to_string()));
    crate::store_dir::write_durable(&thor_core::sidecar::beside(db, MODE_FILE), serde_json::Value::Object(object).to_string())
}

/// Write the mode. Called by the installer, never by a hook.
pub fn write_mode(db: &Path, mode: Mode) -> std::io::Result<()> {
    // The file also carries the plan (`serve::plan`): keep every other key.
    let mut object = std::fs::read_to_string(thor_core::sidecar::beside(db, MODE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    object.insert("mode".to_string(), serde_json::Value::String(mode_word(mode).to_string()));
    crate::store_dir::write_durable(&thor_core::sidecar::beside(db, MODE_FILE), serde_json::Value::Object(object).to_string())
}

// --------------------------------------------------------------------- panics

/// One hook panic as the sidecar keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanicRecord {
    pub at: i64,
    pub event: String,
    /// `file:line` of THOR's own source.
    pub location: String,
}

pub(crate) fn read_panics(db: &Path) -> Vec<PanicRecord> {
    std::fs::read_to_string(thor_core::sidecar::beside(db, PANIC_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Remember that a hook panicked. Must itself never panic: every step is
/// best effort.
pub fn record_panic(db: &Path, event: &str, location: &str) {
    let mut all = read_panics(db);
    all.push(PanicRecord { at: crate::time::now_unix(), event: event.chars().take(40).collect(), location: location.chars().take(120).collect() });
    let skip = all.len().saturating_sub(PANICS_KEPT);
    all.drain(..skip);
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = crate::store_dir::write(&thor_core::sidecar::beside(db, PANIC_FILE), text);
    }
}

// ----------------------------------------------------------------------- scan
