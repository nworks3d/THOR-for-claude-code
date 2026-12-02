use super::*;

// ----------------------------------------------------- staleness sidecar
//
// The second half of this module's own opening doctrine (see the top of
// this file): a rule that matched the file being written, carried the one
// check kind its guard would use to block, and could not prove its own
// currency right now is never just silently allowed to pass - that silence
// is itself recorded, in a THIRD sidecar file beside the store, completely
// separate from the once-per-session block marker above (never touched by
// anything below). This sidecar is a one-way ledger: nothing here ever
// reads it, and nothing here ever decides a block from it -
// `stale_in_content`/`stale_in_location` are called purely for their return
// value, which the caller (`serve/src/bin/serve/pre_tool_guard.rs`) folds into the file
// with `record_stale_text` ALONGSIDE the real block decision
// (`find_violation`/`find_location_violation`), never in a way that can
// change it.

/// Why a rule's own currency proof came back negative, when it would
/// otherwise have mattered. Kept as two distinct values, never collapsed
/// into one "stale" bit, because they mean different things to whoever
/// triages this list afterward:
///   - `Failed` - the check actually RAN and decided false: the anchored
///     path is definitely not there any more, right now
///     (`model::check::Outcome::Fails`). The rule is provably out of date.
///   - `CouldNotRun` - the check could not even be attempted: an escaping
///     path, an empty one, or no resolvable root at all
///     (`model::check::Outcome::CannotRun`). The rule is not necessarily
///     wrong, but nothing here could prove it right either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaleOutcome {
    Failed,
    CouldNotRun,
}

/// One item's own staleness record, keyed by item id in the sidecar (see
/// `read_stale`) - never written for an item whose currency proof HOLDS:
/// `stale_in_content`/`stale_in_location` only ever produce a `StaleFinding`
/// in the first place when it does not (see their own doc comments).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StaleRecord {
    pub outcome: StaleOutcome,
    /// The item's own `check` field, in a short readable form (`{:?}` on
    /// `model::item::Check` - already one line, already names the exact
    /// path and literal, so this never needs a bespoke formatter).
    pub check: String,
    pub file: String,
    pub count: u64,
    /// The event store's own seq at the moment this record was last folded
    /// in by `record_stale_text` (that function's own `now_seq` parameter -
    /// the caller's current max seq, saturating at 0 for an empty store, the
    /// exact computation `capture_flag` already uses for its unrelated
    /// `seq_at_flag`). Never the check's own currency - only "how far the
    /// log had gotten" at record time, so a later reader can tell whether
    /// the item has since been revised or retracted (see
    /// `serve::stale_guard::item_settled`, which is built on exactly that
    /// question). `#[serde(default)]` so a sidecar written before this field
    /// existed still parses: a missing value reads as 0 ("since the
    /// beginning of the log"), which can only ever make an old entry MORE
    /// likely to already read as settled, never less - the same fail-open
    /// bias every sidecar in this crate already takes on a field it cannot
    /// recover.
    #[serde(default)]
    pub seq_at_record: i64,
}

/// Where the staleness sidecar lives - the same convention every sidecar
/// file in this crate follows (see `default_marker_path` above,
/// `capture::default_marker_path`): beside the store, never inside a project
/// directory a session could plant one in.
pub fn default_stale_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "absent-guard-stale.json")
}

/// Parse the staleness sidecar: item id -> its own `StaleRecord`. Malformed
/// JSON (or a file that never existed) yields an empty map - fail-open, the
/// same stance every sidecar in this workspace takes.
pub fn read_stale(text: &str) -> HashMap<String, StaleRecord> {
    serde_json::from_str(text).unwrap_or_default()
}

/// One matching-and-checked candidate that could not prove its own currency,
/// found during a single guard pass - owned, never borrowed, so the caller
/// can collect findings from BOTH scans below into one plain `Vec` and hand
/// them to `record_stale_text` together, in one read-modify-write, exactly
/// like every other sidecar in this crate.
#[derive(Debug, Clone, PartialEq)]
pub struct StaleFinding {
    pub id: String,
    pub outcome: StaleOutcome,
    pub check: String,
    pub file: String,
}

/// Every candidate among `ranked` that matches the file being written (by
/// construction: `ranked` is the caller's own `rank::select` output for this
/// exact file - the SAME list `find_violation` itself is handed), carries
/// one of the two check kinds the CONTENT guard would ever use to block
/// (`Check::Absent`/`Check::AbsentAll`, via the shared `absent_literals`
/// filter `first_violation` itself applies, never a second definition of
/// "matches"), and could not prove its own currency right now. Never just
/// the first: unlike a block, which only ever needs the single worst-first
/// violation, observation has nothing to gain from stopping early - every
/// stale candidate in the same pass is equally worth recording. `root: None`
/// means currency can never be proven for anything (mirrors
/// `first_violation`'s own root handling), so nothing here can ever be
/// observed either - not because it is known to be fine, but because
/// nothing could even be tried.
pub fn stale_in_content(ranked: &[RankedItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    let mut out = Vec::new();
    for candidate in ranked {
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, _literals)) = absent_literals(check) else { continue };
        let Some(outcome) = anchor_staleness(check_path, root) else { continue };
        out.push(StaleFinding {
            id: candidate.id.clone(),
            outcome,
            check: format!("{check:?}"),
            file: file_path.to_string(),
        });
    }
    out
}

