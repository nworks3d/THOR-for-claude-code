use super::*;

// ----------------------------------------------------- staleness sidecar
//
// A rule that matched the file or command being judged, carried a check its guard would use to
// block, and could not prove its own currency right now is never silently allowed to pass: the
// silence is recorded in a sidecar beside the store, apart from the once-per-session block marker.
// The guards only produce `StaleFinding`s as a by-product of their pass; the caller
// (`serve/src/bin/serve/pre_tool_guard.rs`) folds them in with `record_stale` next to the
// real block decision, never in a way that changes it. The stale-rule Stop guard
// (`serve::stale_guard`) is what reads the sidecar.

/// Why a rule's own currency proof came back negative, when it would otherwise have mattered.
/// Two distinct values, because they mean different things to whoever triages the list:
///   - `Failed` - the check actually RAN and decided false: the anchored path is definitely not
///     there any more (`model::check::Outcome::Fails`). The rule is provably out of date.
///   - `CouldNotRun` - the check could not even be attempted: an escaping path, an empty one, or
///     no resolvable root (`model::check::Outcome::CannotRun`). The rule is not necessarily
///     wrong, but nothing could prove it right either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaleOutcome {
    Failed,
    CouldNotRun,
}

/// One item's staleness record, keyed by item id in the sidecar (see `read_stale`). It exists
/// only for an item whose currency proof does not hold.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StaleRecord {
    pub outcome: StaleOutcome,
    /// The item's own check in plain words (`plain_check`).
    pub check: String,
    pub file: String,
    pub count: u64,
    /// The log's highest seq when `fold_stale` last folded this record in. It is not the
    /// check's own currency, only how far the log had got, so a later reader can tell whether the
    /// item was revised or retracted since (`serve::stale_guard::item_settled`). A sidecar
    /// written without it reads as 0, which can only make an entry more likely to read as
    /// settled, never less.
    #[serde(default)]
    pub seq_at_record: i64,
}

/// Where the staleness sidecar lives: beside the store, never inside a project directory a
/// session could plant one in.
pub fn default_stale_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "absent-guard-stale.json")
}

/// Parse the staleness sidecar: item id -> its `StaleRecord`. Malformed JSON (or a file that
/// never existed) yields an empty map.
pub fn read_stale(text: &str) -> HashMap<String, StaleRecord> {
    serde_json::from_str(text).unwrap_or_default()
}

/// One matching-and-checked candidate that could not prove its own currency, found during a
/// single guard pass. Owned, so the caller can collect the findings of several scans into one
/// `Vec` and hand them to `record_stale` together.
#[derive(Debug, Clone, PartialEq)]
pub struct StaleFinding {
    pub id: String,
    pub outcome: StaleOutcome,
    /// The check in plain words (`plain_check`).
    pub check: String,
    /// The file written, or the command run when the command guard found it.
    pub file: String,
}

/// A check in plain words: which file, and which text it expects or forbids.
pub fn plain_check(check: &Check) -> String {
    let quoted = |literals: &[String]| literals.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(", ");
    match check {
        Check::PathExists { path } => format!("the file {path} must exist"),
        Check::Contains { path, literal } => format!("the file {path} must contain '{literal}'"),
        Check::Absent { path, literal } => format!("the file {path} must not contain '{literal}'"),
        Check::AbsentAll { path, literals } => format!("the file {path} must contain none of {}", quoted(literals)),
        Check::Forbidden { literals } => format!("a call must not carry {}", quoted(literals)),
        Check::Requires { when, required, .. } => format!("a call that reaches '{when}' must carry one of {}", quoted(required)),
    }
}

/// The finding for a candidate whose forbidden-text check names an anchor that cannot prove
/// itself current, or `None` for any other check or an anchor that is fine.
fn stale_forbidden_text_check(id: &str, check: &Check, root: &Path, file: &str) -> Option<StaleFinding> {
    let (check_path, _literals) = absent_literals(check)?;
    let outcome = anchor_staleness(check_path, root)?;
    Some(StaleFinding { id: id.to_string(), outcome, check: plain_check(check), file: file.to_string() })
}

