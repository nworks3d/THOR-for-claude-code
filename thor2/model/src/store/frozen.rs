use super::*;

// ------------------------------------------ the evaluation start record
//
// An evaluation starts IN THE LOG: one `fact_created` by THOR's own
// `eval-machine`, entity `evaluation-start-<project slug>-<N>`, session S,
// whose body is a canonical Report (the project, the tag `evaluation-start`,
// the start note in words as its text) with a trailing `"frozen"` key spliced
// on the same way `because` is. `frozen` holds the lists the report is held
// to - the judgement list, the teeth batch, the A4 list and the open points -
// fixed at log position N, so nothing that fires or is written afterwards can
// grow them. The id is reserved for `eval-machine` at the fence
// (`reserved_id_owner`), so no other writer can plant or change one.
//
// TWO WRITES. The start record is written FIRST, with the judgement
// list and the open points and NO batch: THOR's machine pass over the
// project's old rules runs after it, under a time box, and its result is
// written as ONE `fact_revised` by `eval-machine` on the same record, adding
// `frozen.batch`, `frozen.a4_list` and `frozen.machine`
// (`record_evaluation_batch`). A start record with no batch is the marker of
// a pass that has not finished - a hook killed in between - and the filing
// gate refuses until it is there.
//
// It replaces the hook's handover sidecar (`evaluation-sessions.json`): any
// local process could write that file, and an evaluation whose start and
// list lived there could be shrunk or moved by editing it.

/// The id prefix of every evaluation start record.
pub const EVALUATION_START_PREFIX: &str = "evaluation-start-";

/// The tag every evaluation start record carries.
pub const EVALUATION_START_TAG: &str = "evaluation-start";

/// The actor that writes evaluation start records (a reserved name).
pub const EVAL_MACHINE_ACTOR: &str = "eval-machine";

/// How long an evaluation that never filed its report stays open. After this
/// a new start signal opens a fresh one: an evaluation abandoned yesterday
/// must not fix today's list.
pub const EVALUATION_OPEN_HOURS: i64 = 16;

/// How many rules whose check bites and whose text only fails to name the
/// literal (A4) one evaluation hands to the agent, beside its batch (K23,
/// Q24).
pub const EVALUATION_A4_LIST: usize = 16;

/// How many disputes one evaluation hands to the agent to verify: the batch's
/// own cap (`EVALUATION_TEETH_BATCH`) - one real look at one rule's file per
/// item, which is what a dispute asks for. The rest wait for the next one.
pub const EVALUATION_DISPUTE_LIST: usize = EVALUATION_TEETH_BATCH;

/// A blocker as the start record keeps it (`Blocker`, in a serde shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineBlocker {
    /// `Blocker::code`.
    pub code: String,
    /// `Blocker::subject`: the project, or the file.
    pub subject: String,
}

impl MachineBlocker {
    pub fn of(blocker: &Blocker) -> Self {
        MachineBlocker { code: blocker.code().to_string(), subject: blocker.subject().to_string() }
    }

    pub fn to_blocker(&self) -> Blocker {
        if self.code == "working-tree-differs" {
            Blocker::WorkingTreeDiffers { path: self.subject.clone() }
        } else if self.code == "anchor-full" {
            Blocker::AnchorFull { path: self.subject.clone() }
        } else {
            Blocker::NoWorkingCopy { project: self.subject.clone() }
        }
    }
}

/// What THOR's machine pass did with one old rule at an evaluation start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineOutcome {
    /// Its check bites: written on the rule track by `teeth-eval`.
    Rule,
    /// No tooth holds: written as a note by `teeth-eval`.
    Note,
    /// A note's pending check now holds and bites: hung by `teeth-eval`.
    PendingHung,
    /// A note's pending check is still not a working tooth: nothing written.
    PendingKept,
    /// Held by a machine blocker: THOR's open point for its subject holds it.
    Blocked,
    /// The agent has to act: on the frozen batch, or waiting for a later one.
    NeedsAgent,
    /// The check bites and only the naming is missing (A4): on the A4 list,
    /// or waiting for a later one.
    A4Only,
    /// Tried again and still the same rule: nothing written.
    Unchanged,
}

