use super::*;

/// How long a successful ship (`ops::transport::push_once`, run hourly by
/// the owner's own scheduled task via `sync ship`) may age before this line
/// calls it stale.
///
/// WHY THREE HOURS. The task runs hourly, so one missed cycle is an hour
/// overdue and two missed cycles is two - either is explained by an ordinary
/// reboot or a NAS that blinked off for a firmware update, and neither is
/// the failure this line exists to catch. Three hours is the first point the
/// SAME hourly task has had three consecutive chances to run and used none
/// of them - a real gap, not noise from a single missed run. Without a ceiling a
/// task can run four WEEKS past it before a person notices
/// the date by hand (see `ops::ship_state`'s own doc comment) - three hours
/// only has to be small next to that.
pub const SHIP_STALE_CEILING_HOURS: u64 = 3;

/// The off-site backup, in plain words: where the last copy went and when,
/// or - when the last attempt failed - that it is failing, since when and
/// why. `None` only before any backup has run here. The backup runs inside a
/// SessionStart hook, where a failure is invisible, so this is where the owner
/// learns the copy has gone stale, and which place it is supposed to reach.
pub fn backup_line(db: &Path) -> Option<String> {
    backup_line_at(db, crate::backup_state::now_unix())
}

/// `nas (//host/share/folder)`, or just the folder name when no remote was
/// ever recorded.
pub(crate) fn backup_target_text(state: &crate::backup_state::BackupState) -> String {
    let repo = if state.repo.is_empty() { "the backup repository" } else { state.repo.as_str() };
    match (state.remote.is_empty(), state.address.is_empty()) {
        (true, _) => repo.to_string(),
        (false, true) => format!("{repo} (remote {})", state.remote),
        (false, false) => format!("{repo} (remote {}: {})", state.remote, state.address),
    }
}

/// A copy with no remote named stays on this computer (`install --set-backup local`):
/// it protects against a damaged memory file and not against a dead disk, and the line
/// says so, so it never reads as if every copy were off-site.
pub(crate) fn backup_line_at(db: &Path, now: u64) -> Option<String> {
    let state = crate::backup_state::read(db)?;
    let target = backup_target_text(&state);
    let stays_here = state.remote.is_empty();
    if !state.is_failing() {
        if state.last_ok_unix == 0 {
            return None;
        }
        let hours = now.saturating_sub(state.last_ok_unix) / 3600;
        if stays_here {
            return Some(format!(
                "backup: last copy went to {target} on this computer only, {hours}h ago - a copy that stays here does not survive a dead disk"
            ));
        }
        return Some(format!("backup: last copy went to {target}, {hours}h ago"));
    }
    let hours = now.saturating_sub(state.failing_since_unix) / 3600;
    let copy = if stays_here { "copy" } else { "off-site copy" };
    Some(format!(
        "backup to {target} failing since {} ({hours}h ago): {} - the {copy} is not being updated; run backup.exe by hand and read what it prints",
        serve::time::iso8601_from_unix(state.failing_since_unix as i64),
        state.last_error
    ))
}

