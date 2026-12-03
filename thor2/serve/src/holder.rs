//! ONE HOLDER PER PROJECT.
//!
//! Two sessions in the same repository must not both owe judgement at once: both held for the
//! same judgement debt and evaluation do the same work, one voiding the other's evaluation, the
//! other judging items the first just judged.
//!
//! One evaluation runs per project. The same rule covers every Stop hold that is DEBT about the
//! project rather than about the session's own writes: the judgement debt ("N item(s) have fired
//! repeatedly"), the rule upkeep (teeth) question and the evaluation ask. Per project, the
//! HOLDER is:
//!
//! 1. the session that runs the project's open evaluation (the one-evaluation-per-project rule,
//!    read from the log), else
//! 2. the session currently held for the project's debt - a lease in a small
//!    sidecar beside the store, written when a Stop holds a session for the
//!    project's debt and released at a Stop of that session that holds it for
//!    nothing, else
//! 3. the first session asked: it takes the lease.
//!
//! Another session working in the same project is not held for any of those
//! while the holder showed activity on the log in the last
//! `model::store::EVALUATION_IDLE_MINUTES` (`usefulness::session_idle_minutes`,
//! the log's own record, never a file time); it gets one non-blocking line per
//! turn naming the holder. Once the holder has been quiet longer, the next
//! session asked takes the lease over. Nothing is voided: a verdict is global
//! per item anyway, so whoever gives it settles it for everyone.
//!
//! What stays per session: every hold about the session's OWN doing - a fact
//! it stored onto a full place, an unattested write of its own, setup, an
//! owner decision to capture, the Response Guard. Those are never the
//! holder's to answer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use thor_core::event_store::EventStore;

/// The sidecar beside the store that keeps one lease per project.
pub const HOLDERS_FILE: &str = "debt-holders.json";

/// One project's lease: the session held for its debt, since when, and when
/// it was last held.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Lease {
    pub session: String,
    pub since_unix: i64,
    pub held_unix: i64,
}

/// Who holds a project's debt, as one session about to be held sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// This session holds it (or nobody else does): it may be held.
    Me,
    /// Another session holds it and was active within the idle window: this
    /// session is not held for the project's debt.
    Other {
        session: String,
        /// Minutes since that session's last activity on the log.
        idle_minutes: i64,
        /// Why it is the holder, in words: "runs the project's evaluation" or
        /// "is held for the project's debt".
        why: &'static str,
    },
}

fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, HOLDERS_FILE)
}