/// One old rule as the machine pass left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineItem {
    pub id: String,
    pub outcome: MachineOutcome,
    /// Why, in words: the verdict's first line, the because of a note, the
    /// fix the agent has to make, or the blocker.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The exact call the agent runs for it, when it needs the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// The blocker holding it, when it is blocked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocker: Option<MachineBlocker>,
    /// The seq of the `fact_revised` `teeth-eval` wrote for it, when it
    /// wrote one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
}

/// One of THOR's own open points as the machine pass left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachinePoint {
    pub id: String,
    pub blocker: MachineBlocker,
    /// The rules it holds (the ones this pass found blocked by it).
    #[serde(default)]
    pub rules: Vec<String>,
    /// Every VALID evaluation that filed while this subject was held by an
    /// open point, as the validator recorded them up to this start. Not empty:
    /// the point is in the OWNER QUEUE - the owner decides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_by: Vec<Carrier>,
}

/// What THOR's machine pass decided at an evaluation start
/// (`Frozen::machine`): the seven totals, every item's outcome, and the open
/// points it wrote or closed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachinePass {
    /// Rules whose check bites, written on the rule track.
    #[serde(default)]
    pub bites: usize,
    /// Rules with no working tooth, written as notes.
    #[serde(default)]
    pub notes: usize,
    /// Notes whose pending check now bites, hung.
    #[serde(default)]
    pub pending_hung: usize,
    /// Rules held by a machine blocker.
    #[serde(default)]
    pub blocked: usize,
    /// Rules that need the agent for anything but the A4 naming - the batch
    /// holds the first `EVALUATION_TEETH_BATCH` of them.
    #[serde(default)]
    pub needs_agent: usize,
    /// Rules whose check bites and whose text only fails to name the literal
    /// - the A4 list holds the first `EVALUATION_A4_LIST` of them.
    #[serde(default)]
    pub a4_only: usize,
    /// How many of the rules the pass tried (`items`) belong to no project.
    /// They apply to every project, so each evaluation tries them, and the
    /// start note counts them apart from the project's own rules. 0 for a
    /// record written before this field existed.
    #[serde(default)]
    pub projectless: usize,
    /// Rules the pass did not reach inside its time box. Not owed in this
    /// evaluation; the next start begins with them.
    #[serde(default)]
    pub not_reached: usize,
    /// Every item's outcome, in the order the pass tried them.
    #[serde(default)]
    pub items: Vec<MachineItem>,
    /// The ids the pass did not reach, in the order it would have tried them.
    #[serde(default)]
    pub not_reached_ids: Vec<String>,
    /// THOR's open points live after the pass.
    #[serde(default)]
    pub points: Vec<MachinePoint>,
    /// THOR's open points the pass closed, each with its derived reason.
    #[serde(default)]
    pub points_closed: Vec<(String, String)>,
    /// How long the pass had, in seconds (its time box).
    #[serde(default)]
    pub box_secs: u64,
    /// The disputes the agent is to verify in this evaluation: every
    /// unanswered dispute written since the project's previous report (or left
    /// over from the previous list), at most `EVALUATION_DISPUTE_LIST`.
    #[serde(default)]
    pub disputes: Vec<DisputeItem>,
    /// The ids of the disputes that did not fit; the next start lists them first.
    #[serde(default)]
    pub disputes_later_ids: Vec<String>,
    /// THOR's health and the refusal outcomes known at the start, shown in the
    /// start note so the agent can act before it files (`signals_so_far`).
    /// `None` for a record written before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signals: Option<SignalsSoFar>,
}

impl MachinePass {
    /// Rules tried again and left as they were: `Unchanged` (still the same
    /// rule) and `PendingKept` (the pending check still cannot be tried).
    /// Neither has a counter field of its own, and a sentence that lists the
    /// others without these sums to less than the number tried.
    pub fn left_as_they_were(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.outcome, MachineOutcome::Unchanged | MachineOutcome::PendingKept)).count()
    }
}