/// Every candidate among `ranked` that matches the file being written (`ranked` is the caller's
/// own `rank::select` output for this file, the same list `find_violation` is handed), carries a
/// check the CONTENT guard would use to block (`Check::Absent`/`Check::AbsentAll`, through the
/// shared `absent_literals`), and could not prove its own currency right now. All of them, not
/// the first: observation has nothing to gain from stopping early. `root: None` means currency
/// can never be proven, so nothing is observed either.
pub fn stale_in_content(ranked: &[RankedItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    ranked
        .iter()
        .filter_map(|candidate| stale_forbidden_text_check(&candidate.id, candidate.item.check.as_ref()?, root, file_path))
        .collect()
}

/// The location guard's mirror of `stale_in_content`, over `items` (the caller's own
/// `Path`+`Dir`-narrowed candidate pool, see `serve/src/guard_verdict/entry.rs`). `items` is not
/// narrowed to this exact file, so containment against `file_path` is decided here, with the same
/// `path_is_or_contains` comparison `first_location_violation` uses, and BEFORE currency: a
/// location rule whose protected directory was just deleted can no longer prove it is there, but
/// its protected path still tells whether this write would have landed inside it. Without that
/// order every Irreversible location rule in the store would be flagged on every write anywhere.
pub fn stale_in_location(items: &[LiveItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    let file_abs = root.join(file_path);
    let mut out = Vec::new();
    for candidate in items {
        let Some(anchor) = location_anchor(&candidate.item) else { continue };
        if !path_is_or_contains(&root.join(anchor), &file_abs) {
            continue;
        }
        let Some(outcome) = anchor_staleness(anchor, root) else { continue };
        let Some(check) = &candidate.item.check else { continue };
        out.push(StaleFinding { id: candidate.id.clone(), outcome, check: plain_check(check), file: file_path.to_string() });
    }
    out
}

/// The `Dir`-anchored content guard's mirror of `stale_in_content`, over `items` (the same
/// `Path`+`Dir`-narrowed pool `first_dir_violation` consumes). Containment (`dir_binding`) is
/// checked BEFORE currency, in the same order and for the same reason as `stale_in_location`.
pub fn stale_in_dir_content(items: &[LiveItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    let file_abs = root.join(file_path);
    items
        .iter()
        .filter(|candidate| dir_binding(&candidate.item).is_some_and(|dir| path_is_or_contains(&root.join(dir), &file_abs)))
        .filter_map(|candidate| stale_forbidden_text_check(&candidate.id, candidate.item.check.as_ref()?, root, file_path))
        .collect()
}

/// The command guard's mirror of `stale_in_dir_content`. A command has no filesystem
/// containment: an anchor reaches a segment of the call (`shell::reaches_any`), checked before
/// currency for the same reason as above. `file` carries the command string itself. This reader
/// cuts `command` in the sh dialect; the hook passes the call's own segments to
/// [`stale_in_command_in`].
pub fn stale_in_command(items: &[LiveItem], command: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    stale_in_command_in(items, &crate::shell::segments(command, crate::shell::Dialect::Sh), command, root)
}

/// [`stale_in_command`] over a call already cut into `segments`.
pub fn stale_in_command_in(
    items: &[LiveItem],
    segments: &[crate::shell::Segment],
    command: &str,
    root: Option<&Path>,
) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    items
        .iter()
        .filter(|candidate| command_bindings(&candidate.item).iter().any(|a| crate::shell::reaches_any(a, segments)))
        .filter_map(|candidate| stale_forbidden_text_check(&candidate.id, candidate.item.check.as_ref()?, root, command))
        .collect()
}

/// Fold this pass into the records: drop what a scan that ran has since found healthy, and count
/// every finding. Returns whether anything changed.
pub fn fold_stale(
    records: &mut HashMap<String, StaleRecord>,
    findings: &[StaleFinding],
    scanned: &[String],
    now_seq: i64,
) -> bool {
    let before = records.len();
    records.retain(|id, _| !scanned.contains(id) || findings.iter().any(|f| &f.id == id));
    let dropped = before - records.len();
    if findings.is_empty() && dropped == 0 {
        return false;
    }
    for finding in findings {
        let record = records.entry(finding.id.clone()).or_insert_with(|| StaleRecord {
            outcome: finding.outcome,
            check: String::new(),
            file: String::new(),
            count: 0,
            seq_at_record: 0,
        });
        record.outcome = finding.outcome;
        record.check = finding.check.clone();
        record.file = finding.file.clone();
        record.count += 1;
        record.seq_at_record = now_seq;
    }
    true
}

/// Fold this pass into the sidecar at `path`, under its lock. A pass with nothing to record leaves
/// the file alone (checked without the lock first, so the common healthy pass never locks).
pub fn record_stale(path: &Path, findings: &[StaleFinding], scanned: &[String], now_seq: i64) -> std::io::Result<()> {
    if findings.is_empty() {
        let kept = std::fs::read_to_string(path).map(|text| read_stale(&text)).unwrap_or_default();
        if !scanned.iter().any(|id| kept.contains_key(id)) {
            return Ok(());
        }
    }
    crate::store_dir::update_json(path, |records: &mut HashMap<String, StaleRecord>| {
        fold_stale(records, findings, scanned, now_seq);
    })
}

/// The text form of `fold_stale` over `existing_text`, or `None` when nothing changed.
#[cfg(test)]
pub fn record_stale_text(
    existing_text: Option<&str>,
    findings: &[StaleFinding],
    scanned: &[String],
    now_seq: i64,
) -> Option<String> {
    let mut records = existing_text.map(read_stale).unwrap_or_default();
    fold_stale(&mut records, findings, scanned, now_seq).then(|| serde_json::to_string(&records).ok()).flatten()
}