/// Component: how long ago `sync ship` last completed without error, read
/// from the sidecar `ops::ship_state` writes beside `db` on every attempt.
///
/// FOUR SHAPES, CHECKED IN THIS ORDER, once a sidecar carries the newer
/// per-attempt fields (`ShipState::last_attempt_unix` is `Some` - see below
/// for the sidecar that does not):
///   1. THE MOST RECENT ATTEMPT FAILED (`last_attempt_error` is `Some`) - an
///      alarm naming when it failed, the one-line reason, and when the last
///      success was (or that there has never been one).
///   2. NOTHING HAS BEEN WRITTEN TO THE STORE SINCE THE LAST SUCCESS (our
///      current local tip is no further than `covered_seq`) - fresh, no
///      matter how many hours old, because nothing is waiting to be lost.
///   3. CHANGES ARE WAITING and the last success is still within
///      `SHIP_STALE_CEILING_HOURS` - fresh, the same line this has always
///      printed for a healthy hourly cadence.
///   4. CHANGES ARE WAITING and the last success is OLDER than the ceiling -
///      never worded as a failure, because it may not be one: the hourly
///      task simply may not have had a chance to run (the machine could be
///      asleep, not broken). Says how much is waiting, how long ago the
///      last ship was, and that the hourly ship has not run since, so the
///      owner can tell a sleeping PC from a broken task.
///
/// A SIDECAR WRITTEN BEFORE THIS SPLIT EXISTED (`last_attempt_unix` is
/// `None`) falls back to exactly the two-shape (fresh/STALE) text this line
/// always printed - old data cannot support the newer distinction, so this
/// does not try to guess one. The same fallback covers the rare case where
/// the newer fields ARE present but the local store cannot be opened to
/// compare against `covered_seq`: best effort, never a hard failure.
///
/// `None`, ON PURPOSE, WHEN THIS MACHINE HAS NEVER SHIPPED. Shipping is a
/// per-machine role - only the one machine with the hourly task cares, and
/// most machines a report runs on (a laptop, the NAS receiver itself, a
/// cloud sandbox) were never meant to ship anywhere. A permanent "ship: not
/// configured" line on every one of them would be exactly the alarm that
/// cries wolf `gate_verdict`'s own doc comment already refuses to become
/// elsewhere - so this line simply does not exist until the first ship
/// attempt writes the sidecar that makes it meaningful.
pub fn ship_line(db: &Path) -> Option<String> {
    let state = crate::ship_state::read(db)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let age_hours = now.saturating_sub(state.completed_unix) / 3600;
    let stale_text = || {
        format!(
            "ship: last succeeded {age_hours}h ago - STALE (ceiling {SHIP_STALE_CEILING_HOURS}h): the \
             hourly ship may be stuck or failing silently; check it by hand"
        )
    };
    let fresh_text = || format!("ship: last succeeded {age_hours}h ago - fresh");

    // Old sidecar, written before attempts were tracked separately from
    // successes: keep printing exactly what this line always printed.
    let Some(last_attempt_unix) = state.last_attempt_unix else {
        return Some(if age_hours >= SHIP_STALE_CEILING_HOURS { stale_text() } else { fresh_text() });
    };

    if let Some(reason) = &state.last_attempt_error {
        let attempt_age = now.saturating_sub(last_attempt_unix) / 3600;
        return Some(if state.completed_unix == 0 {
            format!("ship: last attempt FAILED {attempt_age}h ago: {reason} - no successful ship yet")
        } else {
            format!("ship: last attempt FAILED {attempt_age}h ago: {reason} - last succeeded {age_hours}h ago")
        });
    }

    // The last attempt succeeded. Compare what it covered to our current
    // local tip to tell "nothing waiting" from "changes waiting" - best
    // effort: a store that cannot be opened here falls back to the plain
    // age, the same text this line printed before it could compare at all.
    let waiting = state.covered_seq.and_then(|covered| {
        let store = EventStore::open_existing(db).ok()?;
        let (local_seq, _) = store.contiguous_tip().ok()?;
        Some(local_seq.saturating_sub(covered).max(0))
    });

    // A copy that does not answer explains a silent ship better than the
    // Task Scheduler hint below, so say that instead (never both).
    let stale_without_attempt = waiting.is_some_and(|n| n > 0) && age_hours >= SHIP_STALE_CEILING_HOURS;
    if stale_without_attempt || (waiting.is_none() && age_hours >= SHIP_STALE_CEILING_HOURS) {
        if let Some(host) = serve::replica_reach::down_host(db, serve::replica_reach::REACH_LIMIT) {
            return Some(format!("ship: last succeeded {age_hours}h ago and the copy on {host} does not answer - see the PROBLEM line at the top"));
        }
    }

    Some(match waiting {
        Some(0) => format!("ship: last succeeded {age_hours}h ago - fresh, nothing new has been written since"),
        Some(n) if age_hours >= SHIP_STALE_CEILING_HOURS => format!(
            "ship: {n} change(s) not yet on the replica - last succeeded {age_hours}h ago and no attempt has \
             been recorded since, so the hourly ship has not run since, or it started and died before it \
             could record anything. Check the task's Last Run Result in Task Scheduler (a machine that was \
             asleep looks the same); a program that was removed or quarantined is named by the line above, \
             and a script that records its failures (thor2/deploy/ship-hourly.example.ps1) shows the error here"
        ),
        Some(_) => fresh_text(),
        None if age_hours >= SHIP_STALE_CEILING_HOURS => stale_text(),
        None => fresh_text(),
    })
}

/// The third shape of a silent ship: a scheduled task calls the ship but this
/// store has never recorded an attempt. Either the task never ran, or its
/// script died before it could record (the quarantine did exactly
/// that). `None` when a sidecar exists or no task names the ship.
pub fn ship_never_recorded_line(db: &Path, task_called: &[std::path::PathBuf]) -> Option<String> {
    if crate::ship_state::read(db).is_some() {
        return None;
    }
    let ship = task_called.iter().find(|p| {
        let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        name == "sync" || name.contains("ship")
    })?;
    Some(format!(
        "ship: a scheduled task calls {} but nothing has ever been recorded for it - the task has never run, or its script stops before it can record a failure. Check the task's Last Run Result in Task Scheduler; the example script thor2/deploy/ship-hourly.example.ps1 records every failure, including a missing program",
        ship.display()
    ))
}

/// Whether a program a scheduled task calls belongs to THIS memory: it lies in the memory's
/// folder or in THOR's program folder, or it is a script that names the memory's folder.
/// Both folders come in comparison form (lower case, forward slashes).
pub fn task_is_this_memorys(program: &Path, store_folder: &str, programs_folder: &str) -> bool {
    let spelled = program.display().to_string().replace('\\', "/").to_lowercase();
    let under = |dir: &str| !dir.is_empty() && spelled.starts_with(&format!("{dir}/"));
    under(store_folder)
        || under(programs_folder)
        || (!store_folder.is_empty()
            && std::fs::read_to_string(program).is_ok_and(|text| text.replace('\\', "/").to_lowercase().contains(store_folder)))
}