pub(super) fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The lists an evaluation start froze, spliced into the start record's body
/// as the trailing key `"frozen"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frozen {
    /// The Claude Code session that runs the evaluation.
    pub session: String,
    pub project: String,
    /// N: the highest log seq that existed when the evaluation started.
    pub started_seq: i64,
    /// What started it: "stop-ask", "command" or "skill".
    pub started_by: String,
    /// When it started (unix seconds). The log itself records no time, and
    /// both the open window (`EVALUATION_OPEN_HOURS`) and the "started
    /// <date>" a reader is shown need one.
    pub started_unix: i64,
    /// Creation seq of the project's newest evaluation report at the start
    /// (0 for none): where the machine pass counted "fired since" from.
    pub prev_report_seq: i64,
    /// The judgement list (`evaluation_judgement_list`).
    pub judgement: Vec<String>,
    /// How many more notes could have been on the judgement list but did not fit
    /// under its cap (`judgement_list_cap`): they stay owed and the next
    /// evaluation asks for them. Zero for a record written before this field
    /// existed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub judgement_later: usize,
    /// The pinned notes to re-read (`evaluation_reread_list`): at most
    /// `EVALUATION_REREAD_LIST`, each settled by a useful mark or a rewrite of
    /// its text, never by an unpin. Empty for a record written before this
    /// field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reread: Vec<String>,
    /// The teeth batch: at most `EVALUATION_TEETH_BATCH` rule ids that need
    /// the agent. `None` until THOR's machine pass has finished and written
    /// the batch record - the marker of a pass still to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<Vec<String>>,
    /// How many rules that need the agent did not fit in the batch.
    #[serde(default)]
    pub batch_later: usize,
    /// The A4 list: at most `EVALUATION_A4_LIST` rule ids whose check bites
    /// and whose text only has to name the literal. Written with the batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a4_list: Option<Vec<String>>,
    /// The project's open points at the start, by id: THOR's own first, then
    /// the legacy ones.
    pub open_points: Vec<String>,
    /// What THOR's own machine pass decided at the start. Written with the
    /// batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachinePass>,
    /// Set when the evaluation was closed as VOID: an item on
    /// its frozen lists was changed outside an attested THOR call of it. A
    /// void evaluation is never open again and no report can be filed for
    /// it; the next start signal opens a fresh one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub void: Option<FrozenVoid>,
    /// Set when the evaluation was closed as SUPERSEDED: another
    /// session started the project's evaluation while this one's session had
    /// been idle for `EVALUATION_IDLE_MINUTES` or more. Never a void: the work
    /// it did stays on record, it is only no longer the one running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded: Option<FrozenSuperseded>,
    /// Where each item on the judgement list fired in the evaluating session
    /// before the start: how often, and its last few distinct
    /// triggers - so a verdict rests on the place, not a guess. Field case
    /// The start note said "`get` shows where it fired", `get`
    /// showed no trigger at all, and one session judged 205 items in four
    /// minutes without looking.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fired: BTreeMap<String, Firings>,
    /// The crowded places of the project at the start (`outranked_places`): at
    /// most `EVALUATION_OUTRANKED_LIST`, each settled by a real fold, move or
    /// retract of its occupants (`evaluation_outranked_owed`). Empty for a
    /// record written before this field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outranked: Vec<OutrankedPlace>,
    /// The id the evaluator is told to file its report under: the first free
    /// one on the day the evaluation started (`free_evaluation_report_id`).
    /// Empty for a record written before this field existed; every reader
    /// then names the plain `eval-<project>-<date>` id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub report_id: String,
    /// What the owner typed since the project's previous evaluation, frozen as
    /// a window and counts only (`SaidFrozen`): the owner's own words are never
    /// written to the log. `None` when the list was empty and every transcript
    /// could be read, and for a record written before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<SaidFrozen>,
}

/// The frozen part "what the owner said" of an evaluation start (`serve::said`
/// builds it). Only the window and the counts are kept; the messages are read
/// again from the session transcripts, inside the same window, by `serve said`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidFrozen {
    /// The window's lower end, in milliseconds since 1970: only messages typed
    /// AFTER it are on the list.
    pub since_ms: i64,
    /// The window's upper end, in milliseconds: messages typed at or before it.
    pub until_ms: i64,
    /// How many messages the window held (short and repeated ones left out).
    pub total: usize,
    /// How many of them `serve said` prints (the print is capped), oldest first.
    pub shown: usize,
    /// The time of the last message shown, in milliseconds; 0 when none.
    pub through_ms: i64,
    /// How many transcripts of the project could not be read.
    pub unreadable: usize,
    /// The exact command that prints the list.
    pub command: String,
}