/// The location guard's own mirror of `stale_in_content` above, over `items`
/// (the caller's own `Path`+`Dir`-narrowed candidate pool - see
/// `serve/src/guard_verdict/entry.rs`'s own comment on why that pool is fetched the way it is,
/// never through `rank::select`). "Matches the file being written" means
/// something different here than it does for the content guard above:
/// `items` is NOT already narrowed to this exact file (the placeholder
/// target's VALUE never mattered when it was fetched - see this module's own
/// top-of-file doc comment), so containment against `file_path` is decided
/// HERE, via the SAME `path_is_or_contains` comparison
/// `first_location_violation` itself uses - checked BEFORE currency,
/// deliberately the opposite order from that function: a location rule whose
/// protected directory was just deleted can no longer prove it is still
/// there, but its protected PATH (the text itself) still tells us whether
/// this particular write would have landed inside it. Skipping the
/// containment check here (the mistake this ordering exists to prevent)
/// would flag every Irreversible location rule in the whole store as stale
/// on every single write anywhere, which is not observation, it is noise.
pub fn stale_in_location(items: &[LiveItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    let file_abs = root.join(file_path);
    let mut out = Vec::new();
    for candidate in items {
        let Some(anchor) = location_anchor(&candidate.item) else { continue };
        let anchor_abs = root.join(anchor);
        if !path_is_or_contains(&anchor_abs, &file_abs) {
            continue;
        }
        let Some(outcome) = anchor_staleness(anchor, root) else { continue };
        let Some(check) = &candidate.item.check else { continue };
        out.push(StaleFinding {
            id: candidate.id.clone(),
            outcome,
            check: format!("{check:?}"),
            file: file_path.to_string(),
        });
    }
    out
}

/// The `Dir`-anchored content guard's own mirror of `stale_in_content` above
/// (never `stale_in_location` - a `Dir`-anchored CONTENT rule is not a
/// location prohibition, so it carries none of `location_anchor`'s extra
/// severity/check-path ties; matching here is `dir_binding`, the SAME
/// extractor `first_dir_violation` itself uses), over `items` (the same
/// `Path`+`Dir`-narrowed pool `first_dir_violation` consumes - see that
/// function's own doc comment). Containment is checked BEFORE currency here,
/// the same deliberately-reversed order `stale_in_location` already uses and
/// for the identical reason (see its own doc comment): skipping it would
/// flag every `Dir`-anchored content rule in the whole store as stale on
/// every single write anywhere its own directory happens not to exist,
/// however unrelated the file actually being written - noise, not
/// observation.
pub fn stale_in_dir_content(items: &[LiveItem], file_path: &str, root: Option<&Path>) -> Vec<StaleFinding> {
    let Some(root) = root else { return Vec::new() };
    let file_abs = root.join(file_path);
    let mut out = Vec::new();
    for candidate in items {
        let Some(dir_value) = dir_binding(&candidate.item) else { continue };
        let dir_abs = root.join(dir_value);
        if !path_is_or_contains(&dir_abs, &file_abs) {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, _literals)) = absent_literals(check) else { continue };
        let Some(outcome) = anchor_staleness(check_path, root) else { continue };
        out.push(StaleFinding {
            id: candidate.id.clone(),
            outcome,
            check: format!("{check:?}"),
            file: file_path.to_string(),
        });
    }
    out
}

/// The command guard's own mirror of `stale_in_dir_content` above (matching
/// here is the command guard's own reach - an anchor reaching a segment of
/// the call, `shell::anchor_reaches` - never `dir_binding`/
/// `path_is_or_contains`: a command has no filesystem containment to test).
/// Anchor-matching is checked BEFORE currency, the same deliberately-reversed
/// order `stale_in_location`/`stale_in_dir_content` already use and for the
/// identical reason (see their own doc comments): skipping it would flag
/// every Command-anchored rule in the whole store as stale on every single
/// command run, however unrelated - noise, not observation. `file` carries
/// the command string itself here (this struct's one field doing double duty
/// across every arm, exactly as it already does for the `Dir`-anchored arm
/// above) - folds into the SAME `absent-guard-stale.json` sidecar the other
/// two arms already write (via the caller's own `record_stale_text`):
/// `StaleRecord`/`StaleFinding` are keyed by item id, never by "file" vs
/// "command", so this needs no sidecar of its own the way the BLOCK marker
/// does (`default_command_marker_path` above). This reader cuts `command` in
/// the sh dialect; the hook passes the call's own segments to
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
    let mut out = Vec::new();
    for candidate in items {
        let anchors = command_bindings(&candidate.item);
        if !anchors.iter().any(|a| crate::shell::reaches_any(a, segments)) {
            continue;
        }
        let Some(check) = &candidate.item.check else { continue };
        let Some((check_path, _literals)) = absent_literals(check) else { continue };
        let Some(outcome) = anchor_staleness(check_path, root) else { continue };
        out.push(StaleFinding {
            id: candidate.id.clone(),
            outcome,
            check: format!("{check:?}"),
            file: command.to_string(),
        });
    }
    out
}

pub fn record_stale_text(
    existing_text: Option<&str>,
    findings: &[StaleFinding],
    scanned: &[String],
    now_seq: i64,
) -> Option<String> {
    let mut records = existing_text.map(read_stale).unwrap_or_default();
    let before = records.len();
    records.retain(|id, _| !scanned.contains(id) || findings.iter().any(|f| &f.id == id));
    let dropped = before - records.len();
    if findings.is_empty() && dropped == 0 {
        return None;
    }
    for finding in findings {
        match records.get_mut(&finding.id) {
            Some(existing) => {
                existing.outcome = finding.outcome;
                existing.check = finding.check.clone();
                existing.file = finding.file.clone();
                existing.count += 1;
                existing.seq_at_record = now_seq;
            }
            None => {
                records.insert(
                    finding.id.clone(),
                    StaleRecord {
                        outcome: finding.outcome,
                        check: finding.check.clone(),
                        file: finding.file.clone(),
                        count: 1,
                        seq_at_record: now_seq,
                    },
                );
            }
        }
    }
    serde_json::to_string(&records).ok()
}
