use super::*;

/// What has quietly rotted since the last time anyone looked: anchors that
/// resolve to nothing, and proofs that now come out false.
///
/// WHY THIS LINE EXISTS. A memory decays between writes, not during them.
/// The write gate can refuse a bad declaration and the neighbourhood toll
/// can refuse a write next to rot, but neither ever fires while a file is
/// simply moved or deleted by ordinary work. On that had left
/// 128 anchors in four projects pointing at nothing: those facts fired
/// NOWHERE, and no surface said so. Repairing them took a full sweep. The
/// point of counting it here is that the next hundred announce themselves
/// instead of waiting for someone to go looking.
///
/// Needs `--checkouts`, for the same reason `orphan_projects_line` does: an
/// anchor is relative to a project's own working copy, and this refuses to
/// guess where that is.
/// One rotted item, NAMED.
///
/// Why: reported by an agent after it went
/// looking. This check knew exactly which item was broken - it holds the id
/// in its own loop - and returned a number. The line then said "run doctor to
/// see them", and doctor said "8". Nothing anywhere could turn that 8 into a
/// list: not `audit` (counts), not `anchorprobe` (wants the file you are
/// trying to find), not the MCP tools (they work per id, and the id is what
/// you do not have). The only route left was reading the SQLite store by
/// hand, around the whole tool. A number that names a problem and hides the
/// subject is not a report, it is a rumour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rot {
    pub id: String,
    pub project: String,
    /// The anchor that points at nothing, or the proof that came out false.
    pub what: String,
}

/// The result of trying to check decay: either it could not be checked at
/// all (and why), or it was, and every rotted item is named. The one place
/// that computes decay - shared by `decay_line` (prose, every project under
/// `checkouts`) and `gate_verdict` (pass/fail, optionally narrowed to one
/// project).
pub(crate) enum DecayCheck {
    StoreUnreadable,
    NoCheckouts,
    Counted { dead: Vec<Rot>, failing: Vec<Rot>, judged: usize },
}

/// How many rotted items the decay line names before it stops. Enough that a
/// normal repair session needs no second surface, small enough that a sweep
/// of 128 does not bury every other line in the report - and whatever it
/// holds back, it says so out loud rather than reading as the whole list.
pub(crate) const NAMES_AT_MOST: usize = 20;

/// How many to name: the readable default, or every one of them when the
/// caller asked for the whole list (`doctor --full`) - a cleanup needs all of
/// them, and reading the store by hand to get them is the detour this report
/// exists to remove.
pub(crate) fn name_cap(full: bool) -> usize {
    if full { usize::MAX } else { NAMES_AT_MOST }
}

/// The reason `id`'s dispute was written with, in words for a doctor line:
/// the writer's own `because`, or "no reason recorded" for every dispute from
/// before one was required.
pub(crate) fn dispute_reason_in_words(store: &EventStore, id: &str) -> String {
    match model::store::current_dispute_reason(store, id) {
        Some(reason) => reason.split_whitespace().collect::<Vec<_>>().join(" "),
        None => "no reason recorded".to_string(),
    }
}

/// The rotted items as text, one per line, indented under their own line.
pub(crate) fn name_rot(label: &str, rot: &[Rot], full: bool) -> Vec<String> {
    let cap = name_cap(full);
    let mut out = Vec::new();
    for r in rot.iter().take(cap) {
        out.push(format!("  {label}: {} [{}] {}", r.id, r.project, r.what));
    }
    if rot.len() > cap {
        out.push(format!("  {label}: and {} more, not named here (use --full)", rot.len() - cap));
    }
    out
}

/// The `seq` of the earliest event on record for `id` - the closest thing to
/// an age this store can answer, since no event carries a wall-clock
/// timestamp of its own (`thor_core::event_store::Event`'s own fields).
/// `get_events_by_entity` orders its rows `ORDER BY seq`, oldest first (the
/// same fact `model::served::last_trigger`'s own doc comment already relies
/// on), so the first row back is the item's own declaration - the point this
/// function exists to find, without adding a timestamp column nothing else
/// in this store has ever needed.
///
/// Fails open to `i64::MAX` on anything that goes wrong (a broken log, an id
/// with no events on record) - the same fail-open reasoning `model::served::
/// served_count` already gives for the identical query: the only thing this
/// number ever feeds is the ORDER of an advisory list, never a refusal, and
/// sorting a lookup failure to the very end is safer than guessing it is the
/// oldest thing in the store.
pub(crate) fn first_seq(store: &EventStore, id: &str) -> i64 {
    store.get_events_by_entity(id).ok().and_then(|events| events.first().map(|e| e.seq)).unwrap_or(i64::MAX)
}