impl SaidFrozen {
    /// How many messages wait for the next evaluation.
    pub fn waiting(&self) -> usize {
        self.total.saturating_sub(self.shown)
    }
}

/// How one item fired in one session (`Frozen::fired`, `session_firings`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firings {
    /// How many times it was served in the session.
    pub count: usize,
    /// Its last up to `FIRED_TRIGGERS` distinct triggers, newest first, each
    /// at most `FIRED_TRIGGER_CHARS` characters, the part around the item's
    /// own anchor when it names one.
    #[serde(default)]
    pub triggers: Vec<String>,
    /// For a trigger from a typed prompt, a short piece of that prompt read
    /// at render time from the real-call record (`excerpts[i]` belongs to
    /// `triggers[i]`). NEVER serialized: the owner's words are kept out of
    /// every log event, the start record included.
    #[serde(skip)]
    pub excerpts: Vec<Option<String>>,
    /// For an `elsewhere` item: the first 8 characters of the session each
    /// trigger was served in (`sessions[i]` belongs to `triggers[i]`), so a
    /// prompt place can be read back from that session's own record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
    /// True when the item did NOT fire in the evaluating session and is on the
    /// list because it fired in another session of the project since its last
    /// verdict (`other_session_firings`): `count` and `triggers` then read
    /// from those other sessions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elsewhere: bool,
    /// The date (`YYYY-MM-DD`, as the serving recorded it) of the newest
    /// firing read here. Only set for an `elsewhere` item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_date: Option<String>,
}

/// How many distinct triggers per item `session_firings` keeps.
pub const FIRED_TRIGGERS: usize = 3;

/// Above this many judgement items an evaluation keeps - and its start note
/// shows - one place per item instead of `FIRED_TRIGGERS`, so the record and
/// the note stay bounded; a list that long is mapped from the transcript
/// anyway (the routine says how), and `get` with `fired` shows more.
pub const FIRED_FULL_LIST_MAX: usize = 50;

/// The longest trigger `session_firings` keeps, in characters.
pub const FIRED_TRIGGER_CHARS: usize = 120;

/// What a firing with no command or file of its own is shown as (a prompt,
/// or a tool call the hook recorded no trigger for).
pub const FIRED_WITHOUT_TRIGGER: &str = "(a prompt or a tool call with no command or file)";

/// Whether a serving event records a place (a command, a file, a tool name or a
/// prompt): one with none cannot be judged by a session that did not see it.
pub fn served_with_a_place(event: &Event) -> bool {
    serde_json::from_str::<crate::served::ItemServed>(&event.body)
        .ok()
        .and_then(|b| b.trigger)
        .is_some_and(|t| !t.trim().is_empty())
}

/// `trigger` cut to `FIRED_TRIGGER_CHARS` characters: the part around the
/// first of `anchors` it names (slashes compared alike, case ignored), else
/// its start.
pub fn trigger_excerpt(trigger: &str, anchors: &[String]) -> String {
    trigger_excerpt_to(trigger, anchors, FIRED_TRIGGER_CHARS)
}

