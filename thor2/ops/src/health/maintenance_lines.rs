use super::*;

/// How many writes queued on a replica did NOT land at the drain - refused by
/// the gate or the trial there, or not replayable - and where their copies
/// are. The replica session that wrote them was told "queued" and can never
/// hear the refusal (the trial needs the working copy, which only
/// this machine has), so this line is the only place anyone learns of it.
/// Silent while nothing was ever stranded.
pub fn drain_refusals_line(db: &Path) -> Option<String> {
    let path = crate::drain::stranded_path(db);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(could_not_check("drain", &format!("{} could not be read: {e}", path.display()))),
    };
    let count = text.lines().filter(|l| !l.trim().is_empty()).count();
    (count > 0).then(|| {
        format!(
            "drain: {count} queued write(s) from a replica were refused at the drain (or could not be replayed) and \
             never landed - the replica session was only told 'queued'. Each is kept in {}: read it, and write the \
             ones that still matter again from a session on this machine",
            path.display()
        )
    })
}

/// Rules that went stale, held the end of a turn in two conversations and were
/// then left alone: named here, and for the weekly check to settle with a revise
/// (the rule or its anchor moved) or a retract (it went with what it was about).
/// Silent while there are none; a rule that changed since is not listed.
pub fn stale_left_alone_line(db: &Path) -> Option<String> {
    let ids = serve::stale_guard::left_alone_ids(db);
    (!ids.is_empty()).then(|| {
        format!(
            "stale rules left alone: {} rule(s) could not prove themselves, were held in {} conversations and are not held again until they change: {}. Settle each in the weekly check with a revise or a retract",
            ids.len(),
            serve::stale_guard::MAX_HOLD_SESSIONS,
            ids.join(", ")
        )
    })
}

/// How far back the short summary looks for calls let through and pinned notes taken down.
pub(crate) const RECENT_DAYS: i64 = 30;

/// How many of those the short summary names before it only counts the rest.
pub(crate) const LISTED_AT_MOST: usize = 5;

/// The lines of the short summary about calls a rule let through on the owner's own words in
/// the last 30 days: the five newest, then how many more. None when there are none.
pub(crate) fn owner_asked_lines(db: &Path, now: i64) -> Vec<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![format!("  NOTE: {}", not_checked("calls let through on your own words", &why))],
    };
    let mut recent: Vec<_> = serve::owner_asked::passes(&store, 0, i64::MAX)
        .into_iter()
        // Each record carries its own time.
        .filter(|pass| serve::time::unix_from_iso8601(&pass.at).is_some_and(|at| now - at < RECENT_DAYS * 86_400))
        .collect();
    recent.reverse();
    let mut lines: Vec<String> = recent.iter().take(LISTED_AT_MOST).map(|pass| format!("  NOTE: {}", serve::owner_asked::line(pass))).collect();
    if recent.len() > 5 {
        lines.push(format!("  NOTE: {} more call(s) were let through on your own words in the last 30 days", recent.len() - 5));
    }
    lines
}

/// Component 5: how many fireable items (Rule/Orientation) still have no
/// falsifier - the worklist number, in plain language.
pub fn falsifier_line(db: &Path) -> String {
    let store = match open_store(db) {
        Ok(s) => s,
        Err(_) => return "falsifiers: memory store not available - nothing to count".to_string(),
    };
    let status = match serve::status::store_status(&store) {
        Ok(status) => status,
        Err(e) => return not_checked("falsifiers", &format!("{e:#}")),
    };
    if status.fireable_total == 0 {
        return "falsifiers: no rules or orientations declared yet".to_string();
    }
    if status.missing_falsifier == 0 {
        format!("falsifiers: all {} rule(s)/orientation(s) have one", status.fireable_total)
    } else {
        format!(
            "falsifiers: {} of {} rule(s)/orientation(s) still have no falsifier",
            status.missing_falsifier, status.fireable_total
        )
    }
}