/// For every live, fireable item whose project resolves to a checkout under
/// `checkouts`, does its anchor exist and does its proof still hold.
///
/// `project_filter`, when given, skips every item whose project does not
/// match it - this is what lets the gate narrow decay to one repository's
/// own items, so that repository cannot be failed by another checkout's rot
/// under the same `--checkouts` directory. `decay_line` always passes
/// `None`, so its own output is unchanged by this function existing:
/// every project's rot, exactly as before this was split out.
pub(crate) fn decay_check(db: &Path, checkouts: Option<&Path>, project_filter: Option<&str>) -> DecayCheck {
    let Ok(store) = EventStore::open_existing(db) else {
        return DecayCheck::StoreUnreadable;
    };
    let Some(root) = checkouts else {
        return DecayCheck::NoCheckouts;
    };

    let roots = checkout_roots(&store, root);
    // A project can have two folders that both resolve to it (an outer folder
    // with the marker, and a repository nested inside it that is the
    // registered working copy), and a session stands in either. An anchor or
    // a proof that holds in the folder the scan found is not decay, even when
    // the registered working copy is the other one (two
    // anchors written relative to the outer folder fire from it, and read as
    // dead against the nested repository alone).
    let scanned = scanned_roots(root);

    let items = serve::live::live_items(&store);
    let (mut dead, mut failing, mut judged) = (Vec::new(), Vec::new(), 0usize);
    for li in items.iter().filter(|li| li.item.kind.can_fire()) {
        let Some(project) = li.item.project.as_deref() else { continue };
        if let Some(only) = project_filter {
            if only != project {
                continue;
            }
        }
        let Some(base) = roots.get(project) else { continue };
        // An anchor on something DELIBERATELY absent is not decay. A rule
        // guarding a gitignored secrets file is anchored there exactly so it
        // fires the moment that file appears; counting it as rot is what got
        // six of them swept into the archive.
        if li.item.tags.iter().any(|t| t == model::store::DELIBERATE_ANCHOR_TAG) {
            continue;
        }
        judged += 1;
        for binding in &li.item.bindings {
            // Path AND Dir. A fact anchored to a directory that no longer
            // exists fires exactly as nowhere as one anchored to a deleted
            // file, and this loop counted only the first kind: reported by a
            // session that had a dead Dir anchor in front of it
            // while this line said zero. `proof_line`'s location arm above
            // already treats the two kinds as one thing; this is the same
            // pair, and leaving Dir out here made "no decay" mean "no decay
            // among the anchors I happen to look at".
            if let model::item::Binding::Target {
                kind: model::item::TargetKind::Path | model::item::TargetKind::Dir,
                value,
            } = binding
            {
                // An absolute path is somewhere else on this machine, not in
                // the checkout, so it is not this line's business.
                if value.contains(':') || value.starts_with('/') || value.starts_with("\\\\") {
                    continue;
                }
                let relative = value.replace('\\', "/");
                let alive_in_the_scanned_folder = scanned.get(project).is_some_and(|alt| alt.join(&relative).exists());
                if !base.join(&relative).exists() && !alive_in_the_scanned_folder {
                    dead.push(Rot {
                        id: li.id.clone(),
                        project: project.to_string(),
                        what: value.clone(),
                    });
                }
            }
        }
        if let Some(check) = li.item.check.as_ref() {
            let fails_in_the_scanned_folder = scanned
                .get(project)
                .is_none_or(|alt| alt == base || model::check::run(check, alt) == model::check::Outcome::Fails);
            if model::check::run(check, base) == model::check::Outcome::Fails && fails_in_the_scanned_folder {
                failing.push(Rot {
                    id: li.id.clone(),
                    project: project.to_string(),
                    // The check's own Debug form. Deliberately not a hand-written
                    // sentence per kind: a description that has to be kept in
                    // step with the enum is a description that goes stale, and
                    // this one only has to say enough to find the thing.
                    what: format!("{check:?}"),
                });
            }
        }
    }
    DecayCheck::Counted { dead, failing, judged }
}

pub fn decay_line(db: &Path, checkouts: Option<&Path>, full: bool) -> String {
    match decay_check(db, checkouts, None) {
        DecayCheck::StoreUnreadable => "decay: store unreadable, not checked".to_string(),
        DecayCheck::NoCheckouts => {
            "decay: pass --checkouts <dir> to check anchors and proofs against real working copies".to_string()
        }
        DecayCheck::Counted { judged: 0, .. } => {
            "decay: no project under --checkouts answers to any item's key, nothing checked".to_string()
        }
        // Both live arms say WHOSE rot this is. The session-start notice
        // counts the repository you are standing in and this counts every
        // project under --checkouts, so the two numbers legitimately differ -
        // and neither line said which it was, which read as
        // the tool contradicting itself.
        DecayCheck::Counted { dead, failing, judged } if dead.is_empty() && failing.is_empty() => {
            format!("decay: none - across every project under --checkouts, every anchor of {judged} project-scoped item(s) resolves and every proof holds")
        }
        DecayCheck::Counted { dead, failing, judged } => {
            let mut out = vec![format!(
                "decay: {} anchor(s) point at nothing (those facts fire NOWHERE) and {} proof(s) now come out FALSE, across {judged} project-scoped item(s) in every project under --checkouts - each one named below; repair with revise (the file moved) or retract (the fact went with it)",
                dead.len(),
                failing.len()
            )];
            out.extend(name_rot("dead anchor", &dead, full));
            out.extend(name_rot("false proof", &failing, full));
            out.join("\n")
        }
    }
}