/// `trigger_excerpt` with the size given: the log records a longer excerpt
/// than an evaluation shows (`serve::deliver::TRIGGER_LIMIT`), so the trial of
/// a rule can read most real calls whole.
pub fn trigger_excerpt_to(trigger: &str, anchors: &[String], limit: usize) -> String {
    let chars: Vec<char> = trigger.chars().collect();
    if chars.len() <= limit {
        return trigger.to_string();
    }
    // An excerpt this function wrote itself at the time of the firing (its
    // "..." marks included) is already the right size: cut again it would
    // lose its own end.
    if chars.len() <= limit + 6 && (trigger.starts_with("...") || trigger.ends_with("...")) {
        return trigger.to_string();
    }
    let folded: String = trigger.chars().map(|c| if c == '\\' { '/' } else { c.to_ascii_lowercase() }).collect();
    let hit = anchors
        .iter()
        .map(|a| a.replace('\\', "/").to_ascii_lowercase())
        .filter(|a| !a.is_empty())
        .find_map(|a| folded.find(&a).map(|byte| (folded[..byte].chars().count(), a.chars().count())));
    let start = match hit {
        Some((at, len)) if at + len > limit => (at + len / 2).saturating_sub(limit / 2),
        _ => 0,
    };
    let start = start.min(chars.len() - limit);
    let cut: String = chars[start..start + limit].iter().collect();
    match (start > 0, start + limit < chars.len()) {
        (true, true) => format!("...{cut}..."),
        (true, false) => format!("...{cut}"),
        (false, true) => format!("{cut}..."),
        (false, false) => cut,
    }
}

