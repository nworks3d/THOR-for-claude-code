use super::*;

/// The lines doctor and `serve sweep` show: silent when no rule has a route it
/// does not reach.
pub fn lines(gaps: &[RouteGap]) -> Vec<String> {
    lines_listing(gaps, MAX_RULES_LISTED)
}

/// [`lines`] naming at most `listed` rules (`serve sweep` names them all).
pub fn lines_listing(gaps: &[RouteGap], listed: usize) -> Vec<String> {
    let mut out = Vec::new();
    for gap in gaps.iter().take(listed) {
        let what = if gap.bound_to.is_empty() { gap.host.clone() } else { gap.bound_to.clone() };
        let covered = match gap.reach {
            Reach::Now => "Nothing to do unless the rule should also refuse (a refusing check needs a real binding), and then:",
            _ => "If that route is meant to be covered:",
        };
        out.push(format!(
            "route probe: rule '{}' is bound to {}, and {} real call(s) of the last {} days run a script with that host or tool name in it, or write it into a script, without reaching the rule (example: {}). {}. {} {}",
            gap.rule,
            what,
            gap.calls,
            crate::corpus::KEEP_DAYS,
            gap.example,
            gap.reach.words(),
            covered,
            gap.revise
        ));
    }
    if gaps.len() > listed {
        out.push(format!("route probe: and {} more rule(s), not listed here (run serve sweep)", gaps.len() - listed));
    }
    out
}

/// A search for any of `words`, which are searched as plain text, in a line
/// that is lowercased first (`LowerSearch::is_match`). A plain literal
/// alternation is what the regex crate runs with its fast literal search; the
/// case-insensitive form of it ran in the slow engine and took minutes over the
/// whole record.
pub(crate) struct LowerSearch(regex::Regex);

impl LowerSearch {
    pub(crate) fn is_match(&self, line: &str) -> bool {
        if line.is_ascii() {
            self.0.is_match(&line.to_ascii_lowercase())
        } else {
            self.0.is_match(&line.to_lowercase())
        }
    }
}

pub(crate) fn any_of(words: &[String]) -> LowerSearch {
    let escaped: Vec<String> = words.iter().map(|w| regex::escape(&w.to_lowercase())).collect();
    LowerSearch(regex::Regex::new(&escaped.join("|")).expect("escaped words make a valid pattern"))
}

/// How many calls the probe keeps in memory at most (the newest).
pub(crate) const CALLS_KEPT: usize = 200_000;

/// The probe over the record beside `db`, within `budget` for the whole of it
/// (reading the record and probing): what doctor and `serve sweep` call. When
/// the time ran out first, or more calls matched than are kept, a last line
/// says so.
///
/// Only a call that names a host, or that runs a file which does, can be a
/// route, so only those lines of the record are parsed: one cheap pass for
/// the calls that name a host, and a second for the calls that name a file
/// the first pass saw written with a host in it.
pub fn lines_for(db: &Path, store: &EventStore, now: i64, budget: Duration, in_sweep: bool) -> Vec<String> {
    let deadline = Instant::now() + budget;
    let rules = match rules_of(store) {
        Ok(rules) => rules,
        Err(error) => return vec![format!("route probe: the route check could not be done, the memory could not be read ({error:#})")],
    };
    let needles = needles_of(&rules);
    if needles.is_empty() {
        return Vec::new();
    }
    let names_a_host = any_of(&needles);
    let (mut calls, _, mut cut, mut ran_out) = corpus::select_calls_until(db, now, CALLS_KEPT, &|line| names_a_host.is_match(line), Some(deadline));
    let mut hot_names: Vec<String> = Vec::new();
    for row in calls.iter().filter(|r| is_writer(&r.tool)) {
        let name = row.input.get("file_path").and_then(|p| p.as_str()).map(file_name_of).unwrap_or_default();
        if !name.is_empty() && !hot_names.contains(&name) {
            hot_names.push(name);
        }
    }
    // The second pass: the shell calls that name a file written with a host,
    // and every shell call that runs a script at all (the script is read from
    // the disk, and may hold a host the record never saw written).
    let runs_a_script = any_of(&SCRIPT_EXTENSIONS.iter().map(|e| e.to_string()).collect::<Vec<_>>());
    let names_a_file = (!hot_names.is_empty()).then(|| any_of(&hot_names));
    let (more, _, more_cut, more_ran_out) = if ran_out.is_some() {
        (Vec::new(), 0, false, None)
    } else {
        corpus::select_calls_until(
            db,
            now,
            CALLS_KEPT,
            &|line| names_a_file.as_ref().is_some_and(|re| re.is_match(line)) || runs_a_script.is_match(line),
            Some(deadline),
        )
    };
    cut |= more_cut;
    ran_out = ran_out.or(more_ran_out);
    let known: std::collections::HashSet<String> = calls.iter().map(|r| r.id.clone()).collect();
    calls.extend(more.into_iter().filter(|r| is_shell(&r.tool) && !known.contains(&r.id)));
    calls.sort_by_key(|r| r.t);
    let disk = disk_scripts(&calls, &needles, Some(deadline));
    let (gaps, stopped_at) = match probe_with(store, &calls, Some(deadline), &disk) {
        Ok(probed) => probed,
        Err(error) => return vec![format!("route probe: the route check could not be done, the memory could not be read ({error:#})")],
    };
    let mut out = lines_listing(&gaps, if in_sweep { usize::MAX } else { MAX_RULES_LISTED });
    if let Some(stop) = ran_out {
        out.push(format!(
            "route probe: the route check ran out of time after {} of about {} calls, so the list may be incomplete{}",
            stop.calls_seen,
            stop.calls_in_all(),
            if in_sweep { "" } else { " (run serve sweep for a longer look)" }
        ));
    } else if stopped_at.is_some() {
        out.push(format!(
            "route probe: stopped after {} second(s) before every real call of the last {} days was checked, so the list may be incomplete{}",
            budget.as_secs(),
            crate::corpus::KEEP_DAYS,
            if in_sweep { "" } else { " (run serve sweep for a longer look)" }
        ));
    } else if cut {
        out.push(format!(
            "route probe: more than {CALLS_KEPT} real calls of the last {} days name a host or a script, so only the newest were checked and the list may be incomplete",
            crate::corpus::KEEP_DAYS
        ));
    }
    out
}