/// Every lease on file, by project. An unreadable sidecar reads as none: the next ask then
/// takes the lease (`claim` sets a damaged file aside first, `store_dir::read_json_for_update`).
pub fn leases(db: &Path) -> BTreeMap<String, Lease> {
    std::fs::read_to_string(path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Who holds `project`'s debt for `session` at `now_unix` - see this
/// module's doc comment for the order.
pub fn holder_of(store: &EventStore, db: &Path, project: &str, session: &str, now_unix: i64) -> Holder {
    if model::store::open_evaluation_start_at(store, session, project, now_unix).is_some() {
        return Holder::Me;
    }
    if let Some((start, idle_minutes)) = crate::usefulness::evaluation_running_elsewhere(store, project, session, now_unix) {
        return Holder::Other { session: start.frozen.session, idle_minutes, why: "runs the project's evaluation" };
    }
    if let Some(lease) = leases(db).get(project).filter(|l| l.session != session) {
        let idle = crate::usefulness::session_idle_minutes(store, &lease.session, now_unix, model::store::EVALUATION_IDLE_MINUTES);
        if let Some(idle_minutes) = idle {
            return Holder::Other { session: lease.session.clone(), idle_minutes, why: "is held for the project's debt" };
        }
    }
    Holder::Me
}

/// `session` is held for `project`'s debt now: it holds the lease (taken over from a quiet holder
/// when need be). Read and rewritten under the file's lock, so two sessions doing this at the same
/// moment never lose an entry. Best effort, like every sidecar.
pub fn claim(db: &Path, project: &str, session: &str, now_unix: i64) {
    let _ = crate::store_dir::update_json(&path(db), |all: &mut BTreeMap<String, Lease>| {
        let since = all.get(project).filter(|l| l.session == session).map_or(now_unix, |l| l.since_unix);
        all.insert(project.to_string(), Lease { session: session.to_string(), since_unix: since, held_unix: now_unix });
    });
}

/// A Stop of `session` that held it for no project's debt: every lease it holds is released, so
/// the next session asked holds. Writes only when it held one.
pub fn release(db: &Path, session: &str) {
    if !leases(db).values().any(|lease| lease.session == session) {
        return;
    }
    let _ = crate::store_dir::update_json(&path(db), |all: &mut BTreeMap<String, Lease>| all.retain(|_, lease| lease.session != session));
}

/// The one non-blocking line a session that is not held gets, naming the
/// holder.
pub fn holder_line(project: &str, holder_session: &str, idle_minutes: i64, why: &str) -> String {
    format!(
        "[THOR] Session {holder_session} {why} of '{project}' ({idle_minutes} minute(s) since its last activity). One \
         session at a time answers a project's debt, so this session is not held for it. If that session stays quiet \
         for {} minutes, the next ask here takes it over.",
        model::store::EVALUATION_IDLE_MINUTES
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_is_claimed_kept_and_released() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        assert!(leases(&db).is_empty());
        claim(&db, "alpha", "s1", 100);
        claim(&db, "alpha", "s1", 200);
        let lease = leases(&db).get("alpha").cloned().unwrap();
        assert_eq!(lease, Lease { session: "s1".to_string(), since_unix: 100, held_unix: 200 });
        claim(&db, "beta", "s2", 300);
        release(&db, "s1");
        let all = leases(&db);
        assert!(!all.contains_key("alpha"));
        assert_eq!(all.get("beta").map(|l| l.session.as_str()), Some("s2"));
    }

    #[test]
    fn another_sessions_lease_holds_only_while_it_is_active() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        let now = crate::time::now_unix();
        // s1 was active a minute ago.
        crate::deliver::record_delivery(
            &mut store,
            "s1",
            "s1",
            crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
            &crate::time::iso8601_from_unix(now - 60),
            &["x".to_string()],
        );
        claim(&db, "alpha", "s1", now);
        assert!(matches!(holder_of(&store, &db, "alpha", "s2", now), Holder::Other { ref session, .. } if session == "s1"));
        assert_eq!(holder_of(&store, &db, "alpha", "s1", now), Holder::Me, "the holder itself is never kept out");
        assert_eq!(holder_of(&store, &db, "beta", "s2", now), Holder::Me, "a lease is per project");
        // Past the idle window s1 has been quiet too long to hold the project.
        let later = now + (model::store::EVALUATION_IDLE_MINUTES + 5) * 60;
        assert_eq!(holder_of(&store, &db, "alpha", "s2", later), Holder::Me);
    }

    /// A session active on the log `minutes_ago` minutes before `now`.
    fn active(store: &mut EventStore, session: &str, now: i64, minutes_ago: i64) {
        crate::deliver::record_delivery(
            store,
            session,
            session,
            crate::usefulness::ASSISTANT_DELIVERY_ACTOR,
            &crate::time::iso8601_from_unix(now - minutes_ago * 60),
            &["x".to_string()],
        );
    }

    #[test]
    fn the_session_that_runs_the_open_evaluation_is_the_holder_whatever_a_lease_says() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        let now = crate::time::now_unix();
        crate::attest::fixture::quiet_start_at(&mut store, "s1", "alpha", now - 600);
        active(&mut store, "s2", now, 1);
        claim(&db, "alpha", "s2", now);
        assert_eq!(holder_of(&store, &db, "alpha", "s1", now), Holder::Me, "its own open evaluation beats another session's lease");
    }

    #[test]
    fn another_sessions_open_evaluation_holds_while_that_session_is_active_and_not_after() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        let now = crate::time::now_unix();
        crate::attest::fixture::quiet_start_at(&mut store, "s1", "alpha", now - 600);
        active(&mut store, "s1", now, 2);
        match holder_of(&store, &db, "alpha", "s2", now) {
            Holder::Other { session, idle_minutes, why } => {
                assert_eq!((session.as_str(), why), ("s1", "runs the project's evaluation"));
                assert!((1..=3).contains(&idle_minutes), "{idle_minutes}");
            }
            Holder::Me => panic!("an active evaluation holds the project"),
        }
        assert_eq!(holder_of(&store, &db, "beta", "s2", now), Holder::Me, "another project is not held");
        let much_later = now + (model::store::EVALUATION_IDLE_MINUTES + 5) * 60;
        assert_eq!(holder_of(&store, &db, "alpha", "s2", much_later), Holder::Me, "a quiet holder is taken over");
    }

    #[test]
    fn the_holder_line_names_the_holder_the_reason_and_the_takeover_time() {
        let line = holder_line("alpha", "s1", 7, "runs the project's evaluation");
        for part in ["Session s1 runs the project's evaluation of 'alpha'", "7 minute(s)", "not held for it"] {
            assert!(line.contains(part), "missing {part:?} in {line}");
        }
        assert!(line.contains(&format!("quiet for {} minutes", model::store::EVALUATION_IDLE_MINUTES)), "{line}");
    }
}