/// How each of `ids` fired in `session` at or before log seq `until_seq`
/// (`Frozen::fired`): one read of the session's served events. An id that
/// never fired there is left out. Fails open to an empty map.
pub fn session_firings(store: &EventStore, session: &str, ids: &[String], until_seq: i64) -> BTreeMap<String, Firings> {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let Ok(events) = store.events_of_kinds_in_session(&[EventKind::ItemServed], session) else { return BTreeMap::new() };
    let mut out: BTreeMap<String, Firings> = BTreeMap::new();
    let mut anchors: HashMap<String, Vec<String>> = HashMap::new();
    for event in events.iter().rev().filter(|e| e.seq <= until_seq && wanted.contains(e.entity_id.as_str())) {
        let anchor = anchors.entry(event.entity_id.clone()).or_insert_with(|| {
            show(store, &event.entity_id)
                .map(|item| {
                    item.bindings
                        .iter()
                        .filter_map(|b| match b {
                            Binding::Target { value, .. } => Some(value.clone()),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let trigger = serde_json::from_str::<crate::served::ItemServed>(&event.body).ok().and_then(|b| b.trigger);
        let shown = match trigger.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => trigger_excerpt(t, anchor),
            None => FIRED_WITHOUT_TRIGGER.to_string(),
        };
        let entry = out.entry(event.entity_id.clone()).or_default();
        entry.count += 1;
        if entry.triggers.len() < FIRED_TRIGGERS && !entry.triggers.contains(&shown) {
            entry.triggers.push(shown);
        }
    }
    out
}

/// The sessions, up to log seq `until_seq`, that were served an item whose id is
/// in `own` (the live items scoped exactly to one project): the sessions that
/// worked in that project. The log carries no project column on a serving, and
/// a session start serves the project's own items, so this finds them (the same
/// reading `serve::eval_filing::reachable_judgement_debt` uses).
pub(super) fn project_sessions_of<'a>(
    events: &'a [(i64, EventKind, String, String, String)],
    own: &HashSet<&str>,
    until_seq: i64,
) -> HashSet<&'a str> {
    events
        .iter()
        .filter(|(seq, kind, id, actor, _)| {
            *seq <= until_seq && *kind == EventKind::ItemServed && actor == ASSISTANT_DELIVERY_ACTOR && own.contains(id.as_str())
        })
        .map(|(.., event_session)| event_session.as_str())
        .collect()
}

/// How each of `ids` fired in sessions OTHER than `session` that worked in
/// `project` (`project_sessions_of`), since the item's last attested verdict
/// and at or before `until_seq` (`Firings::elsewhere`): the count, the last
/// distinct places (already redacted when the serving was recorded) and the
/// date of the newest firing. An id with no such firing is left out. Fails
/// open to an empty map.
pub fn other_session_firings(store: &EventStore, session: &str, project: &str, ids: &[String], until_seq: i64) -> BTreeMap<String, Firings> {
    let mut out: BTreeMap<String, Firings> = BTreeMap::new();
    let Ok(all) = store.firings_and_verdicts() else { return out };
    let live = live_items_for_listing(store);
    let own: HashSet<&str> = live.iter().filter(|(_, it)| it.project.as_deref() == Some(project)).map(|(id, _)| id.as_str()).collect();
    let project_sessions = project_sessions_of(&all, &own, until_seq);
    let attested = attested_write_seqs(store);
    for id in ids {
        let Ok(events) = store.get_events_by_entity(id) else { continue };
        let since_seq = events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise) && attested.contains(&e.seq))
            .map(|e| e.seq)
            .max()
            .unwrap_or(0);
        let anchors: Vec<String> = show(store, id)
            .map(|item| {
                item.bindings
                    .iter()
                    .filter_map(|b| match b {
                        Binding::Target { value, .. } => Some(value.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for event in events.iter().rev().filter(|e| {
            e.kind == EventKind::ItemServed
                && e.actor == ASSISTANT_DELIVERY_ACTOR
                && e.session_id != session
                && project_sessions.contains(e.session_id.as_str())
                && e.seq > since_seq
                && e.seq <= until_seq
        }) {
            let body = serde_json::from_str::<crate::served::ItemServed>(&event.body).ok();
            let shown = match body.as_ref().and_then(|b| b.trigger.as_deref()).map(str::trim).filter(|t| !t.is_empty()) {
                Some(t) => trigger_excerpt(t, &anchors),
                None => FIRED_WITHOUT_TRIGGER.to_string(),
            };
            let entry = out.entry(id.clone()).or_default();
            entry.elsewhere = true;
            entry.count += 1;
            if entry.last_date.is_none() {
                entry.last_date = body.map(|b| b.served_at.chars().take(10).collect::<String>()).filter(|d| !d.is_empty());
            }
            if entry.triggers.len() < FIRED_TRIGGERS && !entry.triggers.contains(&shown) {
                entry.triggers.push(shown);
                entry.sessions.push(event.session_id.chars().take(8).collect());
            }
        }
    }
    out
}

/// How an evaluation was closed as superseded (`Frozen::superseded`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenSuperseded {
    /// The session whose start closed it.
    pub by_session: String,
    /// The log's tip when it was closed.
    pub at_seq: i64,
    /// How many minutes its session had shown no activity on the log when it
    /// was closed - at least this many; `None` when none was found at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_minutes: Option<i64>,
}

/// One project has at most one evaluation running: another
/// session's open evaluation of it holds a new start off while that session
/// showed activity on the log within this many minutes, and is superseded
/// once it has been idle longer. two sessions evaluated
/// one project at once, with overlapping frozen lists, and destroyed each
/// other's evaluation.
pub const EVALUATION_IDLE_MINUTES: i64 = 30;

impl Frozen {
    /// Whether THOR's machine pass has finished: the batch record is written.
    pub fn decided(&self) -> bool {
        self.batch.is_some()
    }

    /// The frozen batch; empty while the machine pass has not finished.
    pub fn batch(&self) -> &[String] {
        self.batch.as_deref().unwrap_or(&[])
    }

    /// The frozen A4 list; empty while the machine pass has not finished.
    pub fn a4_list(&self) -> &[String] {
        self.a4_list.as_deref().unwrap_or(&[])
    }

    /// The frozen disputes to verify; empty while the machine pass has not finished.
    pub fn dispute_list(&self) -> &[DisputeItem] {
        self.machine.as_ref().map(|m| m.disputes.as_slice()).unwrap_or(&[])
    }

    /// Whether the evaluation was closed as void (`Frozen::void`).
    pub fn is_void(&self) -> bool {
        self.void.is_some()
    }

    /// Whether the evaluation was closed as superseded (`Frozen::superseded`).
    pub fn is_superseded(&self) -> bool {
        self.superseded.is_some()
    }
}

/// One evaluation start record, read back from the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationStart {
    /// `evaluation-start-<project slug>-<N>`.
    pub id: String,
    /// The start record's own event seq (N + 1 when nothing raced it).
    pub seq: i64,
    /// The frozen lists as the record holds them now: the ones written at
    /// the start, plus the batch, the A4 list and the machine's decisions
    /// once the batch record is written.
    pub frozen: Frozen,
    /// The seq of the batch record (`record_evaluation_batch`), once written.
    pub batch_seq: Option<i64>,
}
