//! The MCP surface: the door an agent uses to read and write THOR 2.0's
//! memory directly, over stdio (`rmcp`, mirroring the running 1.0 server's
//! own recipe in `thor/src/mcp.rs` - same crate, same stdio transport, a much
//! smaller tool set because 2.0 has a much smaller model: five kinds and one
//! write gate instead of one kind doing three jobs).
//!
//! Sixteen tools, and deliberately no more. Six keep a fact honest, two make
//! or unmake a standing rule, three read, three answer questions about the
//! code, and two open a second, fully separate lane for the owner's everyday
//! knowledge:
//!
//!   remember declare a NEW item, through `model::store::declare` - the
//!             write gate's refusal grounds apply unconditionally, and a
//!             refusal comes back as a loud, reasoned reply, never silence
//!             and never a partial write.
//!   revise correct an EXISTING item, through `model::store::revise` -
//!             the same gate, plus its own field-preservation check (no
//!             field the item already carried may silently vanish).
//!   retract take a wrong item OUT (`model::store::retract`). A reason is
//!             required. Nothing is deleted: the log keeps every step.
//!   resolve settle an entity with more than one head
//!             (`model::store::resolve`), the state `get` calls DIVERGED.
//!   pin add the Always binding (`model::store::revise`) so an item is
//!             served in full at every session start - idempotent, and
//!             refused (loudly) when this kind may carry no binding at all.
//!   unpin remove the Always binding (`model::store::revise`) -
//!             idempotent, and refused (loudly) when that would leave the
//!             item with no binding left to ever fire on.
//!   get show one item whole, by id, through `model::store::show`.
//!   history walk one item's whole life (`model::store::history`), oldest
//!             first, retractions included.
//!   lookup search - every project, archive kinds included, exactly the
//!             doctrine `serve::lookup` documents for surface 4 (OPZOEKEN);
//!             also the only door onto a `Lookup` item's own key.
//!   search_code substring search over the indexed SOURCE
//!             (`serve::lookup::search_code`).
//!   where_used who defines and who uses one symbol name
//!             (`serve::lookup::where_used`) - the blast radius of a change.
//!   outline what one file declares, in line order
//!             (`serve::lookup::outline`).
//!   mark record that an item actually helped
//!             (`serve::mark::record_useful`) - recorded and reported, but
//!             it decides nothing about what fires.
//!   status what the store holds right now: counts per kind, how many
//!             fireable items never fired, how many were served repeatedly, how many
//!             carry no falsifier (`serve::status::store_status`).
//!   library read the second lane: the owner's everyday knowledge - recipes,
//!             books, a training log and the like - through the `library`
//!             crate, which depends on nothing from the code side at all.
//!   shelve write into that same second lane. Different in kind from the
//!             fourteen above, not just a fourteenth-and-fifteenth: nothing
//!             filed here can ever be injected, ranked against a standing
//!             rule, or counted toward any cap - see `library`'s own
//!             Cargo.toml for why that is a dependency-graph guarantee, not
//!             a promise kept by care.
//!
//! Every code answer carries the commit its index was read at and whether the
//! checkout has moved on since, so a stale line number is always a LABELLED
//! stale line number.
//!
//! Why retract, resolve and history are here and were not before: without
//! them an agent can fill this memory but cannot maintain it. A fact that is
//! simply wrong has no way out, a diverged entity stays stuck forever, and
//! nobody can see what a fact said before. All three read and write through
//! `model`, so the write gate still governs everything that lands.
//!
//! Why pin and unpin are here and were not before: a standing rule in 2.0 is
//! an item bound `Always` (served in full at every session start, by the
//! hook that selects only `Always`-bound items - see this crate's own note
//! below on why that hook has no tool of its own here) - but nothing in this
//! crate could add or remove that binding during a session.
//! 1.0 had `pin`/`unpin`; 2.0 simply had no tool onto the same capability, so
//! an agent could notice a rule ought to stand (or ought to stop standing)
//! and have no way to act on it. Both go through `model::store::revise`, so
//! the same write gate that governs `revise` governs these two as well.
//!
//! What is NOT here, on purpose: a tool for session start, the moment of
//! action, or the prompt surface. Those three are hooks (CONTRACT.md) - they
//! fire on their own, unprompted, at the moment they apply. Handing an agent
//! a tool that calls them itself would recreate exactly the "one ranked pool
//! an agent chooses from" that 2.0 was built to remove. A companion test
//! under this crate's own `tests/` directory greps this crate's source for
//! each of those three surfaces' own entry points and fails if any of them
//! is ever named in this crate's code.
//!
//! Failure policy at this boundary (CONTRACT.md's two policies, applied to
//! an MCP tool rather than a CLI): `remember`/`revise`/`pin`/`unpin`/`mark`
//! are write and declare, so a refusal is always prose with the reason and
//! the fix, never swallowed. `get`/`lookup`/`status` are read, so a broken or
//! missing store comes back as a plain, honest error text - never a panic,
//! and never an empty reply that could be mistaken for "nothing found".

use model::item::{Binding, Item, Kind, Severity, TargetKind};
use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, Meta, ServerCapabilities, ServerInfo};
use rmcp::{tool, tool_handler, tool_router, ServerHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use thor_core::event_store::EventStore;
use thor_core::inbox::{self, InboxOp};

const LINEAGE_ID: &str = "mcp";
const ACTOR: &str = "mcp";

/// The session column of a write when this server knows no Claude Code
/// session (a drain replaying a replica's queue, an in-process test). A
/// server Claude Code starts writes under its session hint instead.
const NO_SESSION: &str = "mcp";

/// What a copy (replica) says when a take-down of a pinned note is queued: the
/// owner's own words can only be witnessed in a session on the main machine.
const REPLICA_TAKEDOWN_NOTE: &str = "A pinned note comes down on the main machine only: the owner's own words cannot be \
     witnessed from a copy, so this is judged there, by the same rule (proven out of date and unused).";

/// What a copy (replica) says when a pin is queued: the owner's own words cannot be witnessed from a
/// copy either, so the main machine judges it by the same rule.
const REPLICA_PIN_NOTE: &str = "A pin is added on the main machine only, and only with the owner's whole message quoted in `because`: his own words cannot be witnessed from a copy, so it is judged there.";

/// What a copy (replica) says when a change that loosens a rule needing the
/// owner's go is queued: his own words cannot be witnessed from a copy either.
const REPLICA_LOOSEN_NOTE: &str = "A rule that needs the owner's go is changed on the main machine only: the owner's own words cannot be witnessed from a copy, so this is judged there, by the same rule (his whole message quoted in the reason).";

/// A write call's arguments exactly as they arrived, cloned before
/// `Parameters<T>` takes them - so the schema stays generated from `T`, and
/// the digest is of what the client really sent (the transcript's
/// tool_use input digests to the same value, measured). Must come before
/// `Parameters<T>` in a handler's arguments.
#[derive(Debug, Clone, Default)]
pub struct RawArgs(pub serde_json::Value);

/// The arguments of a writing call that the write gate reads itself, as part of the note
/// (`model::gate`, ground 27): there a value the note already held is left alone, so a note
/// that carries an old token can still be maintained, and `replace_from` may name a token to
/// take it out.
const SECRET_SCAN_OF_THE_GATE: [&str; 12] = [
    "text",
    "falsifier",
    "append",
    "replace_from",
    "replace_to",
    "key",
    "tags",
    "targets",
    "check_literal",
    "check_literals",
    "check_exempt",
    "check_path",
];

/// A REAL SECRET IN WHAT A CALL SAYS BESIDE THE NOTE. A reason
/// (`because`, `reason`), a disputed call (`legitimate_calls`, `accept_refusing`), a place and
/// every other argument is kept in the log for good, exactly like the note's own text, so
/// each of them is read for a token. `Some(refusal)` when one holds a real secret token; the
/// call then writes and queues nothing. The value is never said back.
fn secret_in_arguments(raw: &RawArgs) -> Option<String> {
    fn walk(name: &str, value: &serde_json::Value, hits: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => {
                for found in model::secrets::find(text) {
                    let hint = found.hint(text).map(|h| format!(" ({h})")).unwrap_or_default();
                    hits.push(format!("`{name}` holds a {}{hint}", found.shape));
                }
            }
            serde_json::Value::Array(values) => values.iter().for_each(|v| walk(name, v, hits)),
            serde_json::Value::Object(fields) => fields.values().for_each(|v| walk(name, v, hits)),
            _ => {}
        }
    }
    let mut hits: Vec<String> = Vec::new();
    for (name, value) in raw.0.as_object()? {
        if !SECRET_SCAN_OF_THE_GATE.contains(&name.as_str()) {
            walk(name, value, &mut hits);
        }
    }
    let first = hits.first()?;
    let more = if hits.len() > 1 { format!(" (and {} more)", hits.len() - 1) } else { String::new() };
    let _ = CALL_FAILED.try_with(|failed| failed.set(true));
    Some(format!(
        "REFUSED: this call looks like it carries a real secret: {first}{more}. Nothing was written. Say WHERE the secret lives (the file or the variable name), never its value; and if this value was real, rotate it now, because the log keeps every argument of a write and the daily backup copies it, so a stored secret can never be removed. This is refused with no override."
    ))
}

/// The first step of every writing tool: return the refusal at once when the call carries a
/// real secret (`secret_in_arguments`).
macro_rules! refuse_a_secret {
    ($raw:expr) => {
        if let Some(refused) = secret_in_arguments(&$raw) {
            return refused;
        }
    };
}

impl<'a, S> FromContextPart<ToolCallContext<'a, S>> for RawArgs {
    fn from_context_part(context: &mut ToolCallContext<'a, S>) -> Result<Self, rmcp::ErrorData> {
        Ok(RawArgs(serde_json::Value::Object(context.arguments.clone().unwrap_or_default())))
    }
}

/// What a write call brings for its `att` stamp: the call's
/// `_meta`, its raw arguments, the THOR tool, and the server's session hint
/// (`CLAUDE_CODE_SESSION_ID`, fixed when the server started).
struct Stamp {
    meta: serde_json::Map<String, serde_json::Value>,
    raw: serde_json::Value,
    tool: &'static str,
    session: Option<String>,
}

/// What a mark reply may say about whether the verdict counts, from the
/// writer's own check at call time (`serve::attest::check_call_in_flight`).
/// A side door is certain to be set aside by the Stop, so the reply says so
/// and names the one thing to do. A call seen, or not on disk yet, is
/// confirmed only at the end of the turn, so the reply promises nothing more.
fn verdict_standing(att: &model::store::Att) -> String {
    if att.inflight.as_deref() == Some(model::store::INFLIGHT_SIDE_DOOR) {
        let why = att.side_door.as_deref().unwrap_or("it is not a call Claude Code made");
        return format!(
            "this verdict will NOT count ({why}); give it again by calling the THOR mark tool yourself in this session"
        );
    }
    "recorded; the end-of-turn check still has to confirm that it counts".to_string()
}

impl Stamp {
    /// The stamp itself: `serve::attest::att_for_call`, which reads the
    /// session's transcripts - so it runs inside the blocking closure.
    fn att(&self) -> model::store::Att {
        serve::attest::att_for_call(
            &self.meta,
            self.session.as_deref(),
            &self.raw,
            self.tool,
            serve::claude_dirs::projects_dir().as_deref(),
        )
    }

    /// The session column the write lands under: the hint, else `NO_SESSION`.
    fn column(&self) -> &str {
        self.session.as_deref().unwrap_or(NO_SESSION)
    }
}

/// What the body becomes: replaced wholesale, added to, or patched in one
/// place. Exactly one of the three, or none at all.
///
/// WHY THE SMALL EDITS EXIST. Replacing the whole body was the only way to
/// correct anything, so fixing one word in a 290-character rule meant
/// retyping all 290 and only then finding out whether the result still fit
/// the limit. That is friction on precisely the act this memory most needs
/// to be easy, and it is why corrections got skipped in favour of storing a
/// second copy - the exact defect `correct-instead-of-duplicating` exists to
/// prevent.
///
/// Nothing here bypasses anything: the result is handed to the same gate,
/// so the length limit, the typography rules and every other ground still
/// apply to what comes out.
fn edited_text(current: &str, args: &ReviseArgs) -> Result<String, String> {
    let given: Vec<&str> = [("text", args.text.is_some()), ("append", args.append.is_some()), ("replace_from", args.replace_from.is_some())]
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| name)
        .collect();
    if given.len() > 1 {
        return Err(format!(
            "this call gave {} together, but a revise changes the body in exactly one way: text (the \
             whole new body), append (words added to the end) or replace_from with replace_to (one \
             phrase swapped). Nothing was changed. To do both, make two revise calls one after the \
             other, or put the whole result in text - read the current body with get first.",
            given.join(" and ")
        ));
    }
    if args.replace_to.is_some() && args.replace_from.is_none() {
        return Err(
            "replace_to was given without replace_from, so there is nothing to swap. Nothing was changed. \
             Pass replace_from with the phrase to find, or use text for a whole new body or append to add to the end."
                .to_string(),
        );
    }
    if let Some(t) = &args.text {
        return Ok(t.clone());
    }
    if let Some(extra) = &args.append {
        let extra = extra.trim();
        if extra.is_empty() {
            return Err("append with nothing to add - omit it, or pass the words".to_string());
        }
        return Ok(format!("{} {extra}", current.trim_end()));
    }
    if let Some(from) = &args.replace_from {
        let Some(to) = &args.replace_to else {
            return Err("replace_from needs replace_to - pass an empty string to delete".to_string());
        };
        if from.is_empty() {
            return Err("replace_from cannot be empty - it would match at every position".to_string());
        }
        // A substring that is not there would make this a silent no-op that
        // still reports success, which is the worst kind of edit: the caller
        // believes the correction landed.
        if !current.contains(from.as_str()) {
            return Err(format!(
                "{from:?} is not in this item's text, so there is nothing to replace - read it \
                 with get first"
            ));
        }
        return Ok(current.replacen(from.as_str(), to, 1));
    }
    Ok(current.to_string())
}

/// Merges a `clear_<field>` boolean into that field's own raw argument, so
/// `revise` below reads exactly what it always read - `None` keeps the
/// field, `Some("")` (or whitespace) clears it, `Some(v)` replaces it -
/// whichever of the two ways asked for it. The flag is never a second
/// clearing mechanism: it is turned into the SAME `Some("")` the empty
/// string has always meant, right here, before the one `match` per field in
/// `revise` (and the `is_clear` check beside it) ever sees either.
///
/// Why: bitten twice: the
/// empty-string clear `ReviseArgs`' own doc comments have always documented
/// does not survive an assistant's tool-call layer - the argument is dropped
/// before this server ever sees it (it arrives as though never mentioned, or
/// the call itself is rejected), and a literal `'""'` arrives as two quote
/// characters, not an empty value. So the one documented way to clear a
/// field was never actually reachable from an assistant, and both sessions
/// gave up, retracted the rule they meant to correct, and stored a fresh one
/// with no check - silently losing its history instead of fixing it. A plain
/// JSON boolean survives every tool-call layer this crate has measured a
/// string getting dropped by, which is the whole reason the six `clear_*`
/// fields exist.
///
/// Refused, naming both `field` and `flag_name`, when `flag` is true and
/// `value` is real (non-empty, non-whitespace): asking to both clear a field
/// and set it to something is a contradiction, never a "last one wins".
fn merge_clear_flag(field: &str, flag_name: &str, value: Option<&str>, flag: bool) -> Result<Option<String>, String> {
    if !flag {
        return Ok(value.map(str::to_string));
    }
    if let Some(v) = value {
        if !v.trim().is_empty() {
            return Err(format!(
                "invalid '{field}': {flag_name} was true but '{field}' was also given as {v:?} - \
                 give one or the other, never both"
            ));
        }
    }
    Ok(Some(String::new()))
}

/// Append `model::gate::warnings` to a write that already SUCCEEDED.
///
/// A warning is not a refusal and must never read like one: the item is
/// stored, and the note is about how well it will work, not about whether it
/// was allowed. Hence the wording, and hence the placement after the success
/// line rather than instead of it.
///
/// WHY IT HAS TO BE APPENDED, not prepended. `apply_captured` classifies a
/// drained write by the SUCCESS PREFIX of this very string ("stored ",
/// "revised ", "retracted ") - see its own note on why refusals share no
/// prefix to key on. Putting anything in front of that prefix would silently
/// reclassify every warned write as not-applied, and the queue would then
/// replay writes that had already landed.
///
/// Without this, `warnings` was a complete tested function that nothing ever
/// called, which is the same as not having built it.
fn with_warnings(
    success: String,
    item: &model::item::Item,
    existing: Option<&model::item::Item>,
    root: Option<&std::path::Path>,
    store: Option<&thor_core::event_store::EventStore>,
    teeth_notes: Vec<String>,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
) -> String {
    // THOR's trial receipt first among the notes: what trying this fact's
    // teeth showed (`serve::teeth::trial_for_write`) - its verdict line, the
    // forms it tried, the real calls it replayed. Empty for a kind that is
    // never tried.
    let mut notes: Vec<String> = teeth_notes;
    notes.extend(model::gate::warnings(item).iter().map(|w| w.to_string()));
    // The half of the capacity check that is a note rather than a refusal.
    // Without this call it was dead code: constructed in `model::store` and
    // read by nothing but its own unit test, so a writer filling a pool that
    // is already full of equals was told nothing at all.
    //
    // `existing` tells a REVISE apart from a `remember` (`None`, no prior
    // item to compare against). A revise that kept every binding already IS
    // the live occupant of the place `capacity` is asking about - the
    // store's own `item_served` log can measure whether it is actually
    // reaching a block instead of guessing, and `capacity_for_revise` is the
    // one place that measurement replaces the ordinary prediction. See that
    // function's own doc comment for the day a prediction and a real
    // 55-servings measurement disagreed about the same binding.
    if let Some(store) = store {
        let cap = match existing {
            Some(existing) => model::store::capacity_for_revise(store, existing, item, &serve::time::now_iso8601()),
            None => model::store::capacity(store, item),
        };
        // `Broad` shown the same way as `Crowded`: both are notes about the
        // same write, never a refusal - see `model::store::Capacity::Broad`'s
        // own doc comment for why the all-directory case is its own variant
        // now rather than sharing `Crowded`'s shape.
        if let Ok(model::store::Capacity::Crowded(note) | model::store::Capacity::Broad(note)) = cap {
            notes.push(note);
        }
        // A global write is gated against other globals only; say so when the
        // place it lands on is already full in a registered project.
        notes.extend(model::store::global_write_crowded_in_projects(store, item, existing));
        notes.extend(unreachable_anchor_notes(store, corpus, item, existing));
        // A subject that has notes but no folder of its own: the same plain line the prompt hook gives.
        if let Some(project) = item.project.as_deref().filter(|_| item.kind.can_fire()) {
            let folderless = serve::other_project::folderless_projects(store);
            if let Some(found) = folderless.iter().find(|f| model::checkout::same_project_name(&f.project, project)) {
                notes.push(serve::other_project::folderless_line(&found.project, found.notes));
            }
        }
        // A note bound only to its project, in a code project, rarely comes back.
        notes.extend(serve::other_project::project_only_note(store, item));
        // What the rule would have done to the calls of the last 30 days
        // (`serve::sweep`): informs, never refuses.
        notes.extend(serve::sweep::would_refuse_note(store, item, std::time::Duration::from_millis(1_500)));
    }
    notes.extend(helper_only_moment_note(item));
    if let Some(root) = root {
        notes.extend(file_aware_warnings(item, root));
        notes.extend(suggested_check(item, root));
    }
    if notes.is_empty() {
        return success;
    }
    let notes: Vec<String> = notes.iter().map(|n| format!("  note: {n}")).collect();
    format!("{success}\n{}", notes.join("\n"))
}

/// The reply of a write of a Report with the line that proposes storing its owner agreements as
/// notes (`serve::report_decisions`). The write has happened; the line only informs.
fn with_report_proposal(
    reply: String,
    store: &thor_core::event_store::EventStore,
    session_id: Option<&str>,
    written: &model::item::Item,
    before: Option<&model::item::Item>,
) -> String {
    let Some(db) = store.path() else { return reply };
    match serve::report_decisions::proposal_line(&db, session_id, written, before) {
        Some(line) => format!("{reply}
{line}"),
        None => reply,
    }
}

/// The moments that, in helper-agent mode, only a helper agent runs: the main
/// session judges and writes the briefs but never pushes or deploys itself.
const HELPER_ONLY_MOMENTS: [&str; 2] = ["push", "deploy"];

/// A note when a rule is bound ONLY to moments the main session usually never
/// reaches: it would then arrive inside a helper agent and never in the
/// session that writes the briefs. A note, never a refusal.
fn helper_only_moment_note(item: &model::item::Item) -> Option<String> {
    use model::item::Binding;
    if !item.kind.can_fire() || item.bindings.is_empty() {
        return None;
    }
    let helper_moments: Vec<Binding> = HELPER_ONLY_MOMENTS.iter().filter_map(|n| model::gate::parse_moment(n).ok()).collect();
    let only_helper_moments = item.bindings.iter().all(|b| helper_moments.contains(b));
    only_helper_moments.then(|| {
        "this moment is usually reached only inside helper agents, so the session that writes the briefs may never see this rule: \
         pin it or bind it to the tool the session calls (for example 'Agent'). Nothing was refused."
            .to_string()
    })
}

/// The short names of the tools this server serves (`remember`, `shelve`...):
/// what `serve::dead_anchor` reads a bare tool name against. Read from the
/// router itself, so a tool added later is covered without a second list.
pub fn served_tool_tails() -> Vec<String> {
    ThorMcpServer::tool_router().list_all().iter().map(|t| t.name.to_string()).collect()
}

/// A note for every NEW command anchor of a write that has never fired and that
/// no call can reach (`serve::dead_anchor`): the rule is stored, and as a command
/// the anchor only matches calls that start with it.
/// Never a refusal - a rule that waits for a tool or program that does not
/// exist yet is legitimate. A revise is asked only about the anchors it adds.
fn unreachable_anchor_notes(
    store: &thor_core::event_store::EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    item: &model::item::Item,
    existing: Option<&model::item::Item>,
) -> Vec<String> {
    if !item.kind.can_fire() {
        return Vec::new();
    }
    let before: Vec<&str> = existing.map(serve::dead_anchor::command_anchors).unwrap_or_default();
    let fresh: Vec<&str> = serve::dead_anchor::command_anchors(item).into_iter().filter(|a| !before.contains(a)).collect();
    if fresh.is_empty() {
        return Vec::new();
    }
    let mut cached = corpus.lock().unwrap_or_else(|p| p.into_inner());
    let corpus = cached.get_or_insert_with(|| serve::legit::Corpus::load(store));
    corpus.refresh(store);
    let judge = serve::dead_anchor::Judge::new(corpus, &served_tool_tails(), &serve::dead_anchor::own_dirs(store.path().as_deref()));
    fresh
        .into_iter()
        .filter_map(|anchor| {
            judge.judge(anchor).map(|reason| {
                format!(
                    "the command anchor '{anchor}' has never fired, and no call can reach it ({}): {}. What to do: {}. \
                     Nothing was refused - a rule that waits for a program, a tool or a phrase the owner will type is legitimate.",
                    reason.class(),
                    reason.why(anchor),
                    reason.fix(anchor)
                )
            })
        })
        .collect()
}

/// The half of the hollow-check problem the write gate cannot see, because it
/// never reads a file: a literal that occurs everywhere, and one that only
/// ever sits in a comment.
///
/// The second is the dangerous one. A check on a function name matched a
/// passing remark in a comment while the real implementation lived in another
/// file, so the rule looked enforced and reached nobody who touched the code
/// it was about. Measured in a live repository, three checks failed that way.
///
/// A warning, never a refusal: a literal in a doc comment IS sometimes the
/// only place a file states what it does, and that is a weaker proof rather
/// than a wrong one.
fn file_aware_warnings(item: &model::item::Item, root: &std::path::Path) -> Vec<String> {
    let Some(model::item::Check::Contains { path, literal }) = item.check.as_ref() else {
        return Vec::new();
    };
    let Ok(body) = std::fs::read_to_string(root.join(path.replace('\\', "/"))) else {
        return Vec::new();
    };
    let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");

    let mut out = Vec::new();
    let hits: Vec<&str> = body.lines().filter(|l| l.contains(literal.as_str())).collect();
    if hits.len() >= 25 {
        out.push(format!(
            "{literal:?} occurs {} times in {path}, so this check cannot tell you much - a whole \
             phrase or a signature would prove more",
            hits.len()
        ));
    }
    if !hits.is_empty() && hits.iter().all(|l| model::check::looks_like_comment(l, extension)) {
        out.push(format!(
            "{literal:?} appears only inside comments in {path}. That passes while the behaviour \
             it guards may live in another file entirely - check the anchor points at the code, \
             not at a remark about it"
        ));
    }
    out
}

/// The other half: a rule with NO check whose own falsifier names a real
/// file. That falsifier is already saying what would prove the rule wrong,
/// and half the time the file it names is right there - so the check writes
/// itself and nobody thought to ask for one.
///
/// A suggestion and nothing more. It never guesses a literal, because a
/// guessed proof is worse than none: it would put a rule back among the ones
/// allowed to block, on the strength of something nobody chose.
fn suggested_check(item: &model::item::Item, root: &std::path::Path) -> Vec<String> {
    if item.check.is_some() || !item.kind.can_fire() {
        return Vec::new();
    }
    let Some(falsifier) = item.falsifier.as_deref() else { return Vec::new() };
    for raw in falsifier.split_whitespace() {
        let token = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-');
        if token.len() < 5 || !token.contains('/') || token.contains("://") {
            continue;
        }
        if root.join(token).is_file() {
            return vec![format!(
                "this rule has no check, and its falsifier names {token}, which is really there. \
                 A contains check on a distinctive line of that file would prove this rule is still \
                 about something real, and would refuse a write to {token} that REMOVES that line. \
                 It does NOT refuse a write that introduces something forbidden - only absent, \
                 absent_all and forbidden do that, and only where a literal can honestly be named"
            )];
        }
    }
    Vec::new()
}

const INSTRUCTIONS: &str = "THOR: sixteen tools, two memories behind them - each tool's own description names its lane. The \
CODE lane (remember, revise, retract, lookup, get, history, pin, unpin, mark, resolve, status, \
search_code, where_used, outline) holds facts about code and how to work: a write gate, \
standing rules that fire on their own, a cap on what is ever shown at once. The LIBRARY lane \
(library, shelve) holds the owner's everyday knowledge - recipes, books, a training log, \
expenses - in its own file, never injected, ranked, or capped. Anything about the owner's own \
life goes to shelve, never remember.\n\nREPLICA MODE: on a replica (a remote connector), every \
writing tool answers 'queued for the main machine' instead of writing - applied later at the \
main machine, where the write gate actually runs. Not a failure: do not retry it or fall back \
to a different tool. The item will not turn up in lookup here yet. A replica has no library to \
read, and says so; filing still queues the same way.\n\nMAINTAIN, DO NOT ONLY FILL: correct \
with revise rather than storing a near-duplicate; remove a wrong item with retract (a reason is \
required; nothing is deleted, history still walks it, oldest first); settle a DIVERGED item \
(what get reports for more than one current head) with resolve.\n\nCHECKS: remember/revise can \
attach check_kind (plus check_path and check_literal or check_literals) - a machine-runnable \
proof of a Rule/Orientation's own currency, alongside the required falsifier, never instead of \
it. Only a check that is tried and currently HOLDS can block a write; prose alone can inform, \
never block. Six kinds: path_exists, contains, absent, absent_all (a literal set in one file or \
directory), forbidden (a literal set with no file at all), requires (a trigger plus every \
acceptable answer, catching something FORGOTTEN rather than written; a requires check on a tool can also take check_exempt, field=value entries naming what a call may hold to pass without the answer). Prefer forbidden with \
nothing to anchor to; prefer the anchored kinds when a real file could move or its content \
could change.\n\nBINDINGS: a Rule/Orientation needs at least one - a Moment (only what a real \
command or file actually produces fires: publish, commit, deploy and the rest, plus remember \
itself; a NEW answer/claim_done binding is refused, since neither fires yet), a Target (an \
exact path, command or tool - never a glob or bare role name), or Always (what pin/unpin toggle \
on an existing item). A costly or irreversible item bound ONLY to a project name is refused \
too: that binding reaches a prompt where the owner types the name, never a tool call - bind it \
to the file, command or moment it is about, or pin it.\n\nSECRETS: a real secret token in a \
note (its text, falsifier, key, tags, anchors or check) or in any other argument of a writing call (sk_/pk_ live or test keys, ghp_ and other GitHub tokens, xox Slack, \
AKIA, tskey-, sk-ant-, AIza, a JWT, a PEM private key header with its key body) is refused for every kind, with no \
override: the log keeps every write and its backup copies it. Store WHERE the secret lives (a \
file or variable name), never its value, and rotate it if it was real.\n\nNOT HERE ON PURPOSE: session start, the moment of action, and the \
prompt surface are hooks that fire on their own. No tool calls them - one that could would \
recreate the one ranked pool THOR was built to remove.";

/// One target binding as an MCP argument: a JSON-schema-friendly stand-in for
/// `model::item::Binding::Target`, since `TargetKind` itself has no direct
/// schema derive wired up for external callers.
#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct TargetArg {
    /// One of: path, dir, symbol, command, project, route, host.
    pub kind: String,
    /// The exact value this binding must match - no globs, no bare role name
    /// (main.rs, index.js, ...), no bare host (localhost, 0.0.0.0). The
    /// write gate refuses anything that would match everything.
    pub value: String,
}

/// The shape `targets` must have, named in every error about it.
const TARGETS_SHAPE: &str =
    r#"targets: [{"kind": "path"|"dir"|"symbol"|"command"|"project"|"route"|"host", "value": "..."}]"#;

fn json_type_name(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "a list",
        serde_json::Value::Object(_) => "an object",
    }
}

/// `targets` read from JSON, with an error that names the shape wanted
/// instead of serde's bare "invalid type: string".
fn parse_targets(v: serde_json::Value) -> Result<Vec<TargetArg>, String> {
    let serde_json::Value::Array(items) = v else {
        return Err(format!("targets was given {}, but it must be a list of objects: {TARGETS_SHAPE}", json_type_name(&v)));
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            if !item.is_object() {
                return Err(format!("targets[{i}] is {}, but every entry must be an object: {TARGETS_SHAPE}", json_type_name(&item)));
            }
            serde_json::from_value::<TargetArg>(item).map_err(|e| format!("targets[{i}] is not valid ({e}): {TARGETS_SHAPE}"))
        })
        .collect()
}

fn targets_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<TargetArg>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(Vec::new());
    }
    parse_targets(v).map_err(serde::de::Error::custom)
}

fn targets_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<TargetArg>>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(None);
    }
    parse_targets(v).map(Some).map_err(serde::de::Error::custom)
}

/// A list-of-strings argument (`moments`, `tags`, `check_literals`,
/// `legitimate_calls`, `may_change`, `accept_refusing`) read from JSON, with an
/// error that names the field and the shape wanted instead of serde's bare
/// "invalid type: string..., expected a sequence". The usual slip is one
/// string where a list belongs, so that case also shows the corrected spelling.
fn parse_string_list(field: &str, v: serde_json::Value) -> Result<Vec<String>, String> {
    let shape = format!("{field}: [\"...\", \"...\"]");
    let serde_json::Value::Array(items) = v else {
        let fix = match &v {
            serde_json::Value::String(one) => format!(" For one entry write {field}: [{one:?}]."),
            _ => String::new(),
        };
        return Err(format!("{field} was given {}, but it must be a list of strings: {shape}.{fix}", json_type_name(&v)));
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| match item {
            serde_json::Value::String(text) => Ok(text),
            other => Err(format!("{field}[{i}] is {}, but every entry must be a string: {shape}", json_type_name(&other))),
        })
        .collect()
}

/// One deserializer per list field: `deserialize_with` takes no argument, so
/// the field name is baked into each function. `null` reads as no list.
macro_rules! string_list_readers {
    ($($list:ident, $option:ident => $field:literal;)*) => {$(
        #[allow(dead_code)]
        fn $list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
            let v = serde_json::Value::deserialize(d)?;
            if v.is_null() {
                return Ok(Vec::new());
            }
            parse_string_list($field, v).map_err(serde::de::Error::custom)
        }

        #[allow(dead_code)]
        fn $option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
            let v = serde_json::Value::deserialize(d)?;
            if v.is_null() {
                return Ok(None);
            }
            parse_string_list($field, v).map(Some).map_err(serde::de::Error::custom)
        }
    )*};
}

string_list_readers! {
    tags_list, tags_option => "tags";
    moments_list, moments_option => "moments";
    check_literals_list, check_literals_option => "check_literals";
    check_exempt_list, check_exempt_option => "check_exempt";
    legitimate_calls_list, legitimate_calls_option => "legitimate_calls";
    may_change_list, may_change_option => "may_change";
    accept_refusing_list, accept_refusing_option => "accept_refusing";
}

/// `always` read from JSON: a real boolean, or an error that shows the spelling
/// (a quoted "true" is the usual slip).
fn parse_always(v: serde_json::Value) -> Result<bool, String> {
    match v {
        serde_json::Value::Bool(b) => Ok(b),
        serde_json::Value::String(s) => Err(format!("always was given the string {s:?}, but it must be true or false without quotes: always: true")),
        other => Err(format!("always was given {}, but it must be true or false: always: true", json_type_name(&other))),
    }
}

fn always_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(false);
    }
    parse_always(v).map_err(serde::de::Error::custom)
}

fn always_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(None);
    }
    parse_always(v).map(Some).map_err(serde::de::Error::custom)
}

/// The most characters one `lookup` answer carries. Claude Code refuses a tool
/// result above its own limit (a lookup that returned 115k to 175k characters
/// was refused whole), so the answer is cut here, openly, before it gets there.
const LOOKUP_MAX_CHARS: usize = 20_000;
/// Left out of the cap for the lines that follow the hits (counts, notes).
const LOOKUP_NOTES_ROOM: usize = 1_500;
/// A cut hit keeps at least this much of its text.
const LOOKUP_MIN_TEXT_CHARS: usize = 300;
/// What the cut notice at the end of one hit may take, at most.
const LOOKUP_CUT_NOTICE_ROOM: usize = 120;

/// The text of a hit cut to `keep` characters, with the id and the way to read
/// the rest. Text that fits is returned unchanged.
fn cut_hit_text(id: &str, text: &str, keep: usize) -> String {
    let total = text.chars().count();
    if total <= keep {
        return text.to_string();
    }
    let first: String = text.chars().take(keep).collect();
    format!("{first} ... [cut, {} more characters of {id}: use get with id {id} for the rest]", total - keep)
}

/// The hit lines of one `lookup` answer (`head` is "id (Kind): ", then the
/// text), within `budget` characters. Rank and order are never touched: only
/// the text is shortened, and only as much as needed. The cap on a hit's text
/// is the largest one that makes everything fit, so a short rule always stays
/// whole and the long reports give way. Returns the lines and how many hits
/// were cut.
fn lookup_hit_lines(hits: &[(String, String, String)], budget: usize) -> (String, usize) {
    let longest = hits.iter().map(|(_, _, text)| text.chars().count()).max().unwrap_or(0);
    let cost = |cap: usize| -> usize {
        hits.iter()
            .map(|(_, head, text)| {
                let len = text.chars().count();
                head.chars().count() + len.min(cap) + 1 + if len > cap { LOOKUP_CUT_NOTICE_ROOM } else { 0 }
            })
            .sum()
    };
    let cap = if cost(longest) <= budget {
        longest
    } else {
        let (mut low, mut high) = (LOOKUP_MIN_TEXT_CHARS, longest);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if cost(middle) <= budget {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    };
    let mut out = String::new();
    let mut cut = 0;
    for (id, head, text) in hits {
        if text.chars().count() > cap {
            cut += 1;
        }
        out.push_str(head);
        out.push_str(&cut_hit_text(id, text, cap));
        out.push('\n');
    }
    (out, cut)
}

/// Turn the three flat MCP fields (moments, targets, always) into the
/// `Binding` list `model::item::Item` actually stores. The one place both
/// `remember` and `revise` build a binding list, so the two tools can never
/// disagree about what a moment/target name means.
///
/// Append the scopes that exist to the one refusal that needs them.
///
/// THE FRICTION THIS REMOVES. The gate is handed an item and never the store,
/// so a write with no scope could only be told the rule - leaving a fresh
/// agent to write, be refused, look the scopes up, and write again. Three
/// calls for one fact, and the write gate has been reworded repeatedly to
/// avoid exactly that. With the list attached the second call is the last one.
///
/// Matched on `gate::NO_SCOPE_PROBLEM` rather than on a phrase, so rewording
/// the refusal can never quietly unhook this.
fn with_scope_menu(refusal: String, store: &thor_core::event_store::EventStore) -> String {
    if !refusal.contains(model::gate::NO_SCOPE_PROBLEM) {
        return refusal;
    }
    format!("{refusal}\n{}", serve::lookup::scope_menu(store))
}

/// The collection a write would be filed under: a register announces it
/// through the first word of its key, exactly as `serve::lookup::catalog`
/// reads it, and everything else through its project. `None` means the item
/// joins no collection at all, which grounds 19 and 21 already govern.
fn filed_under(item: &model::item::Item) -> Option<String> {
    if item.kind == Kind::Lookup {
        return item
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .and_then(|k| k.split_whitespace().next())
            .map(str::to_string);
    }
    item.project.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string)
}

/// The project key this checkout answers to, as `install --project` wrote it.
/// A new scope by that name is the owner naming his own repository, not an
/// agent inventing a collection, so it is the one new name this door allows.
fn checkout_project(root: Option<&std::path::Path>) -> Option<String> {
    let text = std::fs::read_to_string(root?.join(".thor-project")).ok()?;
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
}

/// REFUSE OPENING A NEW COLLECTION. The owner names collections; an agent
/// picks from the ones that exist or asks.
///
/// Why: measured twice in two days on the owner's own
/// store. A register holding his personal profile was written with a
/// collection nobody had ever named, without a single question, and the next
/// session proposed a second one beside it - both times material about his own
/// life, both times in the work lane rather than in the library, and both
/// times the only thing standing in the way was a sentence in a tool
/// description. This workspace's own doctrine says exactly what that is worth:
/// a reminder was measured not to change behaviour and a gate was, which is
/// why `library::add` refuses an unknown shelf outright. The work lane had no
/// equivalent, so the one door with no question on it was the one an agent
/// reached for.
///
/// Deliberately an EXISTENCE check and never a judgement about the text: this
/// door cannot tell a recipe from a deploy rule, and a heuristic that tried
/// would be the substring rulebook that has twice failed to generalise here.
/// What it can tell, exactly, is whether this collection has ever been named
/// before - and that is the question the agent was skipping.
///
/// The refusal names BOTH lanes, because "which scope" is the wrong question
/// when the honest answer is "this is not work knowledge at all". A door that
/// only listed scopes would push everyday knowledge deeper into the lane it
/// does not belong in.
///
/// ONE ID IS EXEMPT OUTRIGHT: `model::store::OWNER_SETUP_ANSWERS_ID`, the
/// same id `model::gate::declare`'s own ground 21 never asks for a scope -
/// see that ground's doc comment for the defect (a brand-new store cannot
/// name a collection to satisfy the very write setup is waiting on). Checked
/// here, first, rather than left to fall out of `filed_under` returning
/// `None` for a project-less item: that fallthrough is real today, but it is
/// an accident of `filed_under`'s own definition, not a promise about this
/// id, and this door must never ask for a `new_collection_named_by_owner` on
/// it regardless of how `filed_under` is written tomorrow.
fn refuse_a_new_collection(
    item: &model::item::Item,
    store: &thor_core::event_store::EventStore,
    library: Option<&std::path::Path>,
    root: Option<&std::path::Path>,
    named_by_owner: Option<&str>,
) -> Result<(), String> {
    if item.id == model::store::OWNER_SETUP_ANSWERS_ID || item.id == model::store::ORDER_ANSWER_ID {
        return Ok(());
    }
    let Some(wanted) = filed_under(item) else { return Ok(()) };
    let known = serve::lookup::catalog(store);
    // Judged by the items an assistant can move: a spelling only THOR's own
    // records use, beside a real one, is not an existing project.
    let resolvable = model::store::resolvable_scope_counts(store);
    let all_scopes = store.project_scope_counts();
    let only_thors_own = |scope: &str| {
        !resolvable.iter().any(|(s, _)| s == scope) && all_scopes.iter().any(|(s, _)| s == scope)
    };
    if known.scopes.iter().any(|s| s.scope.eq_ignore_ascii_case(&wanted) && !only_thors_own(&s.scope)) {
        return Ok(());
    }
    if checkout_project(root).is_some_and(|p| p.eq_ignore_ascii_case(&wanted)) {
        return Ok(());
    }
    // THE WAY THROUGH, and the only one: the owner was asked and answered.
    // Deliberately his NAME repeated back rather than a yes/no flag - a
    // boolean is a box any caller can tick without a conversation ever having
    // happened, while a name that has to match the one being written is a
    // thing you can only fill in if you were told it. It is not proof, and it
    // is not meant to be: it is the difference between a door that can be
    // walked through absent-mindedly and one you have to mean.
    if named_by_owner.map(str::trim).is_some_and(|n| n.eq_ignore_ascii_case(&wanted)) {
        return Ok(());
    }
    // THE SAME NAME WRITTEN ANOTHER WAY (case, spaces, hyphens): not a new
    // collection but a second spelling of one that exists, and filing under it
    // would split the project in two ('Acme tool tracking' and
    // 'Acme-tool-tracking' both existed). Refused with the spelling to use.
    // Nothing stored is renamed or merged by this.
    let scopes: Vec<(String, i64)> = known
        .scopes
        .iter()
        .filter(|s| !only_thors_own(&s.scope))
        .map(|s| (s.scope.clone(), (s.documents + s.fireable) as i64))
        .collect();
    if let Some(existing) = serve::project::existing_scope_for(&scopes, &wanted) {
        return Err(format!(
            "REFUSED: '{wanted}' is not a new collection, it is another spelling of '{existing}', which already exists. Filing \
             under '{wanted}' would split one project in two, so what is filed under one would not be found under the other. \
             Write the same item again with project: '{existing}'. Nothing was written."
        ));
    }
    if let Some(mismatch) = named_by_owner.map(str::trim).filter(|n| !n.is_empty()) {
        return Err(format!(
            "REFUSED: this write says the owner named a new collection '{mismatch}', but it files the item \
             under '{wanted}'. Those have to be the same word - write it where he said, or ask him again \
             which of the two he meant."
        ));
    }
    // A checkout with no marker is the "new project" case, and the way to fix
    // it is one command the agent has no other way of learning about.
    //
    // The hint must not send the owner to `install
    // --project {wanted}`, back when the plain command indexed nothing at all
    // without that flag. `install` (see `ops/src/bin/install.rs`) now reads a
    // checkout's code under its own resolved name whether or not `--project`
    // is given, and records that name in this very store
    // (`ops::install::record_project_opened`) the moment the read succeeds -
    // so the flag is no longer what opens the scope, and telling the owner to
    // pass it was pointing at a step that no longer does the job.
    let unscoped_here = root.is_some() && checkout_project(root).is_none();
    // The printed command names this very store (`--db`, F7): without it the
    // install would open the project in a default memory, which may not be
    // the one this server writes to.
    let how = if unscoped_here {
        format!(
            "\nThis folder has no memory of its own yet: if it is meant to be THIS project, the owner \
             gives it one in a single command, run from inside this repository - `{}` - which reads \
             this project's code, records it under {wanted}, and makes every later write land under that \
             name.",
            model::store::install_command_for(store.path().as_deref())
        )
    } else {
        String::new()
    };
    // THE CONFUSION THIS CLARIFIES. For every other kind `wanted` comes from
    // `item.project`, a field the writer set directly - but for a Lookup it
    // comes from the KEY's own first word instead (see `filed_under`), and
    // nothing below said so. an agent read this refusal
    // for a Lookup, could not tell what field it was even about, and
    // abandoned the write rather than rename the key. Wording only - the
    // rule itself, and `wanted`'s own source, are unchanged.
    let place = if item.kind == Kind::Lookup {
        " - a Lookup's key IS the place it opens (its own first word), never a project field"
    } else {
        ""
    };
    Err(format!(
        "REFUSED: nothing is filed under '{wanted}' yet{place}, so this write would open a new place in \
         the memory, and only the owner names one. Nothing was written.{how} Do exactly ONE of these two, \
         in this order:\n\
         1. DOES IT FIT SOMEWHERE THAT ALREADY EXISTS? Then file it there. Both lanes are listed \
         below: the work memory (scopes) for the projects, the library (shelves) for anything about \
         his own life - a recipe, a book, a training log, an expense. Growth inside a place goes into \
         labels, never into another place.\n\
         2. DOES IT HONESTLY FIT NONE OF THEM? Then STOP and ASK HIM what this new one should be \
         called, and put the word he answers with in 'new_collection_named_by_owner' on your next \
         call. That is the only way a new place is ever opened.\n\
         What you may not do is pick the nearest place to be done with it. A fact in the wrong place \
         is worse than a question: he will not find it, and nobody will notice it is there.\n{}\n{}",
        serve::lookup::scope_menu(store),
        shelf_menu(library)
    ))
}

/// Past this many characters, a library entry is asked whether it is really
/// ONE thing.
///
/// MEASURED on the owner's own library the night this was written: 74 of 84
/// entries sit under 300 characters, four more under 600, and the largest
/// legitimate entry is a single pizza dough recipe at 1478. The pile that
/// prompted this - a training schema, an injury, the equipment, a body
/// measurement and a nutrition plan in one - was about 1400. So LENGTH ALONE
/// CANNOT TELL THEM APART, and a hard cap would refuse the recipe to catch the
/// pile. The number below is not a limit; it is where the question starts.
const ASK_IF_LONGER_THAN: usize = 600;

/// Is this long body one thing, or several glued together?
///
/// Nothing here judges the text - it cannot, and every attempt in this
/// workspace to have a rulebook judge content has failed to generalise. What
/// it does is refuse to let a long entry through in silence: name the single
/// thing it is, or split it. Measured the same night, on the same pile: prose
/// in the tool description moved the middle model and did nothing at all to
/// the cheapest one, which filed the whole pile as one entry twice. A question
/// that has to be answered is the only thing this workspace has ever measured
/// as changing that.
fn refuse_a_pile(args: &ShelveArgs, already_asked: bool) -> Result<(), String> {
    let body = args.body.trim();
    if body.chars().count() <= ASK_IF_LONGER_THAN {
        return Ok(());
    }
    let said = args.one_thing_because.as_deref().map(str::trim).unwrap_or("");
    // A real sentence, not a tick - and only from a caller that has already
    // been refused once. Answering before the question was asked is what the
    // cheapest model did on its first try, which is how a five-part pile got
    // in with a reason that listed all five parts.
    if already_asked && said.split_whitespace().count() >= 4 {
        return Ok(());
    }
    Err(format!(
        "REFUSED: this entry's body is {} characters, and at that size it is usually several things          glued together - a schema AND an injury AND the equipment AND a measurement. An entry that          holds five things cannot be found by four of them, and it cannot be corrected without          retiring the whole thing. Nothing was written. Do ONE of these two:
         1. SPLIT IT. File each thing as its own entry on this same shelf, each with a title that          stands on its own and its own labels. That is what labels are for.
         2. IT REALLY IS ONE THING? Send it AGAIN with 'one_thing_because' naming that one thing in          a real sentence - \"one pizza dough recipe\", \"one training day from warm-up to last set\".          A long recipe is one thing and goes in on that second call. A reason that lists several          things - the schema AND the food AND the injury - is not naming one thing, it is describing          a pile, and splitting is the answer. This question is always asked once, before any reason          counts.",
        body.chars().count()
    ))
}

/// What makes two shelve calls "the same pile": the shelf and the title, NOT
/// the body.
///
/// MEASURED on the middle model the night this was written: it answered the
/// question, tightened the text a little on each retry, and every retry read
/// as a brand new pile that had never been asked - so it was asked again, and
/// again, thirty-seven calls in twelve minutes. Splitting changes the title
/// (that is what a split IS), so a split still never inherits a question,
/// while "same thing, said better" now lands on the second call as it should.
fn pile_key(args: &ShelveArgs) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    args.shelf.trim().to_lowercase().hash(&mut h);
    args.title.trim().to_lowercase().hash(&mut h);
    // A correction usually leaves the title empty to keep the one it has, so
    // without the number every long correction on a shelf would share one key
    // - and one refusal would wave the rest through.
    args.id.hash(&mut h);
    h.finish()
}

/// The library's shelves, for a refusal that has to show both lanes. A missing
/// or unreadable library says so plainly rather than pretending there are no
/// shelves - "there are none" would read as permission to invent one.
fn shelf_menu(library: Option<&std::path::Path>) -> String {
    let Some(path) = library else {
        return "shelves in the library: no library is wired up on this machine, so ask the owner before \
                treating this as everyday knowledge"
            .to_string();
    };
    match ::library::Library::open(path).and_then(|lib| lib.shelves()) {
        Ok(shelves) if shelves.is_empty() => {
            "shelves in the library: none yet - ask the owner what the first one should be called".to_string()
        }
        Ok(shelves) => format!(
            "shelves in the library: {}",
            shelves.iter().map(|s| format!("{} ({})", s.name, s.entries)).collect::<Vec<_>>().join(", ")
        ),
        Err(e) => format!("shelves in the library: could not be read ({e})"),
    }
}

/// REFUSE FILING ONTO A SHELF THAT DOES NOT EXIST, unless the owner just named
/// it - the library lane's twin of `refuse_a_new_collection` above. Same shape
/// of refusal (name what is missing, name the one way through, accept nothing
/// but the owner's own word repeated back), but this one actually OPENS the
/// shelf on a match: a shelf is a real row this crate controls
/// (`library::Library::create_shelf`), never merely whatever a live item's own
/// field happens to say, so there is something concrete to create.
///
/// Why: `library::Library::create_shelf` already existed,
/// behind the `library` command-line binary's own `shelf-new` - the owner's
/// own terminal, on the owner's own machine. An agent that found no fitting
/// shelf had exactly one correct move, asking, and then no way at all to act
/// on the answer: the owner would have to leave the conversation and run a
/// command himself. For a new user that is a dead end at the very first
/// recipe. The rule does not change - only the owner names a shelf - only who
/// is allowed to press the button once he has.
fn open_a_new_shelf_if_named_by_owner(
    lib: &::library::Library,
    shelf: &str,
    named_by_owner: Option<&str>,
) -> Result<(), String> {
    let shelf = shelf.trim();
    let shelves = lib.shelves()?;
    if shelves.iter().any(|s| s.name.eq_ignore_ascii_case(shelf)) {
        return Ok(());
    }
    if named_by_owner.map(str::trim).is_some_and(|n| n.eq_ignore_ascii_case(shelf)) {
        return lib.create_shelf(shelf, "").map_err(|refusal| format!("REFUSED: {refusal}"));
    }
    if let Some(mismatch) = named_by_owner.map(str::trim).filter(|n| !n.is_empty()) {
        return Err(format!(
            "REFUSED: this write says the owner named a new shelf '{mismatch}', but it files the entry on \
             '{shelf}'. Those have to be the same word - file it where he said, or ask him again which of \
             the two he meant."
        ));
    }
    let menu = if shelves.is_empty() {
        "there are none yet, so this would be the first".to_string()
    } else {
        shelves.iter().map(|s| format!("{} ({})", s.name, s.entries)).collect::<Vec<_>>().join(", ")
    };
    Err(format!(
        "REFUSED: there is no shelf called '{shelf}' - nothing was filed. Put it on one of these: {menu}. \
         If none of them honestly fits, STOP and ASK the owner what the new shelf should be called, and \
         repeat his name in 'new_shelf_named_by_owner' on your next call - never invent one, and never file \
         it somewhere it does not belong just to get past this."
    ))
}

/// The writer may never set, clear or fake the label a fact carries (see
/// `model::store::TEETH_TAG_PREFIX`'s own doc comment). Checked against the
/// CALLER'S OWN tags, as given in `args`, before anything else looks at them:
/// the label is only a readable copy of THOR's trial record, and the trial
/// (`serve::teeth::trial_for_write`) is the one place that writes it. The
/// store refuses a new label with no record behind it for every other writer
/// too (K16); this is the friendlier message for the one door an agent uses.
///
/// THOR's evaluation start records are covered too: an id beginning
/// with `evaluation-start-` and the tag `evaluation-start` are THOR's own. The
/// store's reserved-id fence is the authority (`model::store::fence`); this is
/// the friendlier first message.
///
/// THOR's own open points are covered too: an id THOR keeps for them
/// (`model::store::is_machine_point_id`) is never a writer's. Their TAGS are
/// refused by `refuse_an_open_point_tag`, which a revise calls once it has
/// read the item (a legacy point keeps the tag it already has).
fn refuse_a_forged_teeth_tag(id: &str, tags: &[String]) -> Result<(), String> {
    if model::store::is_machine_point_id(id.trim()) {
        return Err(format!(
            "{} Nothing was written: '{}' is an id THOR keeps for its own open points - it writes one when something \
             only the owner can lift holds a rule, and closes it at the first evaluation start after that lifts. Give \
             your own item another id; to move a stuck rule, run THOR's trial on it (mcp__thor__revise with only the \
             rule's id) and make the one fix it names.",
            model::store::MACHINE_POINT_REFUSAL,
            id.trim()
        ));
    }
    if id.trim().starts_with(model::store::EVALUATION_START_PREFIX) {
        return Err(format!(
            "invalid 'id': '{id}' begins with '{prefix}', which THOR keeps for its own record of an evaluation start - \
             only THOR writes one, when an evaluation starts, and nothing else may change it. Nothing was written. \
             Give your own item an id that does not begin with '{prefix}' (for an evaluation report: \
             'eval-<project>-<date>', or that id with -2, -3 ... added when it is already taken).",
            id = id.trim(),
            prefix = model::store::EVALUATION_START_PREFIX
        ));
    }
    if tags.iter().any(|t| t == model::store::EVALUATION_START_TAG) {
        return Err(format!(
            "invalid 'tags': '{tag}' is THOR's own tag for its record of an evaluation start - only THOR writes it. \
             Nothing was written. Drop '{tag}' from the tags (an evaluation report carries '{report}' instead).",
            tag = model::store::EVALUATION_START_TAG,
            report = model::store::EVALUATION_REPORT_TAG
        ));
    }
    if let Some(bad) = tags.iter().find(|t| t.starts_with(model::store::TEETH_TAG_PREFIX)) {
        return Err(format!(
            "invalid 'tags': '{bad}' starts with '{prefix}', which this tool reserves for itself - whether a \
             rule is on the rule track (a proven guard, or wired) or a note is decided by THOR's own trial of \
             it, never by what a caller writes in 'tags'. Drop it: every rule and orientation is tried when it \
             is written, and the label its verdict implies is added once the write goes through.",
            prefix = model::store::TEETH_TAG_PREFIX
        ));
    }
    Ok(())
}

/// Open points are written and closed by THOR itself: a caller may
/// not put the tag `open-point`, or a tag starting `about:` or `blocker:`, on
/// anything. Checked against the tags THE CALLER SUPPLIES that the item does
/// not already carry - `existing` is the head a revise replaces - so a legacy
/// open point (filed by an agent before this build) can still be corrected
/// or retracted; it just settles nothing and holds no filing.
///
/// Measured before this: a Report tagged `open-point` naming a heavy rule was
/// stored, and that rule then counted as settled for the evaluation filing.
fn refuse_an_open_point_tag(tags: &[String], existing: Option<&Item>) -> Result<(), String> {
    let carried = |tag: &String| existing.is_some_and(|e| e.tags.contains(tag));
    let Some(bad) = tags.iter().find(|t| model::store::is_open_point_tag(t) && !carried(t)) else { return Ok(()) };
    Err(format!(
        "{}. Nothing was written: the tag '{bad}' marks THOR's own record of what holds a rule, and nobody files one. \
         Drop the tag. If a rule cannot be decided yet, run THOR's trial on it (mcp__thor__revise with only the rule's \
         id) and make the one fix it names; a rule held by something only the owner can lift gets its open point from \
         THOR at the next evaluation start.",
        model::store::OPEN_POINT_REFUSAL
    ))
}

/// The three dispute arguments of a write (K22, K8(d)), as the trial reads
/// them. Each entry is a whole call or span; the trial refuses an empty one.
fn disputes_of(legitimate_calls: &[String], may_change: &[String], accept_refusing: &[String]) -> serve::teeth::Disputes {
    serve::teeth::Disputes {
        legitimate_calls: legitimate_calls.to_vec(),
        may_change: may_change.to_vec(),
        accept_refusing: accept_refusing.to_vec(),
    }
}

/// A dispute needs its reason (7 of 11 disputes one maintenance pass
/// saved were wrong, and nothing had asked the writer to say why). Refuses a
/// write that names any of the three dispute arguments with a `because` of
/// fewer than `DISPUTE_REASON_MIN_CHARS` characters, offering the better path
/// first. Nothing is tried or written on a refusal.
fn refuse_a_dispute_without_reason(
    because: Option<&str>,
    legitimate_calls: &[String],
    may_change: &[String],
    accept_refusing: &[String],
) -> Result<(), String> {
    let named: Vec<&str> = [
        ("legitimate_calls", !legitimate_calls.is_empty()),
        ("may_change", !may_change.is_empty()),
        ("accept_refusing", !accept_refusing.is_empty()),
    ]
    .iter()
    .filter(|(_, used)| *used)
    .map(|(name, _)| *name)
    .collect();
    if named.is_empty() {
        return Ok(());
    }
    let said = because.map(str::trim).unwrap_or("");
    let min = model::store::DISPUTE_REASON_MIN_CHARS;
    if said.chars().count() >= min {
        return Ok(());
    }
    let have = match said.chars().count() {
        0 => "none was given".to_string(),
        n => format!("the one given is {n} characters"),
    };
    Err(format!(
        "REFUSED: {} is a dispute, and a dispute needs 'because': one sentence of at least {min} characters saying WHY the \
         named span may change, or why the call is legitimate, while the rule stays true ({have}). Nothing was written. \
         THE BETTER PATH FIRST: first try to hang a check on the literal that IS the rule's subject (name it in the \
         rule's text, then pass check_kind and check_literals); dispute only an incidental span. A dispute turns a rule \
         that bites into a note that can never refuse anything, and a wrong one stays hidden until someone audits it. \
         If the span really is incidental, send the same call again with because, for example: because: \"the version \
         number moves with every release, so that line may change while the rule stays true\". The reason is kept in \
         this item's history (see 'history') and shown to the owner at the next evaluation.",
        named.join(", ")
    ))
}

/// CALL 2 OF AN EVALUATION'S DISPUTES holds the same floor as writing one: a
/// revise that carries a `because` and no check and no dispute argument, on a
/// rule that stands on a dispute, is the confirmation of that dispute - and a
/// reason shorter than `DISPUTE_REASON_MIN_CHARS` characters is refused, as
/// the same reason is when the dispute is written. (THOR's settlement counts
/// only a reason of that length too, so a filler would settle nothing either
/// way; refusing it here says so at once.) A revise of a rule with no dispute,
/// or one that hangs a check, keeps its own `because` rules.
fn refuse_a_short_confirmation(store: &EventStore, args: &ReviseArgs) -> Result<(), String> {
    let Some(because) = args.because.as_deref() else { return Ok(()) };
    let names_check = args.check_kind.is_some()
        || args.check_path.is_some()
        || args.check_literal.is_some()
        || !args.check_literals.is_empty()
        || args.clear_check;
    let names_dispute = !args.legitimate_calls.is_empty() || !args.may_change.is_empty() || !args.accept_refusing.is_empty();
    let said = because.trim().chars().count();
    let min = model::store::DISPUTE_REASON_MIN_CHARS;
    if names_check || names_dispute || said >= min {
        return Ok(());
    }
    let Some(dispute) = model::store::current_dispute_in_words(store, args.id.trim()) else { return Ok(()) };
    let have = match said {
        0 => "none was given".to_string(),
        n => format!("the one given is {n} characters"),
    };
    Err(format!(
        "REFUSED: '{}' stands on a dispute ({dispute}), and confirming it needs a 'because': one sentence of at least {min} \
         characters saying WHY the named span may change, or why the call is legitimate, while the rule stays true ({have}). \
         Nothing was written. Open the rule and the file or command it is about first: if the disputed literal IS the rule's \
         subject, hang the real check instead (name it in the text and pass check_kind and check_literals); if the rule is \
         simply wrong, retract it with a reason. For an incidental span, send the same call again with your own reason, for \
         example: because: \"the version number moves with every release, so that line may change while the rule stays true\"",
        args.id.trim()
    ))
}

/// THOR's trial of one write (`serve::teeth::trial_for_write`), with this
/// server's cached corpus of real calls: loaded once per process and
/// refreshed from the last seq it read on every later write (the trial does
/// the refresh).
// Each argument is a different input of one operation, passed as they are by its 3 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
fn run_trial(
    store: &mut EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    session: &serve::teeth::SessionCtx,
    item: &Item,
    before: Option<&Item>,
    because: Option<&str>,
    disputes: &serve::teeth::Disputes,
    retry_undecided: bool,
) -> serve::teeth::WriteTrial {
    let db = store.path();
    let mut cached = corpus.lock().unwrap_or_else(|p| p.into_inner());
    let corpus = cached.get_or_insert_with(|| serve::legit::Corpus::load(store));
    serve::teeth::trial_for_write(store, db.as_deref(), session, corpus, item, before, because, disputes, retry_undecided)
}

/// A refused trial as the reply: the refusal, then what the trial learned on
/// the way (a real call that stopped a tooth from forcing, a dropped check),
/// one note each. Nothing was written on the item.
fn trial_refusal(message: &str, receipt: &[String]) -> String {
    let mut out = format!("REFUSED: {message}");
    for line in receipt {
        out.push_str(&format!("\n  note: {line}"));
    }
    out
}

/// The working copy registered for `item`'s project, for the notes that
/// read a check's file (`with_warnings`): the same root the trial tried it
/// in, never this server's startup folder.
fn registered_root(store: &EventStore, item: &Item) -> Option<PathBuf> {
    serve::project::registered_checkout(store, item.project.as_deref()).ok()
}

/// How many firings `get` with `fired: true` shows.
const FIRINGS_SHOWN: usize = 10;

/// WHERE AN ITEM FIRED: its newest firings in `session` (every
/// session's, each with its session, when this server knows none), at most
/// `FIRINGS_SHOWN`, each with when and the command or file it fired on - cut
/// to the part around the item's own anchor. Field case the
/// evaluation said "`get` shows where it fired", and `get` showed no place
/// at all.
fn recent_firings(store: &EventStore, id: &str, session: Option<&str>) -> String {
    let events = store.get_events_by_entity(id).unwrap_or_default();
    let anchors: Vec<String> = model::store::show(store, id)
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
    let served: Vec<&thor_core::event_store::Event> = events
        .iter()
        .rev()
        .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed)
        .filter(|e| session.is_none_or(|s| e.session_id == s))
        .collect();
    let whose = match session {
        Some(s) => format!("in this session ({s})"),
        None => "in any session (this server knows no session of its own)".to_string(),
    };
    if served.is_empty() {
        return format!("WHERE IT FIRED {whose}: never.");
    }
    let replies = store.path().map(|db| serve::corpus::load_replies(&db, serve::time::now_unix()));
    let mut out = format!("WHERE IT FIRED {whose}: {} time(s); the newest {}:", served.len(), served.len().min(FIRINGS_SHOWN));
    for event in served.iter().take(FIRINGS_SHOWN) {
        let body = serde_json::from_str::<model::served::ItemServed>(&event.body).ok();
        let at = body.as_ref().map(|b| b.served_at.clone()).unwrap_or_default();
        let place = match body.and_then(|b| b.trigger).filter(|t| !t.trim().is_empty()) {
            Some(t) => {
                let shown = format!("'{}'", model::store::trigger_excerpt(&t, &anchors));
                // A prompt firing: a short piece of the prompt, read now from
                // the real-call record (never stored on the log).
                let excerpt = replies
                    .as_deref()
                    .and_then(|r| serve::eval_session::prompt_excerpt_for_place(r, &event.session_id, &t));
                match excerpt {
                    Some(e) => format!("{shown} - \"{e}\""),
                    None => shown,
                }
            }
            None => model::store::FIRED_WITHOUT_TRIGGER.to_string(),
        };
        let who = if session.is_none() { format!(" (session {})", event.session_id) } else { String::new() };
        out.push_str(&format!("\n- {at}{who}: {place}"));
    }
    out
}

/// A write that REFUSED on the gate's own grounds, as the reply - the same
/// words the store gives (`REFUSED: <problem>. Fix: <fix>`), with the scope
/// list when the refusal is the missing-scope one.
fn gate_refusal(refusal: model::Refusal, store: &EventStore) -> String {
    with_scope_menu(format!("REFUSED: {}", model::store::WriteError::Refused(refusal)), store)
}

/// `item` with its project put through the one normalisation every write
/// applies, so a pure gate run here judges exactly what the store would.
fn normalized_item(item: &Item) -> Item {
    let mut out = item.clone();
    out.project = model::normalize::normalize_project(out.project.as_deref());
    out
}

/// The `because` an unpin carries: removing the Always binding from a rule
/// that can refuse (or is marked expensive) is a weakening the store asks a
/// reason for, and this tool exists to do exactly that one thing - so the
/// reason is the tool's own, written into the item's history.
///
/// THE FILING CONTEXT of a write that files an evaluation report (
/// K21, F2), or the refusal of one that cannot count. `before` is the head a
/// revise replaces (`None` for a remember); `att` is the call's own stamp.
///
/// `Ok(None)`: this write files nothing (it is no evaluation report, or a
/// revise of one that was filed before). Otherwise, in order:
/// - the call is a side door (`att.inflight`: no tool call id in its `_meta`,
///   no session for this server, or the session's transcript holds that id
///   under another tool or other arguments): refused, with the why;
/// - this server's session has no evaluation of the report's project open in
///   the log: refused - there is nothing to file;
/// - an item on the evaluation's frozen lists was written in its window
///   outside an attested THOR call of it (D10): the start record is closed as
///   void right here (`serve::eval_session::void`), and the filing refused;
/// - else the context: what the writer saw of the call
///   line not on disk yet is never a refusal) and the open start record.
///
/// No wait and no "try again": the filing call's own result and hook
/// attachment cannot exist while it runs, so the writer never asks for them.
/// The Stop hook is the authority on the call itself.
fn filing_context(
    store: &mut EventStore,
    item: &Item,
    before: Option<&Item>,
    stamp: &Stamp,
    att: &model::store::Att,
) -> Result<Option<model::store::FilingContext>, String> {
    let files = match before {
        None => model::gate::is_evaluation_report(item),
        Some(before) => model::gate::newly_filed_as_evaluation(&normalized_item(before), &normalized_item(item)),
    };
    if !files {
        return Ok(None);
    }
    let sentence = |refusal: model::Refusal| model::store::refusal_sentence(&refusal);
    let inflight = att.inflight.as_deref().unwrap_or(model::store::INFLIGHT_SIDE_DOOR);
    if inflight == model::store::INFLIGHT_SIDE_DOOR {
        let why = att.side_door.as_deref().unwrap_or("the call carries no sign of a Claude Code tool call");
        return Err(sentence(model::store::unattested_filing_refusal(why)));
    }
    let project = normalized_item(item).project;
    let (Some(session), Some(project)) = (stamp.session.as_deref(), project.as_deref()) else {
        return Err(sentence(model::store::unattested_filing_refusal("this server knows no Claude Code session or the report names no project")));
    };
    // The rule writes of this turn that are already fully in the transcript are
    // attested now, so settling rules does not cost a turn end.
    // Anything not decidable yet is left to the Stop, as before.
    serve::attest::attest_finished_writes(store, session);
    let Some(start) = model::store::open_evaluation_start(store, session, project) else {
        return Err(sentence(model::store::no_open_evaluation_refusal(store, session, project)));
    };
    // What the owner said: when the session's own transcript shows it printed
    // the list after the start, THOR writes that down on the log, where the
    // gate and the machine section read it.
    serve::said::record_print_evidence(store, serve::claude_dirs::projects_dir().as_deref(), &start);
    if before.is_none() {
        // A NEW filing under an id that already holds an earlier evaluation's
        // report would overwrite it and never close this evaluation.
        let date = serve::eval_session::started_on(&start.frozen);
        if let Some(taken) = model::store::report_id_taken_refusal(store, &start, &normalized_item(item).id, &date) {
            return Err(sentence(taken));
        }
    }
    if let Some(outside) = model::store::frozen_writes_in_window(store, &start, None).outside.into_iter().next() {
        serve::eval_session::void(store, &start, &outside);
        return Err(sentence(model::store::changed_behind_refusal(&outside)));
    }
    // A report of an evaluation with something to do must carry a `THOR-CHANGE:` line.
    let required = !serve::eval_session::nothing_to_do(&start.frozen);
    Ok(model::store::FilingContext::new(inflight, start).map(|ctx| ctx.requiring_thor_change(required)))
}

/// A SIDE-DOOR WRITE TO A FROZEN ITEM IS REFUSED ON THE SPOT.
/// An item on the frozen lists of an open evaluation may only be changed by
/// an attested THOR call of the evaluating session; any other write would
/// make that evaluation's filing refused. A call whose in-flight check
/// already says side door is therefore refused here, before anything is
/// written, so a script or a second client learns it at once - and the
/// evaluation stands. Every other write through a side door still lands
/// (it simply never counts as attested), and a verdict (`mark`) is never
/// refused here: it settles nothing and is listed in the machine section.
/// THE GUARD A RETRACT TAKES WITH IT: a fold retracted
/// a rule whose check still held (`contains durable dark`) and no reply said
/// so. When `item` carries a check that holds now - a command check always
/// does; a file check when it holds in the project's registered working copy
/// - the warning names it. A file check THOR cannot try here is named too, as
///   "could not be tried". `None` for an item with no check.
fn lost_check_warning(store: &EventStore, item: &model::item::Item) -> Option<String> {
    let check = item.check.as_ref()?;
    let named = model::store::check_named(check);
    let holds = match model::store::check_file_of(check) {
        None => Some(true),
        Some(_) => serve::project::registered_checkout(store, item.project.as_deref())
            .ok()
            .map(|root| model::check::run(check, &root) == model::check::Outcome::Holds),
    };
    let after = "that guard is gone with it. If its point lives on in another rule, give that rule the same check \
                 (revise it with check_kind and its literal), or say in your report that this check was dropped and why";
    match holds {
        Some(true) => Some(format!("WARNING: its check held ({named}) - {after}")),
        Some(false) => None,
        None => Some(format!("WARNING: its check ({named}) could not be tried here; if it held, {after}")),
    }
}

/// A resolve discards heads. Discarding the head of a pinned note or of a rule
/// that needs the owner's go, in favour of one that loosens it (no pin, a
/// weaker check, no owner-approval, or a retraction), is a loosening like any
/// revise or retract of it, and passes the same gates: the owner's own quoted
/// words (`serve::unpin_gate::owner_rule_go`, `serve::unpin_gate::judge`).
fn refuse_a_resolve_that_loosens(
    s: &EventStore,
    args: &ResolveArgs,
    root: Option<&std::path::Path>,
    session: Option<&str>,
) -> Result<(), String> {
    let events = s.get_events_by_entity(&args.id).map_err(|e| format!("could not resolve: {e}"))?;
    let kept = events.iter().find(|e| e.this_hash == args.keep);
    let kept_item = kept.filter(|e| e.kind != thor_core::event_store::EventKind::FactRetracted).and_then(|e| model::store::parse_body(&e.body).ok());
    for rev in &args.discard {
        let Some(event) = events.iter().find(|e| e.this_hash == *rev) else { continue };
        if event.kind == thor_core::event_store::EventKind::FactRetracted {
            continue;
        }
        let Ok(old) = model::store::parse_body(&event.body) else { continue };
        let pinned = serve::unpin_gate::is_pinned(&old.bindings);
        let owner = model::store::is_owner_approval(&normalized_item(&old));
        if !pinned && !owner {
            continue;
        }
        let (what, unpinned) = match &kept_item {
            Some(new) => (
                model::gate::owner_rule_loosened(&normalized_item(&old), &normalized_item(new)),
                pinned && !serve::unpin_gate::is_pinned(&new.bindings),
            ),
            None => (vec!["the head you keep is a retraction, or cannot be read as a note".to_string()], pinned),
        };
        if owner && !what.is_empty() {
            serve::unpin_gate::owner_rule_go(s, &args.id, args.because.as_deref(), session, serve::time::now_unix(), &what, "because")?;
        }
        if unpinned {
            let root = root.map(std::path::Path::to_path_buf).or_else(|| std::env::current_dir().ok()).unwrap_or_default();
            serve::unpin_gate::judge(s, &old, args.because.as_deref(), &root, session, serve::time::now_unix(), serve::unpin_gate::Takedown::Revise)?;
        }
    }
    Ok(())
}

fn refuse_a_side_door_on_a_frozen_item(store: &EventStore, id: &str, att: &model::store::Att) -> Result<(), String> {
    if att.inflight.as_deref() != Some(model::store::INFLIGHT_SIDE_DOOR) {
        return Ok(());
    }
    let Some(start) = model::store::open_evaluation_freezing(store, id.trim()) else { return Ok(()) };
    let door = att.side_door.as_deref().unwrap_or("no reason recorded");
    Err(model::store::refusal_sentence(&model::store::frozen_side_door_refusal(id.trim(), &start, door)))
}

/// The lines a filed evaluation report's receipt carries: a summary of the
/// machine section THOR wrote above the writer's text, and how much stays
/// owed store-wide - so a report that files is never read as "the debt is
/// paid". Empty for every other write (`ctx` is `None`).
fn evaluation_receipt(store: &EventStore, item: &Item, ctx: Option<&model::store::FilingContext>, event_seq: i64) -> String {
    let Some(ctx) = ctx else { return String::new() };
    let stored = model::store::show(store, &item.id).ok();
    let filed_seq = stored
        .as_ref()
        .and_then(|stored| model::gate::machine_section_range(&stored.text))
        .map_or(event_seq - 1, |(_, filed)| filed);
    // The section itself, in full: the health line, the refusal outcomes and the
    // dispute lines are in it, and the receipt's counts leave them out.
    let section = stored
        .as_ref()
        .and_then(|stored| model::gate::machine_block(&stored.text))
        .map(|block| {
            format!(
                "\nTHOR's machine section of this report, in full (read it now: you cannot edit it; revise only your own text \
                 below it, if that is needed):\n{block}"
            )
        })
        .unwrap_or_default();
    let m = model::store::machine_section_summary(store, &ctx.start, filed_seq);
    // The ONE count the ask at the end of a turn and doctor use too
    // 5, D4: three counts, 13 / 140 / 13, because one of them ran an older fold).
    let (_, store_wide) = serve::usefulness::judgement_debt_counts(store, item.project.as_deref());
    // Over the owner's budget of open points: said here too.
    let queue = item.project.as_deref().and_then(|p| {
        model::store::owner_queue_banner(p, model::store::owner_queue(store, p).len()).map(|line| format!("\n{line}"))
    });
    let queue = queue.unwrap_or_default();
    let weakened = match m.checks_weakened {
        0 => String::new(),
        n => format!(
            "\ncheck weakened: {n} rule(s) had a check cleared, moved or changed in the window - the machine section lists \
             each one with its reason, for the owner."
        ),
    };
    format!(
        "\nmachine section: THOR wrote it above your text, from its log (seq {} to {}); it cannot be edited.\
         \njudgement: this evaluation's list (fixed at log position {}) held {} item(s): {} useful, {} noise, {} skipped \
         as not judgeable here, {} retracted or taken off the rule track, {} pinned. {store_wide} item(s) stay owed \
         store-wide for this project (all sessions, a different count from this evaluation's list) - doctor names them.\
         \nteeth: {} rule(s) on the frozen batch and A4 list, all settled.\
         \nside doors: {} write(s) in the window outside an attested THOR call, {} still to be checked.{weakened}\
         \nTHOR checks this filing call against the session's transcript when the turn ends.{queue}{section}",
        m.started_seq,
        m.filed_seq,
        m.started_seq,
        m.listed,
        m.useful,
        m.noise,
        m.skipped,
        m.gone,
        m.pinned,
        m.teeth_listed,
        m.side_doors,
        m.unverified
    )
}

/// Refuse a check that holds only in the linked worktree this server was
/// started in, and not in its main checkout.
///
/// Why: Every check is judged against the
/// main checkout - by doctor, and by the commit gates that sweep a
/// project's checks. A session working in a worktree attached a `contains`
/// check to code that existed only in its own, uncommitted worktree: the
/// write went through, and the check, false on main, blocked every commit
/// there for eleven minutes until someone found and replaced the literal.
/// A check whose literal or file exists only in the worktree is a claim
/// about work that has not landed; it belongs after the merge.
fn refuse_a_worktree_only_check(
    check: Option<&model::item::Check>,
    root: Option<&std::path::Path>,
    worktree: Option<&std::path::Path>,
) -> Result<(), String> {
    let (Some(check), Some(root), Some(worktree)) = (check, root, worktree) else { return Ok(()) };
    if worktree == root {
        return Ok(());
    }
    let here = model::check::run(check, worktree);
    let main = model::check::run(check, root);
    if here == model::check::Outcome::Holds && main != model::check::Outcome::Holds {
        return Err(format!(
            "REFUSED: this check holds only in your worktree ('{}') and not in the main checkout ('{}') - the one \
             every check is judged against, by doctor and by the commit gates. Stored now, it would read as a false \
             memory there and block unrelated commits. Attach it once this change is merged into the main checkout; \
             until then, store the fact without the check (its falsifier still says what would prove it wrong).",
            worktree.display(),
            root.display()
        ));
    }
    Ok(())
}

/// One binding in the words a revise reply uses.
fn binding_words(binding: &Binding) -> String {
    match binding {
        Binding::Always => "always".to_string(),
        Binding::Moment(moment) => format!("moment {}", moment.as_str()),
        Binding::Target { kind, value } => format!("target {kind:?} {value}"),
    }
}

/// What a revise did to the binding list, for its reply: a call that gave `moments`, `targets`
/// or `always` replaces the whole list (`moments: []` removes every moment and, with no
/// `targets` given, every target too), and the reply says more than only "revised". `None` when
/// no binding field was given and nothing changed.
fn bindings_change_note(before: &[Binding], after: &[Binding], given: bool) -> Option<String> {
    let removed: Vec<String> = before.iter().filter(|b| !after.contains(b)).map(binding_words).collect();
    let added: Vec<String> = after.iter().filter(|b| !before.contains(b)).map(binding_words).collect();
    if !given && removed.is_empty() && added.is_empty() {
        return None;
    }
    let list = |words: Vec<String>| if words.is_empty() { "none".to_string() } else { words.join(", ") };
    let kept: Vec<String> = after.iter().filter(|b| before.contains(b)).map(binding_words).collect();
    let mut note = format!(" - bindings: kept [{}], removed [{}]", list(kept), list(removed));
    if !added.is_empty() {
        note.push_str(&format!(", added [{}]", list(added)));
    }
    note.push_str(" (a revise replaces only the kind it gives: moments for moments, targets for targets; the other kind is kept)");
    Some(note)
}

fn build_bindings(moments: &[String], targets: &[TargetArg], always: bool) -> Result<Vec<Binding>, String> {
    let mut bindings = Vec::new();
    for name in moments {
        bindings.push(model::gate::parse_moment(name).map_err(|e| e.to_string())?);
    }
    for t in targets {
        let kind = TargetKind::from_str(&t.kind).map_err(|e| e.to_string())?;
        bindings.push(Binding::Target { kind, value: t.value.clone() });
    }
    if always {
        bindings.push(Binding::Always);
    }
    Ok(bindings)
}

/// A revise, planned from the head it replaces: the item as it would be
/// written, and the baseline the field-preservation ground compares it with
/// (every deliberately cleared field blanked, and `tags` too on a deliberate
/// clear). The one place both `revise` and a replica's on-the-spot check
/// build a revised item, so the two can never judge different items.
struct RevisePlan {
    updated: Item,
    gate_existing: Item,
    tags_cleared: bool,
    /// Reason tags (`no-literal:...`) this revise dropped by itself because it
    /// hangs a check that refuses, for the reply to name.
    dropped_reasons: Vec<String>,
    /// The call names no field at all, only the id: `revise` then runs THOR's
    /// trial on the rule as it stands when no trial record counts for it yet.
    bare: bool,
}

fn plan_revise(existing: &Item, args: &ReviseArgs) -> Result<RevisePlan, String> {
    // EACH KIND OF BINDING IS REPLACED ON ITS OWN. A revise that gives `moments` replaces the
    // moments and keeps the targets; one that gives `targets` replaces the targets and keeps the
    // moments; an empty list removes that kind. The tool says "a field left unmentioned keeps its current
    // value", so giving one kind must never empty the other: a revise with `moments: []` on a
    // note with one target would leave it with no binding at all.
    let bindings = if args.moments.is_some() || args.targets.is_some() || args.always.is_some() {
        let given = build_bindings(args.moments.as_deref().unwrap_or(&[]), args.targets.as_deref().unwrap_or(&[]), false)
            .map_err(|e| format!("invalid binding: {e}"))?;
        let of_kind = |list: &[Binding], moments: bool| -> Vec<Binding> {
            list.iter().filter(|b| matches!(b, Binding::Moment(_)) == moments && **b != Binding::Always).cloned().collect()
        };
        let mut bindings = match args.moments {
            Some(_) => of_kind(&given, true),
            None => of_kind(&existing.bindings, true),
        };
        bindings.extend(match args.targets {
            Some(_) => of_kind(&given, false),
            None => of_kind(&existing.bindings, false),
        });
        // A revise that does not mention `always` KEEPS the pin: only an explicit
        // `always: false` (or the unpin tool) takes it off, and both pass the owner's rule.
        if args.always.unwrap_or_else(|| existing.bindings.contains(&Binding::Always)) {
            bindings.push(Binding::Always);
        }
        bindings
    } else {
        existing.bindings.clone()
    };
    // Each field below also records whether THIS call is what
    // cleared it - a deliberate clear (the flag, or an explicit
    // empty string), never merely omitted - so `cleared` (built
    // further down) can carry that intent to
    // the write gate. `model::gate::revise`'s field-preservation
    // check (ground 9) compares two finished `Item`s and cannot
    // tell "the caller forgot to mention this" from "the caller
    // asked to clear it": both end up as `existing.field.is_some
    // && updated.field.is_none`. The bool captured right here,
    // at the one place that still knows which it was, is what lets
    // `ClearedFields::baseline` (see `model::gate`) tell the gate
    // the difference without weakening it for anyone who never
    // asked for a clear at all - see that function's own doc
    // comment for the full reasoning, and this task's own report.
    // WHAT COUNTS AS A CLEAR, and why an empty string is not the only
    // spelling. The documented convention has always been "pass an
    // empty string to clear", and for a caller that can actually send
    // one - the JSON-RPC harness - it still works exactly as before.
    // For an ASSISTANT it never worked: measured six times on
    // An empty string does not survive the MCP call
    // layer, and bitten twice more since by
    // sessions that never found a way around it and gave up,
    // retracting the rule they meant to correct instead - see
    // `merge_clear_flag`'s own doc comment for the fix, the six
    // `clear_*` booleans on `ReviseArgs` that reach this server from
    // an assistant. Each field below merges its own flag with its own
    // raw argument FIRST, so everything from here down reads one
    // value exactly as it always read `args.<field>` - this match,
    // and the `is_clear` check beside it, never change. A
    // whitespace-only value still clears too, same as before: none of
    // these five fields has any use for a value made of spaces.
    let is_clear = |v: Option<&str>| matches!(v, Some(s) if s.trim().is_empty());
    let severity_arg =
        merge_clear_flag("severity", "clear_severity", args.severity.as_deref(), args.clear_severity)?;
    let severity = match severity_arg.as_deref() {
        None => existing.severity,
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(Severity::from_str(v).map_err(|e| format!("invalid 'severity': {e}"))?),
    };
    let severity_cleared = is_clear(severity_arg.as_deref());
    let project_arg =
        merge_clear_flag("project", "clear_project", args.project.as_deref(), args.clear_project)?;
    let project = match project_arg.as_deref() {
        None => existing.project.clone(),
        Some(p) if p.trim().is_empty() => None,
        Some(p) => Some(p.to_string()),
    };
    let project_cleared = is_clear(project_arg.as_deref());
    let expires_arg =
        merge_clear_flag("expires", "clear_expires", args.expires.as_deref(), args.clear_expires)?;
    let expires = match expires_arg.as_deref() {
        None => existing.expires.clone(),
        Some(e) if e.trim().is_empty() => None,
        Some(e) => Some(e.to_string()),
    };
    let expires_cleared = is_clear(expires_arg.as_deref());
    let key_arg = merge_clear_flag("key", "clear_key", args.key.as_deref(), args.clear_key)?;
    let key = match key_arg.as_deref() {
        None => existing.key.clone(),
        Some(k) if k.trim().is_empty() => None,
        Some(k) => Some(k.to_string()),
    };
    let key_cleared = is_clear(key_arg.as_deref());
    let falsifier_arg =
        merge_clear_flag("falsifier", "clear_falsifier", args.falsifier.as_deref(), args.clear_falsifier)?;
    let falsifier = match falsifier_arg.as_deref() {
        None => existing.falsifier.clone(),
        Some(f) if f.trim().is_empty() => None,
        Some(f) => Some(f.to_string()),
    };
    let falsifier_cleared = is_clear(falsifier_arg.as_deref());
    // Same "omit keeps, empty clears" convention as the five string
    // fields above, but `tags` is a LIST: `Option<Vec<String>>`
    // already tells "omitted" (`None`) apart from "given, but
    // deliberately empty" (`Some(vec![])`) without any string-trim
    // heuristic, because an empty JSON array survives the MCP call
    // layer exactly like a non-empty one - the transport quirk
    // `is_clear` works around for a bare empty string never applied
    // to a list. `model::gate::ClearedFields` (the six-field signal
    // `severity`/`project`/`expires`/`key`/`falsifier`/`check` use to
    // tell ground 9 a deliberate clear apart from a silent drop)
    // deliberately has no `tags` member - see that type's own doc
    // comment - so this stays a purely local MCP-layer signal: the
    // caller's intent is already fully captured in `args.tags`
    // itself, and `gate_existing` below is blanked by hand the same
    // way `ClearedFields::baseline` blanks its own six fields, for
    // the one field that type does not cover.
    let tags_cleared = matches!(args.tags.as_deref(), Some(t) if t.is_empty());
    // Same convention as every flat MCP check field: omitting
    // check_kind/check_path/check_literal/check_literals ALL FOUR
    // keeps the existing check untouched (mirrors `bindings` above -
    // nothing mentioned means nothing changes). check_literals is a
    // `Vec`, not an `Option`, so it has no way to say "given, but
    // deliberately empty" the way check_kind's "" does - an empty
    // check_literals is therefore treated exactly like an omitted
    // one here, consistent with how `gate::build_check` itself reads
    // an empty list for check_kind absent_all (see that function's
    // own doc comment). check_kind "" clears it, refused if
    // check_path/check_literal/check_literals are also given (a
    // self-contradictory request: clear AND set at once).
    // `clear_check` (see its own doc comment on `ReviseArgs` for the
    // defect it fixes) is folded into `check_kind` right here, before
    // any of that runs, so a caller that sends the flag is refused by
    // the exact same check_path/check_literal/check_literals branch
    // below, for the exact same reason. Anything else runs through
    // the same gate::build_check remember uses, replacing the check
    // wholesale.
    let check_kind_arg = if args.clear_check {
        if let Some(k) = args.check_kind.as_deref() {
            if !k.trim().is_empty() {
                return Err(format!(
                    "invalid 'check_kind': clear_check was true but check_kind was also \
                     given as {k:?} - give one or the other, never both"
                ));
            }
        }
        Some(String::new())
    } else {
        args.check_kind.clone()
    };
    let only_exempt = check_kind_arg.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
        && !args.check_exempt.is_empty();
    let check = if only_exempt {
        // Only the exemption was given: the trigger and the answers stay,
        // the exemption is replaced.
        match &existing.check {
            Some(model::item::Check::Requires { when, required, .. }) => {
                let mut literals = vec![when.clone()];
                literals.extend(required.iter().cloned());
                model::gate::build_check_exempt(Some("requires"), None, None, literals, args.check_exempt.clone())
                    .map_err(|e| format!("invalid check: {e}"))?
            }
            _ => {
                return Err(
                    "invalid check: check_exempt was given, but this item carries no requires check - only a requires check takes an exemption"
                        .to_string(),
                );
            }
        }
    } else if check_kind_arg.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
    {
        existing.check.clone()
    } else if check_kind_arg.as_deref() == Some("") {
        if args.check_path.is_some()
            || args.check_literal.is_some()
            || !args.check_literals.is_empty()
            || !args.check_exempt.is_empty()
        {
            return Err(
                "invalid check: the check was cleared (check_kind \"\" or clear_check) but \
                 check_path, check_literal or check_literals was also given - clearing a \
                 check takes none of them; drop them to clear the check, or give a real \
                 check_kind to replace it instead"
                    .to_string(),
            );
        }
        None
    } else {
        model::gate::build_check_exempt(
            check_kind_arg.as_deref(),
            args.check_path.clone(),
            args.check_literal.clone(),
            args.check_literals.clone(),
            args.check_exempt.clone(),
        )
        .map_err(|e| format!("invalid check: {e}"))?
    };
    let check_cleared = check_kind_arg.as_deref() == Some("");
    // Prefixed like every other refusal on this surface: a caller
    // that keys on "REFUSED" must not have to learn a second shape
    // just because the reason came from the edit modes.
    let text = edited_text(&existing.text, args).map_err(|e| format!("REFUSED: {e}"))?;
    let updated = Item {
        id: existing.id.clone(),
        kind: existing.kind,
        text,
        bindings,
        severity,
        project,
        tags: args.tags.clone().unwrap_or_else(|| existing.tags.clone()),
        expires,
        key,
        falsifier,
        check,
    };
    // `existing` itself is used by `model::store::revise` for
    // exactly one thing: the ground-9 comparison against `updated`
    // (the persisted body always comes from `updated` - see
    // `store::revise`'s own body). Handing it the CLEARED baseline
    // instead of the raw `existing` is what turns a field named
    // here into a legitimate drop, without touching `revise`
    // itself or its own unconditional protection for every field
    // NOT named - see `model::gate::ClearedFields` for why this is
    // sound and `model/src/gate.rs`'s own `cleared_fields` tests.
    let cleared = model::gate::ClearedFields {
        severity: severity_cleared,
        project: project_cleared,
        expires: expires_cleared,
        key: key_cleared,
        falsifier: falsifier_cleared,
        check: check_cleared,
    };
    let mut gate_existing = cleared.baseline(existing);
    // FIELD TEST 5 (D3): THOR's own "Hang it" line names a call with no tags
    // in it, and the gate refused that call whenever the rule carried a
    // `no-literal:` reason beside the check it was hanging (four of five first
    // tries). A call that hangs a check that refuses and leaves the tags alone
    // drops the reason itself - the check says the opposite - and says so.
    let mut updated = updated;
    let mut dropped_reasons: Vec<String> = Vec::new();
    let hangs_a_guard = updated.check != existing.check
        && updated.kind.can_fire()
        && (model::gate::is_refusing_check(updated.check.as_ref()) || matches!(updated.check, Some(model::item::Check::Contains { .. })));
    if args.tags.is_none() && hangs_a_guard {
        dropped_reasons = existing.tags.iter().filter(|t| model::gate::is_teeth_reason_tag(t)).cloned().collect();
        updated.tags.retain(|t| !dropped_reasons.contains(t));
        gate_existing.tags.retain(|t| !dropped_reasons.contains(t));
    }
    // `ClearedFields::baseline` above only knows the six fields it
    // was built for. `tags` never joined that type (see
    // `tags_cleared`'s own comment), so its baseline is blanked
    // right here instead, by the same reasoning: ground 9 in
    // `model::gate::revise` sees only `gate_existing`/`updated`, and
    // `store::revise` uses `gate_existing` for nothing but that one
    // comparison - the persisted body always comes from `updated`
    // (see `model::store::revise`'s own body) - so blanking `tags`
    // on a value that is never written keeps the check honest
    // without needing the model crate to know this call asked for a
    // deliberate clear.
    if tags_cleared {
        gate_existing.tags = Vec::new();
    }
    let bare = args.text.is_none()
        && args.append.is_none()
        && args.replace_from.is_none()
        && args.replace_to.is_none()
        && args.severity.is_none()
        && args.project.is_none()
        && args.tags.is_none()
        && args.expires.is_none()
        && args.key.is_none()
        && args.falsifier.is_none()
        && args.check_kind.is_none()
        && args.check_path.is_none()
        && args.check_literal.is_none()
        && args.check_literals.is_empty()
        && args.check_exempt.is_empty()
        && args.moments.is_none()
        && args.targets.is_none()
        && args.always.is_none()
        && !(args.clear_severity || args.clear_project || args.clear_expires || args.clear_key)
        && !(args.clear_falsifier || args.clear_check);
    Ok(RevisePlan { updated, gate_existing, tags_cleared, dropped_reasons, bare })
}

/// A remember call's item, exactly as `remember` writes it (before its
/// trial). The one place it is built, shared with a replica's on-the-spot
/// check.
fn remembered_item(args: &RememberArgs) -> Result<Item, String> {
    let kind = Kind::from_str(&args.kind).map_err(|e| format!("invalid 'kind': {e}"))?;
    let severity = match args.severity.as_deref() {
        None => None,
        Some(v) => Some(Severity::from_str(v).map_err(|e| format!("invalid 'severity': {e}"))?),
    };
    let bindings = build_bindings(&args.moments, &args.targets, args.always).map_err(|e| format!("invalid binding: {e}"))?;
    let check = model::gate::build_check_exempt(
        args.check_kind.as_deref(),
        args.check_path.clone(),
        args.check_literal.clone(),
        args.check_literals.clone(),
        args.check_exempt.clone(),
    )
    .map_err(|e| format!("invalid check: {e}"))?;
    Ok(Item {
        id: args.id.clone(),
        kind,
        text: args.text.clone(),
        bindings,
        severity,
        project: args.project.clone(),
        tags: args.tags.clone(),
        expires: args.expires.clone(),
        key: args.key.clone(),
        falsifier: args.falsifier.clone(),
        check,
    })
}

/// Whether `item` is an evaluation report filing.
fn is_evaluation_report(item: &Item) -> bool {
    item.kind == Kind::Report && item.tags.iter().any(|t| t == model::store::EVALUATION_REPORT_TAG)
}

/// A FILING THE INSTALLED CHECKER COULD NOT COUNT, REFUSED BEFORE IT IS WRITTEN
/// A tool server renders the report's machine section in
/// its own renderer revision, and the checker the Stop hook runs
/// (`serve.exe`) compares it byte for byte with its own. When the two differ -
/// this tool server was loaded before the programs were replaced and Claude
/// has not restarted since - the report is on file and dead. `checker_version`
/// reads the installed checker's `--version` line; nothing is refused when it
/// cannot (`serve::eval_filing::checker_skew_refusal`). Only a NEW filing (a
/// remember): a revise of a filed report keeps its machine block as it was.
fn refuse_a_filing_the_checker_would_not_count(item: &Item, checker_version: impl FnOnce() -> Option<String>) -> Result<(), String> {
    if !is_evaluation_report(item) {
        return Ok(());
    }
    match serve::eval_filing::checker_skew_refusal(
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV,
        checker_version().as_deref(),
    ) {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

/// When this tool server started (unix seconds), noted once by `main` before
/// anything else. Unset (a test, an embedding) means "unknown". Written beside the
/// memory with this build's report formats (`note_build`).
static STARTED_UNIX: std::sync::OnceLock<i64> = std::sync::OnceLock::new();

/// Notes the start of this tool server. The first call wins.
pub fn note_start() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let _ = STARTED_UNIX.set(now);
}

/// Records, beside the memory, which machine-section renderer and filing format this
/// tool server files with, under its session: the Stop reads it to tell a session
/// that only runs an older build (a report still counts) from one whose reports would
/// be dead (`serve::eval_filing::tool_server_stale`).
pub fn note_build(db: &std::path::Path) {
    let session = std::env::var("CLAUDE_CODE_SESSION_ID").unwrap_or_default();
    serve::eval_filing::note_tool_server_build(
        db,
        &session,
        STARTED_UNIX.get().copied().unwrap_or(0),
        model::gate::MACHINE_RENDERER_REV,
        model::gate::FILING_FORMAT_REV,
    );
}

/// The installed checker's `--version` output, from the folder this tool
/// server itself was started from (the installer puts every program there).
fn installed_checker_version() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    serve::eval_filing::installed_checker_version(exe.parent()?)
}

/// The on-the-spot refusal of a REVISE that would turn an item into an
/// evaluation report at a replica (F13). A copy's weekly-check report is filed
/// NEW with remember: the copy's Stop attests that one from the session's
/// transcript (`serve::copy_eval`), and nothing attests a revise.
const REPLICA_EVALUATION_REFUSAL: &str = "REFUSED: a weekly-check report is filed with remember (kind report, tag \
evaluation-report), in the session that ran the check - a revise cannot turn an existing item into one from a replica. \
Nothing was queued.";

/// What a replica adds to the 'queued' reply of a weekly-check report.
/// What every writing tool answers when the memory it serves is a read-only
/// copy (a laptop's): nothing is written there.
const READ_ONLY_COPY_LINE: &str = "This memory is a read-only copy of another computer's memory, so nothing was saved here. Notes are saved on the main computer: say it again in a session there, and it shows up here after the next refresh.";

const REPLICA_EVALUATION_HINT: &str = " This is a weekly-check report: it counts once the main machine has its proof. When \
this turn ends, THOR checks the filing against the session's own transcript and hands you one more call to make (a note \
tagged copy-attestation, with the text copied exactly); the report is then applied on the next drain.";

/// A REPLICA JUDGES WHAT IT CAN, ON THE SPOT (F13). A replica queues a write
/// for the main machine, and a refusal there reaches only the drain's report
/// (and doctor), never the session that wrote it. So every ground that needs
/// no working copy runs here first and refuses right away: an evaluation
/// report filing (it can only be attested on the main machine), a reserved
/// id, a `teeth:` label, and the whole pure write gate - A4 (a check whose
/// literal the text does not name) and the note track included. The trial
/// itself needs the working copy, so it still runs at the drain.
fn replica_refusal_for_remember(store: &EventStore, args: &RememberArgs) -> Result<(), String> {
    refuse_a_forged_teeth_tag(&args.id, &args.tags)?;
    refuse_an_open_point_tag(&args.tags, None)?;
    refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
    let item = remembered_item(args)?;
    model::store::fence(store, ACTOR.into(), &item.id).map_err(|e| format!("REFUSED: {e}"))?;
    // A copy's proof of its weekly check travels as a note (`serve::copy_eval`):
    // one that was changed on the way could never be counted, so it is refused
    // here, while the session can still repeat the call.
    if item.kind == Kind::Report && item.tags.iter().any(|t| t == serve::copy_eval::ATTESTATION_TAG) {
        serve::copy_eval::check_attestation_note(&item.id, item.project.as_deref(), &item.text)?;
    }
    let root = model::store::project_root_for(store, item.project.as_deref());
    model::gate::with_project_root(root, || model::gate::declare(&normalized_item(&item))).map_err(|r| gate_refusal(r, store))
}

/// `replica_refusal_for_remember`, for a revise: judged against the
/// replica's own copy of the item, when it has one (a write it has not seen
/// yet is left to the drain), including the widened weakenings and A4.
fn replica_refusal_for_revise(store: &EventStore, args: &ReviseArgs) -> Result<(), String> {
    refuse_a_forged_teeth_tag(&args.id, args.tags.as_deref().unwrap_or(&[]))?;
    refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
    refuse_a_short_confirmation(store, args)?;
    model::store::fence(store, ACTOR.into(), &args.id).map_err(|e| format!("REFUSED: {e}"))?;
    let Ok(existing) = model::store::show(store, &args.id) else { return Ok(()) };
    refuse_an_open_point_tag(args.tags.as_deref().unwrap_or(&[]), Some(&existing))?;
    let plan = plan_revise(&existing, args)?;
    if is_evaluation_report(&plan.updated) && (!is_evaluation_report(&existing) || existing.project != plan.updated.project) {
        return Err(REPLICA_EVALUATION_REFUSAL.to_string());
    }
    // Judged without THOR's own label, exactly as `revise` judges it.
    let unlabelled = |item: &Item| {
        let mut out = normalized_item(item);
        out.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
        out
    };
    let (before, updated) = (normalized_item(&existing), unlabelled(&plan.updated));
    // The same project-root test `remember` makes, so a file at the top of the
    // project's folder is as good an anchor here as there.
    let root = model::store::project_root_for(store, updated.project.as_deref());
    model::gate::with_project_root(root, || {
        model::gate::revise_refusals(&unlabelled(&plan.gate_existing), &before, &updated, args.because.as_deref(), true)
    })
    .map_err(|r| gate_refusal(r, store))
}

/// The refusal for a pin the owner did not ask for in his own words (nothing was written).
fn owner_pin_refusal(id: &str, quoted: &str, record_hint: &str) -> String {
    let unwitnessed = if serve::order_earlier::quote_candidates(quoted).is_empty() {
        ""
    } else {
        " The words you quoted are not one whole message of the last two the owner typed (this turn's or the one before) that names this note (a piece of it, a message about something else, a helper's text and your own text do not count)."
    };
    let unwitnessed = format!("{unwitnessed}{record_hint}");
    format!(
        "REFUSED: nothing was changed. '{id}' would be pinned, which brings it into every conversation, and that start block is the owner's: only he decides what goes in it.{unwitnessed} Ask the owner in one plain sentence whether this has to come along in every conversation (name the note's id '{id}' in your question). When he has said yes in one of his last two messages, repeat the call with `because` holding his whole message between double quotes. If it only matters for one subject, leave Always out and bind the note to its project (a binding of kind project) instead."
    )
}

/// THE TWO PIN RULES' WAYS OUT, settled before anything is tried or
/// written. The start block is for rules that hold in every conversation:
///
/// - a write that ADDS `Always` to a rule that names a place is refused unless `because` (at least
///   20 characters) says why it must hold in every conversation; the pin is then written with
///   `PIN_PLACE_REASON_TAG`, the reason is in the item's history and doctor lists it;
/// - a pin that would not fit the full block is refused unless `because` quotes, between double
///   quotes, one whole message the owner typed in one of his last two messages about this note (the hook leaves its
///   witness record, `serve::unpin_gate`, the same check an unpin by the owner's go uses); the pin
///   is then written as an overflow pin (`OVERFLOW_PIN_TAG`), delivered at the first prompt of each
///   context instead of in the block, as far as that second budget goes.
///
/// A pin that already stands is never touched; only the tags it carried stay. A caller's own
/// copies of the two tags are dropped: only this function adds them, after the check. The gate in
/// `model::store::capacity` then judges the item with the tags it carries.
fn settle_pin_exceptions(
    store: &EventStore,
    existing: Option<&Item>,
    updated: &mut Item,
    because: Option<&str>,
    session: Option<&str>,
) -> Result<(), String> {
    use model::store::{PinBlock, OVERFLOW_PIN_TAG, PIN_PLACE_REASON_TAG};
    let markers = [PIN_PLACE_REASON_TAG, OVERFLOW_PIN_TAG];
    // Not pinned: the markers are inert (a take-down keeps the tags the plan carried).
    if !serve::unpin_gate::is_pinned(&updated.bindings) {
        return Ok(());
    }
    updated.tags.retain(|t| !markers.contains(&t.as_str()));
    if let Some(existing) = existing.filter(|e| serve::unpin_gate::is_pinned(&e.bindings)) {
        updated.tags.extend(existing.tags.iter().filter(|t| markers.contains(&t.as_str())).cloned());
        return Ok(());
    }
    // A remember under the id of a live note is refused by the write itself, with its own words.
    if existing.is_none() && model::store::show(store, &updated.id).is_ok() {
        return Ok(());
    }
    let reason = because.map(str::trim).unwrap_or_default();
    let refused = |refusal| format!("REFUSED: {}", model::store::WriteError::Refused(refusal));
    // THE START BLOCK IS THE OWNER'S: a pin is added only on his own go, the very
    // check an unpin on his words uses. His quoted message is also the reason the place rule asks.
    let owner_go = store
        .path()
        .as_deref()
        .is_some_and(|db| serve::unpin_gate::owner_go_recorded(db, &updated.id, reason, session, serve::time::now_unix()));
    // Test fixtures only (never compiled into the program): a reason that starts with this word
    // stands for an owner's go that was witnessed.
    // The overflow pin below still asks for a real one.
    let real_go = owner_go;
    #[cfg(test)]
    let owner_go = owner_go || reason.starts_with("fixture:");
    if !owner_go {
        let hint = serve::prompt_record::empty_record_hint(store.path().as_deref(), session);
        return Err(owner_pin_refusal(&updated.id, reason, &hint));
    }
    for _ in 0..3 {
        match model::store::pin_block(store, updated) {
            None => return Ok(()),
            Some(PinBlock::PlaceBound(refusal)) => {
                if reason.chars().count() < 20 {
                    return Err(refused(refusal));
                }
                updated.tags.push(PIN_PLACE_REASON_TAG.to_string());
            }
            Some(PinBlock::Full { refusal, overflow: false }) => {
                if !real_go {
                    return Err(refused(refusal));
                }
                updated.tags.push(OVERFLOW_PIN_TAG.to_string());
            }
            Some(PinBlock::Full { refusal, overflow: true }) => return Err(refused(refusal)),
        }
    }
    Ok(())
}

/// Write a pin or unpin: the binding change goes through the same gate and
/// the same trial as any revise (it changes what a trial tries: the reach of
/// the rule), and lands with the trial's record.
// Each argument is a different input of one operation, passed as they are by its 2 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
fn write_binding_change(
    store: &mut EventStore,
    corpus: &Mutex<Option<serve::legit::Corpus>>,
    session: &serve::teeth::SessionCtx,
    existing: &Item,
    updated: &Item,
    because: Option<&str>,
    verb: &str,
    stamp: &Stamp,
    unpin: Option<model::store::UnpinStamp>,
) -> Result<String, String> {
    let mut att = stamp.att();
    att.unpin = unpin;
    refuse_a_side_door_on_a_frozen_item(store, &existing.id, &att)?;
    let root = model::store::project_root_for(store, updated.project.as_deref());
    model::gate::with_project_root(root, || model::gate::revise(&normalized_item(existing), &normalized_item(updated)))
        .map_err(|r| format!("REFUSED: {}", model::store::WriteError::Refused(r)))?;
    let (written, record, notes, trial_because) = match run_trial(
        store,
        corpus,
        session,
        updated,
        Some(existing),
        because,
        &serve::teeth::Disputes::default(),
        false,
    ) {
        serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
        serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt, None),
        serve::teeth::WriteTrial::Tried { item, record, receipt, because, .. } => (item, Some(*record), receipt, because),
    };
    let mut baseline = existing.clone();
    baseline.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
    if written.check.is_none() {
        baseline.check = None;
    }
    let because = because.map(str::to_string).or(trial_because);
    match model::store::revise_tried_scoped(
        store,
        stamp.column(),
        LINEAGE_ID,
        ACTOR,
        &baseline,
        &written,
        existing,
        because.as_deref(),
        None,
        record.as_ref(),
        None,
        Some(&att),
    ) {
        Ok(event) => {
            let mut out = format!("{verb} '{}' (event seq {})", written.id, event.seq);
            for line in notes {
                out.push_str(&format!("\n  note: {line}"));
            }
            Ok(out)
        }
        Err(e) => Err(format!("REFUSED: {e}")),
    }
}


// The four flat MCP check fields (check_kind/check_path/check_literal/
// check_literals) are turned into `model::item::Check` by
// `model::gate::build_check` - the one shared home this crate and
// `model/src/bin/model.rs`'s CLI both call, so the two tools can never
// disagree about which combinations are valid. check_literals (the absent_all set
// form) goes through that same function too, never a second copy of its
// argument-shape rules. On `revise`, the "omit everything keeps the
// existing check" and "check_kind '' clears it" rules stay handled ONE LEVEL
// UP, in `revise` itself, exactly the way
// `severity`/`project`/`expires`/`key`/`falsifier` handle their own
// "omit keeps, empty string clears" convention outside any shared parser -
// `gate::build_check` never sees either case.
//
// check_literal (singular) and check_literals (plural) are two SEPARATE
// fields rather than one field carrying a delimiter, and this is why a set
// never needed a delimiter design at all: an MCP tool argument is already a
// typed JSON value, so "a set of literals" is simply a JSON array - no
// syntax for an agent to get right, and no punctuation character (these
// literals are themselves punctuation, e.g. an em dash or an ellipsis) can
// ever collide with a separator that does not exist. See `gate::build_check`'s
// own doc comment for the full reasoning, including the CLI side's
// equivalent (a repeatable `--check-literals` flag, for the same reason).

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RememberArgs {
    /// Caller-chosen id, kept forever. Pick something short, stable and
    /// grep-able (e.g. "no-force-push-main"), not a sentence.
    pub id: String,
    /// One of: rule, orientation, report, lookup, chunk.
    pub kind: String,
    /// The fact itself. A Rule/Orientation is refused past 300 characters -
    /// move reasoning into a Report instead of lengthening this.
    pub text: String,
    /// One of: irreversible, costly, house_style. Meaningless (and refused
    /// as a binding target would be) on a Report/Lookup/Chunk.
    #[serde(default)]
    pub severity: Option<String>,
    /// Project this item belongs to. Omit for a global, cross-project item.
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default, deserialize_with = "tags_list")]
    pub tags: Vec<String>,
    /// ISO-8601 date. Only a Report may carry this - a Rule, Orientation,
    /// Lookup or Chunk with an expiry is refused (they last until revised).
    #[serde(default)]
    pub expires: Option<String>,
    /// Required for a Lookup: the exact key a future `lookup` call names to
    /// get this item back. Meaningless for the other four kinds.
    #[serde(default)]
    pub key: Option<String>,
    /// What observation would prove this fact wrong, one sentence. Required
    /// for a Rule or Orientation - they never expire, so this is the only
    /// thing that ever names when one has gone stale.
    #[serde(default)]
    pub falsifier: Option<String>,
    /// One of: path_exists, contains, absent, absent_all, forbidden, requires. An optional
    /// machine-runnable check, alongside (never instead of) falsifier - only a Rule/Orientation may
    /// carry one, and only while it currently HOLDS can it block a write. Every kind except
    /// forbidden needs check_path; path_exists refuses check_literal/check_literals;
    /// contains/absent/requires need one of them; absent_all/forbidden need check_literals.
    /// requires catches something FORGOTTEN rather than written - see server instructions. Omit all
    /// four check_* fields for no check at all.
    #[serde(default)]
    pub check_kind: Option<String>,
    /// The exact file this check inspects, relative to the checker's root - or, for
    /// contains/absent/absent_all only, a DIRECTORY: every regular file directly inside it, never
    /// one in a subdirectory. Use the directory form when one fact spans more than one file there
    /// (e.g. a setting duplicated across two config files). Required with every check_kind except
    /// forbidden, which carries no path at all and is refused if one is given.
    #[serde(default)]
    pub check_path: Option<String>,
    /// The exact literal a "contains" or "absent" check_kind looks for.
    /// Refused together with "path_exists", or together with check_literals;
    /// required with "contains"/"absent".
    #[serde(default)]
    pub check_literal: Option<String>,
    /// A SET of literals to forbid together, for check_kind absent_all (in one file) or forbidden
    /// (everywhere, no file). One rule forbidding several things at once (e.g. every banned
    /// punctuation character) is ONE item with a set here, never several near-identical items each
    /// forbidding one literal. Each literal is its own array entry, never joined into one delimited
    /// string. Refused together with check_literal, refused empty, and refused with any other
    /// check_kind except requires, which takes the trigger first - one of this item's own command
    /// bindings, or a specific literal inside the bound command such as "-p my-dev" in an ssh call -
    /// then every answer that satisfies it.
    #[serde(default, deserialize_with = "check_literals_list")]
    pub check_literals: Vec<String>,
    /// Only for check_kind requires: calls of a TOOL that pass the rule without its answer. Each entry is
    /// "field=value", a top-level input field of the tool and the one value it may hold (for example
    /// "to=me@example.test"); "field=" alone means that field must be absent or empty. A call is exempt when
    /// every value it gives for every field named here is one of that field's listed values, and at least one
    /// field with a listed value is present; values compare trimmed and without regard to case, whole value
    /// only. A shell command is never exempt. Every value must be named in the rule's own text. Adding or
    /// widening one on a rule that needs the owner's go needs the owner's whole message in `because`.
    #[serde(default, deserialize_with = "check_exempt_list")]
    pub check_exempt: Vec<String>,
    /// Action names this item fires on (repeatable), e.g. ["push"]. Only a Rule/Orientation may
    /// bind to a moment. The ones that actually fire are derived from a real command or file path
    /// (publish, commit, push, deploy and the rest - see intent::from_command/from_path), plus
    /// remember itself. answer and claim_done are refused on a NEW binding: nothing produces either
    /// yet, so a rule bound only to one would store cleanly and never fire.
    #[serde(default, deserialize_with = "moments_list")]
    pub moments: Vec<String>,
    /// Exact targets this item fires on (repeatable). Only a Rule/Orientation
    /// may bind to a target; the value must be the real path/command/etc,
    /// never a glob and never a bare role name.
    #[serde(default, deserialize_with = "targets_list")]
    pub targets: Vec<TargetArg>,
    /// Bind this item to the pinned Always layer (served in full at every
    /// session start). Only a Rule/Orientation may set this, and only on the
    /// owner's own go: `because` must quote his whole message between double
    /// quotes (ask him first; name this note's id in your question). A subject's
    /// note is bound to its project instead (a target of kind project).
    #[serde(default, deserialize_with = "always_flag")]
    pub always: bool,
    /// THE OWNER JUST NAMED A NEW COLLECTION - repeat that name here exactly as he gave it, and it
    /// will be opened. The only way an unopened collection can be written to: nothing existing fit,
    /// you showed him the refusal (it lists both lanes), you asked, and he answered with a name.
    /// Never fill this in on your own judgement or to get past a refusal. Must match the project
    /// (or key) on this same call, or the write is refused anyway.
    #[serde(default)]
    pub new_collection_named_by_owner: Option<String>,
    /// REQUIRED with legitimate_calls, may_change or accept_refusing, and never needed otherwise:
    /// one sentence of at least 20 characters saying WHY the named span may change, or why the
    /// call is legitimate, while the rule stays true. It is kept in this item's history and shown
    /// to the owner at the next evaluation. First try to hang a check on the literal that IS the
    /// rule's subject; dispute only an incidental span.
    #[serde(default)]
    pub because: Option<String>,
    /// ONLY after a refusal said THOR built a tooth from this rule's own text and it bites: a real,
    /// whole call you name as LEGITIMATE although that tooth refuses it - e.g. ["git push
    /// --force-with-lease origin main"] for a rule whose text names `--force`. It must reach the
    /// tooth's command, be refused by it, differ from the forbidden form THOR built itself, and
    /// carry something beyond the command and the literal. Then the rule is stored as a note by
    /// dispute, which doctor lists for the owner. Needs `because`. Leave it out otherwise.
    #[serde(default, deserialize_with = "legitimate_calls_list")]
    pub legitimate_calls: Vec<String>,
    /// ONLY after a refusal said THOR derived a contains check from this rule's text and a file: the
    /// span you name as one that MAY CHANGE in that file - e.g. ["version"] for a rule that names
    /// the version line of package.json. It must be exactly the derived check's literal. Then the
    /// rule is stored as a note by dispute, which doctor lists for the owner. Needs `because`. Leave it out otherwise.
    #[serde(default, deserialize_with = "may_change_list")]
    pub may_change: Vec<String>,
    /// ONLY after a refusal said your check would refuse most of the real calls it reaches: one of
    /// the calls it listed, named because refusing it IS the intent - e.g. ["git push origin main"]
    /// for a "never push this repository until the owner says so" ban. The rule stays on the rule
    /// track, and doctor lists every rule kept this way. Needs `because`. Otherwise narrow the check instead.
    #[serde(default, deserialize_with = "accept_refusing_list")]
    pub accept_refusing: Vec<String>,
}

/// `Default` is derived on purpose. A field added here would otherwise break
/// every exhaustive struct literal in the crate's own tests at once - eleven
/// of them the last time - which makes a small extension look expensive and
/// pushes it into never happening. A literal that spells out only what it
/// cares about and ends in `..Default::default()` does not care what is
/// added later.
#[derive(Deserialize, Serialize, schemars::JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct ReviseArgs {
    /// The id of the existing item to correct.
    pub id: String,
    /// New text, replacing the whole body. Omit to keep the current text
    /// unchanged. For a SMALL correction to a long item, prefer `append` or
    /// `replace_from`/`replace_to` below - retyping a 290-character rule to
    /// fix one word is friction on exactly the maintenance this memory needs
    /// most, and it is the reason corrections get skipped.
    #[serde(default)]
    pub text: Option<String>,
    /// Add this to the END of the current text, with one space between.
    /// Refused together with `text` (say what the body is, or say what to add
    /// to it, never both). The result still goes through the whole gate, so a
    /// 300-character limit is enforced on what comes out, not on what you
    /// typed.
    #[serde(default)]
    pub append: Option<String>,
    /// Replace the FIRST occurrence of this substring in the current text
    /// with `replace_to`. Refused unless `replace_to` is given too, refused
    /// together with `text`, and refused when the substring is not actually
    /// in the current text - a silent no-op would report success while
    /// changing nothing.
    #[serde(default)]
    pub replace_from: Option<String>,
    /// What `replace_from` becomes. Pass an empty string to delete the
    /// substring.
    #[serde(default)]
    pub replace_to: Option<String>,
    /// One of: irreversible, costly, house_style. Omit to keep the current
    /// value; pass "" to clear it (see `clear_severity` below for the
    /// spelling of a clear that actually reaches this server from an
    /// assistant).
    #[serde(default)]
    pub severity: Option<String>,
    /// Set true to clear severity - the same clear `severity: ""` above
    /// documents, run through the identical code path, never a second
    /// mechanism. Why: bitten twice (and
    /// An assistant's tool-call layer drops an empty-string
    /// argument before it ever reaches this server (the field arrives as
    /// though it was never mentioned, or the call itself is rejected before
    /// that), and a literal '""' arrives as two quote characters, not an
    /// empty value - so the one documented way to clear a field was never
    /// actually reachable from an assistant. Both sessions gave up,
    /// retracted the rule and stored a fresh one with no check, silently
    /// losing its history. This flag is the one that works from an
    /// assistant; the empty string above still works for a caller that can
    /// send one (the JSON-RPC harness). Refused, naming the conflict, if
    /// `severity` is ALSO given here as a real, non-empty value - say one or
    /// the other, never both.
    #[serde(default)]
    pub clear_severity: bool,
    /// Omit to keep the current project; pass "" to make it global (see
    /// `clear_project` below for the spelling that reaches this server from
    /// an assistant).
    #[serde(default)]
    pub project: Option<String>,
    /// Set true to clear project (make it global) - same fix and convention
    /// as `clear_severity` above. Refused, naming the conflict, if `project`
    /// is also given here as a real, non-empty value.
    #[serde(default)]
    pub clear_project: bool,
    /// Replaces the whole tag list. Omit to keep the current tags; pass an empty list to clear them
    /// on purpose - the same omit-keeps/empty-clears convention as
    /// severity/project/expires/key/falsifier, spelled with a list: omitted means unmentioned, an
    /// empty array means deliberately cleared, a real list replaces the whole set.
    #[serde(default, deserialize_with = "tags_option")]
    pub tags: Option<Vec<String>>,
    /// Omit to keep the current expiry; pass "" to clear it (see
    /// `clear_expires` below for the spelling that reaches this server from
    /// an assistant).
    #[serde(default)]
    pub expires: Option<String>,
    /// Set true to clear expires - same fix and convention as
    /// `clear_severity` above. Refused, naming the conflict, if `expires` is
    /// also given here as a real, non-empty value.
    #[serde(default)]
    pub clear_expires: bool,
    /// Omit to keep the current key; pass "" to clear it (see `clear_key`
    /// below for the spelling that reaches this server from an assistant).
    #[serde(default)]
    pub key: Option<String>,
    /// Set true to clear key - same fix and convention as `clear_severity`
    /// above. Refused, naming the conflict, if `key` is also given here as a
    /// real, non-empty value.
    #[serde(default)]
    pub clear_key: bool,
    /// Omit to keep the current falsifier; pass "" to clear it (a Rule or
    /// Orientation left with none is refused, same as at creation - see
    /// `clear_falsifier` below for the spelling that reaches this server
    /// from an assistant).
    #[serde(default)]
    pub falsifier: Option<String>,
    /// Set true to clear falsifier - same fix and convention as
    /// `clear_severity` above (still refused outright on a Rule/Orientation,
    /// same as `falsifier: ""` above, by the same ground that guards
    /// creation). Refused, naming the conflict, if `falsifier` is also given
    /// here as a real, non-empty value.
    #[serde(default)]
    pub clear_falsifier: bool,
    /// One of: path_exists, contains, absent, absent_all, forbidden, requires. Omit all four
    /// check_* fields to keep the current check untouched; pass check_kind as "" to clear it
    /// (refused if check_path/check_literal/check_literals is also given) - see `clear_check`
    /// below for the spelling that reaches this server from an assistant. Give check_kind plus
    /// whichever of check_path/check_literal/check_literals the kind takes, together, to replace
    /// the check wholesale - see RememberArgs' own check_kind note for what each kind needs and
    /// which to prefer.
    #[serde(default)]
    pub check_kind: Option<String>,
    /// See check_kind's own note on the omit/clear/replace convention, and
    /// RememberArgs' own note on check_path for the directory shape
    /// contains/absent/absent_all also accept (every regular file DIRECTLY
    /// inside it, never a subdirectory). Refused outright if check_kind is
    /// "forbidden" - that kind carries no path at all.
    #[serde(default)]
    pub check_path: Option<String>,
    /// See check_kind's own note on the omit/clear/replace convention.
    #[serde(default)]
    pub check_literal: Option<String>,
    /// The set form of check_literal, for check_kind absent_all or forbidden - see RememberArgs'
    /// own note on why this is a repeatable field rather than a delimited string. Same
    /// omit/clear/replace convention as check_kind: an empty list here reads the same as omitting
    /// it, since a list has no separate way to say 'given, but deliberately empty'.
    #[serde(default, deserialize_with = "check_literals_list")]
    pub check_literals: Vec<String>,
    /// Only for check_kind requires: calls of a TOOL that pass the rule without its answer. Each entry is
    /// "field=value", a top-level input field of the tool and the one value it may hold (for example
    /// "to=me@example.test"); "field=" alone means that field must be absent or empty. A call is exempt when
    /// every value it gives for every field named here is one of that field's listed values, and at least one
    /// field with a listed value is present; values compare trimmed and without regard to case, whole value
    /// only. A shell command is never exempt. Every value must be named in the rule's own text. Adding or
    /// widening one on a rule that needs the owner's go needs the owner's whole message in `because`. On a revise, giving only check_exempt keeps the rule's trigger and answers and replaces
    /// the exemption; to drop it, repeat check_kind and check_literals without check_exempt.
    #[serde(default, deserialize_with = "check_exempt_list")]
    pub check_exempt: Vec<String>,
    /// Set true to clear the check - the same clear `check_kind: ""` above
    /// documents, same fix and convention as `clear_severity`'s own doc
    /// comment (see there for the defect and the evidence). Refused, naming
    /// the conflict, together with a non-empty check_kind, or with
    /// check_path/check_literal/check_literals - clearing takes none of the
    /// four; give a real check_kind (plus whatever it needs) to replace the
    /// check instead.
    #[serde(default)]
    pub clear_check: bool,
    /// Replaces the moment bindings, and only those: the target bindings stay
    /// as they are unless `targets` is given too. An empty list removes every
    /// moment. When neither is given, the existing bindings are kept
    /// untouched. A pinned note STAYS pinned unless
    /// `always` says false: the pin comes down only by `always: false` or the
    /// unpin tool, and both pass the owner's unpin rule. See
    /// RememberArgs' own note on which moments actually fire - a NEW answer/
    /// claim_done binding is refused here too, though one the item already
    /// carried stays correctable.
    #[serde(default, deserialize_with = "moments_option")]
    pub moments: Option<Vec<String>>,
    /// Replaces the target bindings, and only those: the moment bindings stay
    /// as they are unless `moments` is given too. An empty list removes every
    /// target.
    #[serde(default, deserialize_with = "targets_option")]
    pub targets: Option<Vec<TargetArg>>,
    /// Replaces whether this item is bound Always - see `moments`' own note.
    #[serde(default, deserialize_with = "always_option")]
    pub always: Option<bool>,
    /// THE OWNER JUST NAMED A NEW COLLECTION - repeat that name here, exactly
    /// as he gave it. Same field, same rule and same one flow as on remember:
    /// only after nothing fitted, you showed him the refusal and he answered
    /// with a name. It must match the project (or key) this call files the
    /// item under.
    #[serde(default)]
    pub new_collection_named_by_owner: Option<String>,
    /// Required when this revise WEAKENS a Rule/Orientation: clearing or
    /// changing its check, lowering or clearing severity, removing a binding
    /// (a command, path or dir anchor on any rule; any binding on one that
    /// carries a check or is marked expensive), narrowing scope from global
    /// to one project, taking a fragment THOR builds teeth from (a backtick
    /// span, a quoted call, a flag or a path) out of its text, or moving it
    /// off the rule track. Say in one sentence why - it is written into this
    /// item's own history (see `history`), the same way retract's reason is,
    /// so the owner can read later why a rule lost its teeth. Blank or
    /// missing on one of those is refused outright. Accepted and stored on
    /// any other revise too, but never required for one - except that a revise
    /// naming legitimate_calls, may_change or accept_refusing always needs it:
    /// at least 20 characters saying why the span may change or the call is
    /// legitimate while the rule stays true.
    #[serde(default)]
    pub because: Option<String>,
    /// ONLY after a refusal said THOR built a tooth from this rule's own text and it bites: a real,
    /// whole call you name as LEGITIMATE although that tooth refuses it - e.g. ["git push
    /// --force-with-lease origin main"] for a rule whose text names `--force`. It must reach the
    /// tooth's command, be refused by it, differ from the forbidden form THOR built itself, and
    /// carry something beyond the command and the literal. Then the rule is stored as a note by
    /// dispute, which doctor lists for the owner. Needs `because`. Leave it out otherwise.
    #[serde(default, deserialize_with = "legitimate_calls_list")]
    pub legitimate_calls: Vec<String>,
    /// ONLY after a refusal said THOR derived a contains check from this rule's text and a file: the
    /// span you name as one that MAY CHANGE in that file - e.g. ["version"] for a rule that names
    /// the version line of package.json. It must be exactly the derived check's literal. Then the
    /// rule is stored as a note by dispute, which doctor lists for the owner. Needs `because`. Leave it out otherwise.
    #[serde(default, deserialize_with = "may_change_list")]
    pub may_change: Vec<String>,
    /// ONLY after a refusal said your check would refuse most of the real calls it reaches: one of
    /// the calls it listed, named because refusing it IS the intent - e.g. ["git push origin main"]
    /// for a "never push this repository until the owner says so" ban. The rule stays on the rule
    /// track, and doctor lists every rule kept this way. Needs `because`. Otherwise narrow the check instead.
    #[serde(default, deserialize_with = "accept_refusing_list")]
    pub accept_refusing: Vec<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct PinArgs {
    /// The id to pin (add the Always binding to it).
    pub id: String,
    /// Only when the pin would otherwise be refused. A rule bound to a place (a file, command, ...) is
    /// pinned only with a reason here: one sentence of at least 20 characters saying why it must hold
    /// in EVERY conversation (kept in the note's history; doctor lists every pin kept this way). A
    /// pin that would not fit the full start block is written, as an overflow pin delivered at the
    /// first prompt instead, only when the OWNER said yes: put his whole message here between double
    /// quotes (the note's id must stand in it or in your message right before it).
    #[serde(default)]
    pub because: Option<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct UnpinArgs {
    /// The id to unpin (remove the Always binding from it).
    pub id: String,
    /// Why, in one sentence of at least 20 characters: that the note is proven
    /// out of date, has no use any more and cannot be replaced by a corrected
    /// text. Kept in the note's history. When the OWNER asked for the unpin, put
    /// his whole message here between double quotes.
    #[serde(default)]
    pub because: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct GetArgs {
    /// The id to show.
    pub id: String,
    /// true also shows where the item fired recently in THIS session (newest
    /// first, at most 10 firings): when, and the command or file it fired on.
    /// What an evaluation judges a verdict by.
    #[serde(default)]
    pub fired: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookupArgs {
    /// Free-text search over every live item's text, tags and id, any project,
    /// archive kinds (Report/Chunk) included - never a Lookup item (those
    /// answer only to their own `key`, see below).
    #[serde(default)]
    pub query: Option<String>,
    /// One scope, by name, as the catalogue lists it. On its own it opens that
    /// scope: every item filed under it, one line each, complete. Together with
    /// `query` it narrows that search to this scope alone.
    #[serde(default)]
    pub scope: Option<String>,
    /// An exact Lookup key. When given, this is the ONLY parameter used -
    /// `query`, `scope` and `kind` are all ignored - and only a real Lookup
    /// item can ever answer it.
    #[serde(default)]
    pub key: Option<String>,
    /// Narrow a search to one kind: rule, orientation, report or chunk -
    /// case-insensitive, and an obvious plural ("rules") is accepted too.
    /// Applied AFTER the search has already run and AFTER `scope`, so it
    /// only ever removes hits, never adds or reorders any. `lookup` (the
    /// Lookup kind) is refused outright rather than silently answered empty -
    /// see `key` above for the door that actually answers one.
    #[serde(default)]
    pub kind: Option<String>,
    /// Keep THOR's own evaluation reports in a search answer. Left out by
    /// default (they are long and restate the notes they judged); they stay in
    /// when `kind` names report, when the query names the `evaluation-report`
    /// tag, or when the query is an `eval-` id.
    #[serde(default)]
    pub include_evaluations: Option<bool>,
}


#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryArgs {
    /// One shelf, by name. On its own it lists that shelf, one line per entry.
    /// With `query` it searches inside that shelf only.
    #[serde(default)]
    pub shelf: Option<String>,
    /// Free text. Searched over titles, bodies and labels, in four steps that
    /// end in a list to read rather than in an empty answer.
    #[serde(default)]
    pub query: Option<String>,
    /// Narrow one shelf to the entries carrying this label. Labels are how a
    /// big shelf stays usable - there are never sub-shelves.
    #[serde(default)]
    pub label: Option<String>,
    /// One entry's number, as the listings show it. Returns it whole.
    #[serde(default)]
    pub id: Option<i64>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct ShelveArgs {
    /// An EXISTING shelf, or the one just named in `new_shelf_named_by_owner` on this same call.
    pub shelf: String,
    /// CORRECT AN ENTRY THAT ALREADY EXISTS instead of filing a new one: its number, as the shelf
    /// listing shows it. The fields given replace what is there; the number stays, and the version
    /// replaced stays readable. Use this whenever a filed entry turns out wrong, badly worded or
    /// missing a label - a second entry saying the same thing better makes a shelf unreadable. Omit
    /// it to file something new. Required together with `retire`.
    #[serde(default)]
    pub id: Option<i64>,
    /// One line that stands on its own. This is the index. When correcting an entry (see `id`),
    /// leave it empty to keep the title it has. Leave it empty on a `retire` too - retire is refused
    /// together with a title, body or label change.
    #[serde(default)]
    pub title: String,
    /// The rest, at any length. Optional. See `title`'s own note on `retire`.
    #[serde(default)]
    pub body: String,
    /// Optional labels for filtering inside a shelf. See `title`'s own note on `retire`.
    #[serde(default)]
    pub labels: Vec<String>,
    /// WHY THIS LONG BODY IS STILL ONE THING - required past the length where an entry is usually
    /// several things glued together, ignored below it. Name the single thing it is (e.g. "one
    /// pizza dough recipe") in a real sentence. Cannot name it in one? Then it is more than one
    /// thing - file separate entries on the same shelf with labels instead. Filler here does not
    /// get a pile past the question.
    #[serde(default)]
    pub one_thing_because: Option<String>,
    /// THE OWNER JUST NAMED A NEW SHELF - repeat that name here exactly as he gave it, and it is
    /// created (the shelf ceiling still applies) and this entry filed onto it in the same call.
    /// Why: creating a shelf lives not only behind the `library` command-line
    /// binary's own `shelf-new` - an agent that asked and was answered still had no way to act on the
    /// answer, which was a dead end at a new user's very first recipe. Never fill this in on your own
    /// judgement or to get past a refusal - only after the owner himself named it. Must match `shelf`
    /// on this same call, or the write is refused. Meaningless together with `id`: correcting or
    /// retiring an entry never creates a shelf.
    #[serde(default)]
    pub new_shelf_named_by_owner: Option<String>,
    /// Take this entry out of the shelf listing and out of search, without deleting it - `library`
    /// still returns it whole, marked retired, when asked for by its number. Works only together
    /// with `id`, and only alone: refused together with a title, body or label change (one thing per
    /// call), and refused without `id`. Requires `retire_because`.
    #[serde(default)]
    pub retire: bool,
    /// Required together with `retire: true`: why this entry no longer belongs on the shelf, in a
    /// real sentence - the same requirement `retract` makes on the code lane, and for the same
    /// reason: without it nobody can tell a decision from an accident later. Ignored when retire is
    /// not set.
    #[serde(default)]
    pub retire_because: Option<String>,
}

/// What a recorded verdict did, in plain words: where it applies and what one
/// more of it would do. Read back from the store, so it is what decay will see.
fn mark_reply(store: &EventStore, id: &str, noise: bool, place: Option<&str>, pinned: bool, can_refuse: bool) -> String {
    let tally = serve::decay::DecayContext::load(store).tally_of(id);
    let silenced_everywhere = tally.placeless >= serve::decay::NOISE_MARKS_BEFORE_STALE
        || tally.places.len() >= serve::decay::NOISE_PLACES_BEFORE_GLOBAL;
    if noise && can_refuse {
        let at = place.map(|p| format!(" at {p}")).unwrap_or_default();
        return format!(
            "marked noise: {id}{at} - recorded, but it changes nothing: this rule keeps coming, here and everywhere, because its check can refuse a call, and such a rule is never silenced by noise marks. \
             If it fires where it does not belong, narrow it with mcp__thor__revise on '{id}' (a narrower check literal or a more specific file, command or tool binding, with `because` saying why, at least 20 characters)"
        );
    }
    if noise {
        match place {
            Some(place) if silenced_everywhere => format!(
                "marked noise: {id} at {place} - with its other noise marks since the last useful mark it is no longer shown \
                 anywhere (noise at {} different places); it stays findable via lookup",
                tally.places.len()
            ),
            Some(place) if tally.at(place) >= serve::decay::NOISE_MARKS_BEFORE_STALE => format!(
                "marked noise: {id} at {place} - it is no longer shown for {place} (it stays shown everywhere else, and \
                 findable via lookup); a useful mark at {place}, or a change to its text, check or bindings, brings it back there"
            ),
            Some(place) => format!(
                "marked noise: {id} at {place} - one more noise mark for {place} silences it there; it is still shown \
                 everywhere else (noise at {} different places silences it everywhere)",
                serve::decay::NOISE_PLACES_BEFORE_GLOBAL
            ),
            None => format!(
                "marked noise: {id} (no place of its own: it fired nowhere this session that could be named, so this counts for \
                 everywhere - {}+ of these, with no mark of usefulness, retires it from the injection surfaces; it stays findable \
                 via lookup. Pass place: \"<one of its places>\" to mark one place only)",
                serve::decay::NOISE_MARKS_BEFORE_STALE
            ),
        }
    } else {
        let pinned_note = if pinned { " - a pinned note re-read and confirmed: it stays pinned" } else { "" };
        match place {
            Some(place) => format!(
                "marked useful: {id} at {place} (clears the noise recorded for {place} before it; the noise at other places stands){pinned_note}"
            ),
            None => format!(
                "marked useful: {id} (clears the noise recorded before it, at every place; a later noise mark still counts){pinned_note}"
            ),
        }
    }
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct MarkArgs {
    /// The id of the item being judged.
    pub id: String,
    /// Set true to record the OPPOSITE: this item did not belong where it
    /// fired. Two noise judgements, with no mark of usefulness, retire it
    /// from the injection surfaces; it stays fully findable via lookup.
    #[serde(default)]
    pub noise: bool,
    /// The PLACE this verdict is about: a path, directory, command, tool or
    /// moment the item is bound to (one of the places a `get` shows). Left out,
    /// it is the place the item last fired in THIS session. Two noise marks at
    /// the same place silence the item there only; a useful mark at a place
    /// clears that place's noise marks only.
    #[serde(default)]
    pub place: Option<String>,
}

#[derive(Default, Deserialize, schemars::JsonSchema)]
pub struct HistoryArgs {
    /// The id whose whole life to walk.
    pub id: String,
    /// true returns every event in full, including each `item_served` line.
    /// Left out, a run of consecutive `item_served` events is one summary line
    /// (a count and the date range) and every other event stays in full.
    #[serde(default)]
    pub all: bool,
    /// Only the events from this sequence number on (the `seq` a line of this
    /// tool, a start note or a report names). Use it to read one stretch of a
    /// rule that has a long life instead of all of it.
    #[serde(default)]
    pub since_seq: Option<i64>,
    /// Only the newest this many events (after `since_seq`, when both are given).
    #[serde(default)]
    pub last: Option<usize>,
}

/// The most characters one `history` answer holds. A rule with a hundred refusals printed its
/// whole life, tens of thousands of characters, to read one stretch of it.
const HISTORY_MAX_CHARS: usize = 20_000;

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct RetractArgs {
    /// The id to retract.
    pub id: String,
    /// Why it is wrong or no longer applies. Required, and a blank one is
    /// refused: without it nobody can later tell a decision from an accident.
    pub reason: String,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub struct ResolveArgs {
    /// The diverged id.
    pub id: String,
    /// The revision hash that survives.
    pub keep: String,
    /// Every other current head, in full. Leaving one out fails rather than
    /// silently discarding it.
    pub discard: Vec<String>,
    /// Only when the head you discard is a pinned note or a rule that needs the
    /// owner's go and the head you keep loosens it: the owner's whole message
    /// between double quotes, the same as a revise that loosens it.
    #[serde(default)]
    pub because: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct WhereUsedArgs {
    /// The bare symbol name: a function, class, struct or variable.
    pub name: String,
    /// Most sites to return per side. Defaults to 30.
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct OutlineArgs {
    /// Repository-relative path, exactly as the index stores it.
    pub path: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SearchCodeArgs {
    /// Case-insensitive substring to find in the indexed source.
    pub query: String,
    /// Most hits to return. Defaults to 10.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The one answer when a code tool is called on a server that has no index.
/// Said plainly, because an empty result would read as "your code does not
/// contain that" - the silent-does-less failure this whole rebuild is against.
const NO_CODE_INDEX: &str = "this folder has no code to search. Code search only exists for a programming \
project (a git repository that THOR's install has read); a plain folder for a subject has none, so read its files \
directly and use lookup for what the memory holds. Nothing is wrong. If this is a programming project, run THOR's \
install from inside it, then ask the person to restart Claude Code";

/// "3" when the whole list is shown, "3 of 12" when the limit cut it.
fn shown_of(shown: usize, total: usize) -> String {
    match total > shown {
        true => format!("{shown} of {total}"),
        false => shown.to_string(),
    }
}

/// How stale this answer is, in one sentence. Defined once and shared by every
/// code tool: provenance is prose, not a boolean, and "the checkout could not
/// be read" is a different answer from "nothing drifted". Collapsing those two
/// is exactly how a stale hit reads as a fresh one.
fn drift_line(p: &serve::lookup::CodeProvenance) -> String {
    let drift = drift_of(p);
    match serve::lookup::other_checkout_line(p) {
        Some(other) => format!("{drift} {other}"),
        None => drift,
    }
}

fn drift_of(p: &serve::lookup::CodeProvenance) -> String {
    match &p.current_commit {
        Err(reason) => format!(
            "indexed at commit {}. The checkout could not be read just now ({reason}), so \
             whether it has moved on is UNKNOWN - open the real file before trusting a line \
             number.",
            p.indexed_commit
        ),
        Ok(current) if current == &p.indexed_commit && p.uncommitted_changed == Some(0) => {
            format!("indexed at commit {}, checkout matches.", p.indexed_commit)
        }
        Ok(current) => {
            let files = p
                .files_differ
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            let dirty = p
                .uncommitted_changed
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            format!(
                "indexed at commit {}, checkout at {current}: {files} file(s) differ and {dirty} \
                 carry uncommitted changes - open the real file before trusting a line number.",
                p.indexed_commit
            )
        }
    }
}

/// Where the code index lives, when one is configured. Both halves are needed
/// together: the database holds the chunks, the checkout is what provenance is
/// measured against, and a hit without provenance is the "answer from an
/// unknown moment" this whole index exists to avoid.
#[derive(Clone)]
pub struct CodeIndexPaths {
    pub index_db: std::path::PathBuf,
    pub repo: std::path::PathBuf,
}

/// The sentence a revise adds when this session had already judged the item
/// and the revise changed its text, check or bindings: that verdict judged the
/// version before the change (`usefulness::noise_since_last_change` counts
/// only verdicts since such a change), so it no longer stands for the new one.
fn verdict_set_aside_by_revise(
    store: &EventStore,
    session: &str,
    before: &model::item::Item,
    after: &model::item::Item,
    revise_seq: i64,
) -> Option<String> {
    if before.text == after.text && before.check == after.check && before.bindings == after.bindings {
        return None;
    }
    let events = store.get_events_by_entity(&after.id).ok()?;
    let earlier = events.iter().rev().find(|e| {
        e.seq < revise_seq
            && e.session_id == session
            && matches!(
                e.kind,
                thor_core::event_store::EventKind::ItemMarkedUseful | thor_core::event_store::EventKind::ItemMarkedNoise
            )
    })?;
    Some(format!(
        " - NOTE: your verdict on this item from this session (event seq {}) judged the version before this revise, \
         so it is set aside for the new version: give it again with mark if it should count (an evaluation's \
         judgement list needs a verdict on the item as it stands)",
        earlier.seq
    ))
}

/// Whether the `fact_revised` at `seq` changed the item's text, check or
/// bindings against the head just before it (`events`: the item's own events).
fn revise_changed_the_rule(events: &[thor_core::event_store::Event], seq: i64) -> bool {
    let parse = |e: &thor_core::event_store::Event| model::store::parse_body(&e.body).ok();
    let Some(now) = events.iter().find(|e| e.seq == seq).and_then(parse) else { return false };
    let Some(before) = events
        .iter()
        .rfind(|e| {
            e.seq < seq
                && matches!(e.kind, thor_core::event_store::EventKind::FactCreated | thor_core::event_store::EventKind::FactRevised)
        })
        .and_then(parse)
    else {
        return false;
    };
    before.text != now.text || before.check != now.check || before.bindings != now.bindings
}

/// One verdict `mark` itself has written for an item, kept only long enough
/// to catch an exact repeat from the SAME process - see `ThorMcpServer::
/// mark_history`'s own doc comment for why a process is the session boundary
/// this server can actually observe. `seq` is the real store event sequence
/// for an authority write, and `None` for a replica write (`capture` queues
/// it; there is no event here yet to number).
#[derive(Debug, Clone, Copy)]
struct MarkRecord {
    noise: bool,
    seq: Option<i64>,
}

impl MarkRecord {
    fn verdict_word(self) -> &'static str {
        if self.noise { "noise" } else { "useful" }
    }

    /// " (event seq N)" for an authority write, or nothing at all for a
    /// queued one that never got a real sequence number.
    fn seq_suffix(self) -> String {
        match self.seq {
            Some(n) => format!(" (event seq {n})"),
            None => String::new(),
        }
    }
}

#[derive(Clone)]
pub struct ThorMcpServer {
    store: Arc<Mutex<EventStore>>,
    code: Option<CodeIndexPaths>,
    /// Where this store's vector sidecar lives, so `lookup` can search on
    /// meaning and not only on the letter. `None` for a store with no file of
    /// its own (every in-memory test store), and then `lookup` is literal -
    /// which is what those tests are asserting about anyway.
    vectors: Option<std::path::PathBuf>,
    /// A loaded embedder, reused across `lookup` calls instead of reloaded
    /// from disk on every one of them.
    ///
    /// Why: (GAP 1, found auditing this server,
    /// `serve::lookup::search_best_effort` loads the ONNX model
    /// from disk on every call (roughly a second, see `serve::embed::
    /// Embedder`'s own doc comment). That is fine for the CLI, which makes
    /// one call and exits, but this server is long-lived: every `lookup`
    /// call was paying the full load cost instead of paying it once for the
    /// life of the process. `None` until the first `lookup` that reaches the
    /// semantic path loads it; every later call reuses what is already here
    /// (see `serve::lookup::search_best_effort_cached`, the function this
    /// cache is threaded through).
    #[cfg(feature = "semantic")]
    embedder_cache: Arc<Mutex<Option<serve::embed::Embedder>>>,
    /// The checkout this server was started in, if it is one. The write
    /// gate's neighbourhood toll needs somewhere to run a check against, and
    /// `None` simply means no toll - the same fail-open rule every other
    /// check in this system follows when its anchor does not resolve.
    root: Option<Arc<PathBuf>>,
    /// The linked worktree this server was started in, when it was started
    /// in one - `root` above is then its MAIN checkout (`serve::project::
    /// git_root` follows the worktree's pointer). Kept so `remember`/`revise`
    /// can refuse a check that holds only here (see
    /// `refuse_a_worktree_only_check`).
    worktree: Option<Arc<PathBuf>>,
    /// Replica divert mode: when set, `remember`, `revise` and `retract` do
    /// NOT write to this store. They append the call to the capture inbox at
    /// this path instead, for the authority to replay (see
    /// `thor_core::inbox` for why a replica may never append to its own log).
    /// `None` on the authority itself, which is every local session.
    inbox: Option<Arc<PathBuf>>,
    /// THE SECOND LANE, in its own file. Everyday knowledge - recipes, books
    /// read, a training log - lives here and nowhere near the event store, so
    /// it can never take one of the four slots, never crowd a standing rule,
    /// and never turn up in the same list as a project. `None` means the two
    /// library tools say plainly that no library is configured; they never
    /// answer empty, which would read as "you have nothing filed".
    library: Option<Arc<PathBuf>>,
    /// The long library entries this server has already asked about, so the
    /// question is asked BEFORE the answer counts.
    ///
    /// MEASURED the night this was added: documenting the escape hatch in the
    /// tool schema meant the cheapest model filled it in on its FIRST attempt
    /// and never saw the refusal at all - its reason enumerated four things
    /// while claiming to name one, and the pile went straight in. A door you
    /// can walk through without stopping is not a door. So the first long
    /// entry is always refused, and only a caller that comes back after
    /// reading that refusal can answer it.
    ///
    /// In memory on purpose: a restart costs one extra refusal, which is the
    /// cheapest possible failure mode, and nothing about this belongs in the
    /// log forever.
    asked_piles: Arc<Mutex<std::collections::HashSet<u64>>>,
    /// The verdict `mark` itself most recently wrote for each item id, this
    /// process only.
    ///
    /// Why: Every `item_marked_useful`/`item_marked_noise`
    /// event would be stamped with one shared session name ("mcp"), and a
    /// server with no session hint still is, so the STORE cannot
    /// always tell one Claude Code session's verdict from the next session's.
    /// This server process can:
    /// one process lives exactly as long as one session (stdio, one client).
    /// Measured: a verdict replayed from a stale debt list repeated an
    /// identical noise verdict already given earlier in the same session, and
    /// the item was retired by an accident of bookkeeping rather than a
    /// second, independent judgement - two noise marks retire an item from
    /// every injection surface, and the first one had already fired.
    ///
    /// In memory on purpose, same as `asked_piles` above: never persisted,
    /// never read by anything but `mark` itself, and a restart simply forgets
    /// it, which is the right amount of memory for "did THIS conversation
    /// already say this".
    mark_history: Arc<Mutex<std::collections::HashMap<String, MarkRecord>>>,
    /// The real calls in the log (`serve::legit::Corpus`) every trial reads:
    /// loaded on the first write that runs one, then refreshed from the last
    /// seq it read (inside `serve::teeth::trial_for_write`) - never reloaded
    /// whole for each write.
    corpus: Arc<Mutex<Option<serve::legit::Corpus>>>,
    /// The session this server writes for (K20, K8(c)): its own checkout and
    /// project, from the folder it was started in, and its Claude Code
    /// session id. Only the stdio server a session starts has one
    /// (`with_session`); a drain replaying a replica's queue and every
    /// in-process test run with none, so no write there is judged as if it
    /// came from inside a project.
    session: serve::teeth::SessionCtx,
    #[allow(dead_code)] // read only inside the #[tool_handler] macro expansion
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl ThorMcpServer {
    pub fn new(store: EventStore) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            code: None,
            vectors: None,
            #[cfg(feature = "semantic")]
            embedder_cache: Arc::new(Mutex::new(None)),
            root: None,
            worktree: None,
            inbox: None,
            library: None,
            asked_piles: Arc::new(Mutex::new(std::collections::HashSet::new())),
            mark_history: Arc::new(Mutex::new(std::collections::HashMap::new())),
            corpus: Arc::new(Mutex::new(None)),
            session: serve::teeth::SessionCtx::default(),
            tool_router: Self::tool_router(),
        }
    }

    /// Same server, with a code index wired up so `search_code` can answer.
    /// Without this the tool still exists and says plainly that no index is
    /// configured - it never returns an empty result that reads like "your
    /// code does not contain that".
    pub fn with_code_index(store: EventStore, code: CodeIndexPaths) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            code: Some(code),
            vectors: None,
            #[cfg(feature = "semantic")]
            embedder_cache: Arc::new(Mutex::new(None)),
            root: None,
            worktree: None,
            inbox: None,
            library: None,
            asked_piles: Arc::new(Mutex::new(std::collections::HashSet::new())),
            mark_history: Arc::new(Mutex::new(std::collections::HashMap::new())),
            corpus: Arc::new(Mutex::new(None)),
            session: serve::teeth::SessionCtx::default(),
            tool_router: Self::tool_router(),
        }
    }

    /// Point `lookup` at this store's vector sidecar.
    ///
    /// The defect this exists to close, found on the owner's first real day
    /// His own benchmark for the whole tool is "ask me about
    /// the BBQ recipes in my memory during a coding session". Asked through
    /// the agent for "bbq recept" it answered NOTHING, while the identical
    /// question on the command line answered fine. Two doors onto surface 4
    /// had drifted apart - the CLI called `search_best_effort` (letter AND
    /// meaning), this server called `search` (letter only), so a two-word
    /// question found nothing because no item contains that exact string.
    /// The agent is the door he actually uses.
    pub fn with_vectors(mut self, vectors: std::path::PathBuf) -> Self {
        self.vectors = Some(vectors);
        self
    }

    /// Point the two library tools at the library's own file.
    ///
    /// A DIFFERENT FILE, ALWAYS, and never this store's. The everyday lane and
    /// the code lane share no table, no index and no address space, so nothing
    /// filed in one can ever be ranked against, crowded out by, or listed
    /// beside anything in the other.
    pub fn with_library(mut self, library: PathBuf) -> Self {
        self.library = Some(Arc::new(library));
        self
    }

    /// Point the write gate's neighbourhood toll at a checkout: adding a
    /// fact to a target that already holds one whose own proof has gone
    /// false is then refused, naming what to settle (see
    /// `model::store::declare_in`). Without this the toll does not exist.
    pub fn with_root(mut self, root: PathBuf) -> Self {
        self.root = Some(Arc::new(root));
        self
    }

    /// Name the linked worktree this server was started in (see the
    /// `worktree` field).
    pub fn with_worktree(mut self, worktree: PathBuf) -> Self {
        self.worktree = Some(Arc::new(worktree));
        self
    }

    /// The stamp of one write call.
    fn stamp(&self, tool: &'static str, meta: Meta, raw: RawArgs) -> Stamp {
        Stamp { meta: meta.0, raw: raw.0, tool, session: self.session.session_id.clone() }
    }

    /// Name the session this server writes for (see the `session` field).
    pub fn with_session(mut self, session: serve::teeth::SessionCtx) -> Self {
        self.session = session;
        self
    }

    /// Put this server in replica DIVERT mode: `remember`, `revise` and
    /// `retract` are captured to `path` instead of written to the store.
    ///
    /// Only a replica ever does this. The authority's own server must never
    /// be given an inbox: it would then capture its own writes and wait
    /// forever for someone to drain them into itself.
    pub fn with_capture_inbox(mut self, path: PathBuf) -> Self {
        self.inbox = Some(Arc::new(path));
        self
    }

    /// In divert mode, capture `args` as a call to `tool` and return the
    /// reply the caller should see. `None` on the authority, where the write
    /// proceeds normally.
    ///
    /// A capture that cannot be written is reported as a FAILED write, not a
    /// queued one. The whole point of this path is that the thought is not
    /// lost, and a caller told "queued" for a line that never reached disk
    /// would have no reason to say it again.
    fn capture(&self, tool: &str, args: &impl Serialize) -> Option<String> {
        // A read-only copy has one writer, the main machine: every writing
        // tool (all of them pass through here first) answers with one plain
        // line instead of appending to the copy's log, which would fork the
        // chain a later pull cannot repair.
        if self.inbox.is_none() && self.is_read_only_copy() {
            return Some(READ_ONLY_COPY_LINE.to_string());
        }
        let path = self.inbox.as_ref()?;
        let value = match serde_json::to_value(args) {
            Ok(v) => v,
            Err(e) => {
                return Some(format!(
                    "error: this connector queues writes for the main machine, and this one could \
                     not be serialized ({e}), so NOTHING was saved. Say it again in a session on \
                     the main machine."
                ))
            }
        };
        let op = InboxOp::new(tool, value);
        let capture_id = op.capture_id.clone();
        match inbox::append(path, &op) {
            Ok(()) => Some(format!(
                "queued for the main machine ({tool}, capture {capture_id}). This connector is a \
                 replica: it never writes to the log directly, so the item does not exist here yet \
                 and will not turn up in lookup here. It is applied on the next drain, and the \
                 write gate runs there - a refusal shows up in that drain's report, not here."
            )),
            Err(e) => Some(format!(
                "error: the write could NOT be queued ({e}), so nothing was saved anywhere. Do not \
                 assume it landed."
            )),
        }
    }

    /// Whether the memory this server serves is a read-only copy of another
    /// machine's (the copy marker sits beside it, or `THOR_COPY=1`).
    fn is_read_only_copy(&self) -> bool {
        let path = self.store.lock().unwrap_or_else(|p| p.into_inner()).path();
        path.is_some_and(|db| thor_core::copy_mode::is_copy(&db))
    }

    /// Run a sync store closure off the async runtime so a slow store call
    /// never blocks the transport. `Ok`/`Err` both become the tool's plain
    /// text reply - a refusal is prose with the reason and the fix, never a
    /// swallowed failure and never a bare boolean.
    fn blocking<F>(&self, f: F) -> impl std::future::Future<Output = String>
    where
        F: FnOnce(&mut EventStore) -> Result<String, String> + Send + 'static,
    {
        let store = self.store.clone();
        async move {
            match tokio::task::spawn_blocking(move || {
                let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
                f(&mut s)
            })
            .await
            {
                Ok(Ok(text)) => text,
                // The call failed: the text says why, and the client is told it failed
                // (`CALL_FAILED`), whatever word the text opens with.
                Ok(Err(text)) => {
                    let _ = CALL_FAILED.try_with(|failed| failed.set(true));
                    text
                }
                Err(join_err) => format!(
                    "error: an internal task failed ({join_err}); check with get or status before \
                     retrying any write - do not assume it landed, and do not assume it did not"
                ),
            }
        }
    }

    #[tool(description = "Code lane: declares a NEW item (Rule, Orientation, Report, Lookup or Chunk) through the write gate. Call lookup first so this corrects an existing item instead of storing a near-duplicate; for anything about the owner's own life use shelve, never this. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refuses, with the exact reason and the fix, when a Rule/Orientation has no binding (or, if costly or irreversible, only a project name, which reaches no tool call), no falsifier, or exceeds 300 characters, when a Report/Chunk names no project scope, or when the note or any argument of the call carries a real secret token (never echoed back; store where it lives, never the value; no override); nothing is written on a refusal. check_kind/check_path/check_literal(s) optionally attach a machine-runnable proof alongside the falsifier - see server instructions for the six check kinds. Every Rule/Orientation is TRIED as it is written: a check that bites is stored on the rule track, a rule with no working tooth is stored as a note (no check), and a tooth THOR builds from the rule's own words that bites refuses the write, naming the exact check to hang - the reply's 'teeth:' note says which. Replies with the stored id, kind and event sequence, or the refusal text.", annotations(title = "Remember a fact", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn remember(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<RememberArgs>) -> String {
        refuse_a_secret!(raw);
        if self.inbox.is_some() {
            let judged = {
                let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
                replica_refusal_for_remember(&store, &args)
            };
            if let Err(refused) = judged {
                return refused;
            }
        }
        if let Some(queued) = self.capture("remember", &args) {
            let weekly_check = Kind::from_str(&args.kind).is_ok_and(|k| k == Kind::Report)
                && args.tags.iter().any(|t| t == model::store::EVALUATION_REPORT_TAG);
            return match weekly_check && queued.starts_with("queued") {
                true => format!("{queued}{REPLICA_EVALUATION_HINT}"),
                false => queued,
            };
        }
        let stamp = self.stamp("remember", meta, raw);
        let root = self.root.clone();
        let library = self.library.clone();
        let worktree = self.worktree.clone();
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            // Checked first, against the CALLER'S OWN tags: see
            // `refuse_a_forged_teeth_tag`'s own doc comment.
            refuse_a_forged_teeth_tag(&args.id, &args.tags)?;
            refuse_an_open_point_tag(&args.tags, None)?;
            refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
            let mut item = remembered_item(&args)?;
            settle_pin_exceptions(s, None, &mut item, args.because.as_deref(), session.session_id.as_deref())?;
            refuse_a_filing_the_checker_would_not_count(&item, installed_checker_version)?;
            refuse_a_worktree_only_check(
                item.check.as_ref(),
                root.as_deref().map(|p| p.as_path()),
                worktree.as_deref().map(|p| p.as_path()),
            )?;
            refuse_a_new_collection(
                &item,
                s,
                library.as_deref().map(|p| p.as_path()),
                root.as_deref().map(|p| p.as_path()),
                args.new_collection_named_by_owner.as_deref(),
            )?;
            // The gate's own grounds before the trial, so a write the gate
            // refuses anyway is never tried, and never recorded as a refused
            // trial.
            let project_root = model::store::project_root_for(s, item.project.as_deref());
            model::gate::with_project_root(project_root, || model::gate::declare(&normalized_item(&item))).map_err(|r| gate_refusal(r, s))?;
            // What the store would refuse anyway, and cheaply, is said before the trial: an
            // id already in use, a rule that says what a live one already says.
            if item.kind.can_fire() {
                model::store::refusal_before_trial(s, &item).map_err(|e| with_scope_menu(format!("REFUSED: {e}"), s))?;
            }
            // THOR'S TRIAL: every Rule/Orientation, whatever its
            // severity. It decides the check it is stored with and its label,
            // or refuses it naming the one fix (recorded, never written on the
            // item).
            let disputes = disputes_of(&args.legitimate_calls, &args.may_change, &args.accept_refusing);
            let (item, record, notes) = match run_trial(s, &corpus, &session, &item, None, None, &disputes, false) {
                serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
                serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt),
                serve::teeth::WriteTrial::Tried { item, record, receipt, .. } => (item, Some(*record), receipt),
            };
            let att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &item.id, &att)?;
            let ctx = filing_context(s, &item, None, &stamp, &att)?;
            match model::store::declare_in_scoped_because(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &item,
                root.as_deref().map(|p| p.as_path()),
                ctx.as_ref(),
                record.as_ref(),
                Some(&att),
                args.because.as_deref(),
            ) {
                Ok(event) => {
                    let files = registered_root(s, &item);
                    let reply = with_warnings(
                        format!(
                            "stored '{}' ({:?}, event seq {}){}",
                            item.id,
                            item.kind,
                            event.seq,
                            evaluation_receipt(s, &item, ctx.as_ref(), event.seq)
                        ),
                        &item,
                        None,
                        files.as_deref(),
                        Some(s),
                        notes,
                        &corpus,
                    );
                    Ok(with_report_proposal(reply, s, session.session_id.as_deref(), &item, None))
                }
                Err(e) => Err(with_scope_menu(format!("REFUSED: {e}"), s)),
            }
        })
        .await
    }

    #[tool(description = "Code lane: corrects an EXISTING item by id through the same write gate as remember; the body changes in exactly ONE way per call - text (the whole new body), append (words added to the end) or replace_from with replace_to (one phrase swapped), never two of them together (refused, nothing changed: make two calls instead); a field left unmentioned keeps its current value, and none may silently vanish - clear one with clear_severity/clear_project/clear_expires/clear_key/clear_falsifier/clear_check; an empty string on the field is the harness-only equivalent, and a flag plus a real value for that field is refused. A revise that gives moments or targets without `always` KEEPS the pin; only `always: false` (or the unpin tool) takes it off, and both pass the owner's unpin rule. Weakening a checked rule (its check, severity, a binding, or scope) needs because: one sentence, kept in history. On a replica this queues instead of writing ('queued for the main machine' is not an error). Prefer this over remember for an existing item that merely changed; retract, with its own reason, is for one that is simply wrong. Refuses, with the exact reason, on remember's grounds (a secret token newly written into the note or given in any argument included), plus a dropped field or an unexplained weakening. A revise that changes its text, anchors, check, project or severity is tried again (a revise naming only the id tries a rule no trial has decided yet); one that changes only tags, falsifier, expires or key keeps its verdict. Replies with the revised id and event sequence, or the refusal text.", annotations(title = "Revise an item", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn revise(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<ReviseArgs>) -> String {
        refuse_a_secret!(raw);
        if self.inbox.is_some() {
            let judged = {
                let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
                replica_refusal_for_revise(&store, &args)
            };
            if let Err(refused) = judged {
                return refused;
            }
        }
        let replica_takedown = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| {
                serve::unpin_gate::is_pinned(&existing.bindings)
                    && plan_revise(&existing, &args).is_ok_and(|plan| !serve::unpin_gate::is_pinned(&plan.updated.bindings))
            })
        };
        let replica_loosen = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| {
                plan_revise(&existing, &args).is_ok_and(|plan| {
                    !model::gate::owner_rule_loosened(&normalized_item(&existing), &normalized_item(&plan.updated)).is_empty()
                })
            })
        };
        if let Some(queued) = self.capture("revise", &args) {
            return if replica_takedown {
                format!("{queued} {REPLICA_TAKEDOWN_NOTE}")
            } else if replica_loosen {
                format!("{queued} {REPLICA_LOOSEN_NOTE}")
            } else {
                queued
            };
        }
        let stamp = self.stamp("revise", meta, raw);
        // The checkout this server was started in, for the worktree check and
        // a new collection's own marker. Cloned out here because the closure
        // below cannot borrow self.
        let revise_root = self.root.clone();
        let revise_library = self.library.clone();
        let revise_worktree = self.worktree.clone();
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            // Checked first: the id (THOR's own start records are never a
            // writer's to change), and only a NEW tags list the caller
            // actually supplies (an omitted `tags` carries `existing.tags`
            // forward, which may carry THOR's own label - that is not a
            // forgery, it is the label surviving a revise that never
            // mentioned tags at all).
            refuse_a_forged_teeth_tag(&args.id, args.tags.as_deref().unwrap_or(&[]))?;
            refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot revise: {e}"))?;
            refuse_a_short_confirmation(s, &args)?;
            // An open-point tag this call would ADD: refused, with
            // the way on. One the item already carries is left alone.
            refuse_an_open_point_tag(args.tags.as_deref().unwrap_or(&[]), Some(&existing))?;
            // A side-door call on an item an open evaluation froze: refused
            // before anything is tried or written.
            let mut att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            let RevisePlan { mut updated, mut gate_existing, tags_cleared, dropped_reasons, bare } = plan_revise(&existing, &args)?;
            settle_pin_exceptions(s, Some(&existing), &mut updated, args.because.as_deref(), session.session_id.as_deref())?;
            // A rule that needs the owner's go is loosened only on his own
            // words (`serve::unpin_gate::owner_rule_go`).
            let loosened = model::gate::owner_rule_loosened(&normalized_item(&existing), &normalized_item(&updated));
            if !loosened.is_empty() {
                serve::unpin_gate::owner_rule_go(
                    s,
                    &args.id,
                    args.because.as_deref(),
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    &loosened,
                    "because",
                )?;
            }
            // A revise that removes the pin takes the note down like the unpin tool does, and
            // passes the very same gate (`serve::unpin_gate`).
            if serve::unpin_gate::is_pinned(&existing.bindings) && !serve::unpin_gate::is_pinned(&updated.bindings) {
                let root = revise_root.as_deref().cloned().or_else(|| std::env::current_dir().ok()).unwrap_or_default();
                let (_, stamped) = serve::unpin_gate::judge(
                    s,
                    &existing,
                    args.because.as_deref(),
                    &root,
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    serve::unpin_gate::Takedown::Revise,
                )?;
                att.unpin = Some(stamped);
            }
            // A filed evaluation report keeps THOR's machine section (step
            // 15): a `text` that carries no section header is the writer's
            // own new TLDR and remarks, stored below the section as it
            // stands. A text that touches the section is refused by the gate.
            if args.text.is_some() && model::gate::is_evaluation_report(&existing) {
                if let Some(block) = model::gate::machine_block(&existing.text) {
                    if !model::gate::names_a_section_header(&updated.text) {
                        updated.text = format!("{block}{}", updated.text);
                    }
                }
            }
            // THOR's own `teeth:` label is never the writer's: an omitted
            // `tags` carries the head's label forward, and the trial replaces
            // it (or keeps the head's when it runs none) - so the write is
            // judged without it. Otherwise a note's label beside the check
            // this revise hangs would read as the note track carrying a check.
            updated.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            gate_existing.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            // Only a check this call attaches or changes: a revise that leaves
            // an existing check alone is not attaching anything.
            if updated.check != existing.check {
                refuse_a_worktree_only_check(
                    updated.check.as_ref(),
                    revise_root.as_deref().map(|p| p.as_path()),
                    revise_worktree.as_deref().map(|p| p.as_path()),
                )?;
            }
            // And the same door as remember on where this gets FILED: moving an
            // item into a collection nobody has named is opening one, whichever
            // tool does it.
            refuse_a_new_collection(
                &updated,
                s,
                revise_library.as_deref().map(|p| p.as_path()),
                revise_root.as_deref().map(|p| p.as_path()),
                args.new_collection_named_by_owner.as_deref(),
            )?;
            // The gate's own grounds, then the weakening ground, before the
            // trial: a write refused on those is never tried. Judged against
            // the TRUE `existing` for the weakenings (never `gate_existing`):
            // a check or severity `ClearedFields` blanked for a legitimate
            // clear must still read as the change it is.
            // ALL of them in one answer: the length, the weakening
            // and, once something else refuses, A4 too.
            // The same project-root test `remember` makes (a file at the top of
            // the project's folder is a precise anchor, not a bare role name).
            let revise_root = model::store::project_root_for(s, updated.project.as_deref());
            model::gate::with_project_root(revise_root, || {
                model::gate::revise_refusals(
                    &normalized_item(&gate_existing),
                    &normalized_item(&existing),
                    &normalized_item(&updated),
                    args.because.as_deref(),
                    false,
                )
            })
            .map_err(|r| gate_refusal(r, s))?;
            let mut disputes = disputes_of(&args.legitimate_calls, &args.may_change, &args.accept_refusing);
            // A reason of its own on a revise that names no dispute confirms
            // the one the rule stands on: it is tried again with it.
            let gives_reason = args.because.as_deref().is_some_and(|b| b.trim().chars().count() >= model::store::DISPUTE_REASON_MIN_CHARS);
            if gives_reason && disputes.is_empty() {
                disputes = serve::teeth::standing_disputes(s, &existing);
            }
            let trial = run_trial(s, &corpus, &session, &updated, Some(&existing), args.because.as_deref(), &disputes, bare);
            let (written, record, notes, unchanged, trial_because) = match trial {
                serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
                serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt, true, None),
                serve::teeth::WriteTrial::Tried { item, record, receipt, because, .. } => {
                    (item, Some(*record), receipt, false, because)
                }
            };
            // A trial that put the rule on the note track cleared the check
            // it carried: the baseline says so, or the field-preservation
            // ground would read the missing check as a silent loss. The
            // `teeth:` label is the trial's to set or drop, never the
            // writer's, so it is never a field this write can lose either.
            if written.check.is_none() {
                gate_existing.check = None;
            }
            gate_existing.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            let because = args.because.clone().or(trial_because);
            let weakenings = model::gate::weakenings_widened(&normalized_item(&existing), &normalized_item(&written));
            let ctx = filing_context(s, &written, Some(&existing), &stamp, &att)?;
            match model::store::revise_tried_scoped(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &gate_existing,
                &written,
                &existing,
                because.as_deref(),
                ctx.as_ref(),
                record.as_ref(),
                None,
                Some(&att),
            ) {
                Ok(event) => {
                    // A deliberate clear is the one revise outcome that is
                    // easy to mistake for a no-op reply - "revised" alone
                    // does not say whether the tags actually went away.
                    let mut success = if tags_cleared {
                        format!("revised '{}' (event seq {}, tags cleared)", written.id, event.seq)
                    } else {
                        format!("revised '{}' (event seq {})", written.id, event.seq)
                    };
                    for reason in &dropped_reasons {
                        success.push_str(&format!(
                            " - dropped the tag '{reason}': the check you hung says the opposite, and the two cannot stand together"
                        ));
                    }
                    // A revise that gave moments, targets or always replaces the whole
                    // binding list ([] too): say what it removed and what it kept.
                    if let Some(note) = bindings_change_note(&existing.bindings, &written.bindings, args.moments.is_some() || args.targets.is_some() || args.always.is_some()) {
                        success.push_str(&note);
                    }
                    // No trial ran: the one line that says so, and why the
                    // verdict it had still stands (or that it has none).
                    let mut notes = notes;
                    if unchanged && !notes.is_empty() {
                        success.push_str(&format!(" - {}", notes.remove(0)));
                    }
                    // Named here too: "revised" alone does not say a rule just
                    // lost its teeth, and the caller should not have to
                    // `history` the item back to learn that this call did it.
                    if !weakenings.is_empty() {
                        let labels: Vec<&str> = weakenings.iter().map(|w| w.label).collect();
                        success.push_str(&format!(" - weakened: {}", labels.join(", ")));
                        if let Some(reason) = because.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                            success.push_str(&format!("; because: {reason}"));
                        }
                    }
                    // A verdict this session gave BEFORE a revise that changed
                    // what the rule says judged the old version: say so now,
                    // not when the filing is refused.
                    if let Some(note) = verdict_set_aside_by_revise(s, stamp.column(), &existing, &written, event.seq) {
                        success.push_str(&note);
                    }
                    // A revise that FILED an evaluation report: the same
                    // receipt a remember gives.
                    success.push_str(&evaluation_receipt(s, &written, ctx.as_ref(), event.seq));
                    let files = registered_root(s, &written);
                    let reply = with_warnings(success, &written, Some(&existing), files.as_deref(), Some(s), notes, &corpus);
                    Ok(with_report_proposal(reply, s, session.session_id.as_deref(), &written, Some(&existing)))
                }
                Err(e) => Err(with_scope_menu(format!("REFUSED: {e}"), s)),
            }
        })
        .await
    }

    /// Why: (GAP 2, found auditing this crate's own tool
    /// set): a standing rule in 2.0 is an item bound `Always`
    /// (served in full at every session start - see the crate-level doc
    /// comment above for which hook decides that, and why it has no tool of
    /// its own here) - but this crate had no way for an agent to add or
    /// remove that binding during a session at all. 1.0 had
    /// `pin`/`unpin`; 2.0 simply had no tool onto the same capability. Both
    /// go through `model::store`'s revise path, so the write gate still
    /// governs what may carry an `Always` binding (a Report or Chunk carrying
    /// any binding at all is refused there, exactly as it is for `remember`),
    /// and both are tried like any revise: the binding is the rule's reach
    /// (`write_binding_change`).
    #[tool(description = "Code lane: adds the Always binding to an existing item, so it is served in full at every session start; every other binding and field stays untouched. A pinned item owes no verdict from that point on: it is never called noise (mark refuses that) and the weekly evaluation only has it re-read - confirmed with a useful mark or rewritten with revise - never unpinned; unpinning is the owner's call. Use revise instead when anything besides the binding needs to change. THE START BLOCK IS THE OWNER'S: a pin is refused, nothing written, unless `because` quotes the OWNER'S whole message between double quotes (ask him first, naming the note's id in your question). THE START BLOCK IS FOR RULES THAT HOLD IN EVERY CONVERSATION: pinning a rule that names a place (a file, directory, command, symbol, route or host) is refused unless `because` (at least 20 characters) says why it must hold in every conversation, and a pin that would not fit the full block is refused unless `because` quotes the OWNER'S whole message (an overflow pin, delivered at the first prompt instead). Remember and revise follow the same two rules whenever they add Always. Idempotent - pinning an already-pinned item changes nothing and is not an error. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, loudly, when the item's kind may carry no binding at all (a Report or Chunk). Replies 'pinned' with the event sequence, 'already pinned', or the refusal text.", annotations(title = "Pin an item", read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn pin(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<PinArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(queued) = self.capture("pin", &args) {
            return format!("{queued} {REPLICA_PIN_NOTE}");
        }
        let stamp = self.stamp("pin", meta, raw);
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot pin: {e}"))?;
            if existing.bindings.contains(&Binding::Always) {
                return Ok(format!("already pinned: '{}' (Always binding already present)", existing.id));
            }
            let mut updated = existing.clone();
            updated.bindings.push(Binding::Always);
            settle_pin_exceptions(s, Some(&existing), &mut updated, args.because.as_deref(), session.session_id.as_deref())?;
            write_binding_change(s, &corpus, &session, &existing, &updated, args.because.as_deref(), "pinned", &stamp, None)
        })
        .await
    }

    #[tool(description = "Code lane: removes the Always binding from an existing item; every other binding and field stays untouched. THE OWNER'S RULE: a pinned note is the owner's standing choice and comes down only when it is proven out of date, has no use any more and cannot be replaced by a corrected text. `because` is required (one sentence, at least 20 characters, kept in the note's history). The unpin is REFUSED, with nothing written, while the note carries a check that holds right now, got a useful mark in the last 90 days, or was revised in the last 30 days; revise its text instead. When the owner himself asked for it, put his whole message in `because` between double quotes: THOR checks it against what he typed in his last two messages (the note's id must appear in that message or in the assistant message right before it), and then the unpin goes through. A revise that removes the pin and a retract of a pinned note pass the same gate. EVERY pinned note taken down through a tool call is listed for the owner, saying how it was let through. Use revise instead when anything besides the binding needs to change. Idempotent - unpinning an item with no Always binding changes nothing and is not an error. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, loudly, when removing Always would leave the item with no binding left to ever fire on - give it a Moment or Target binding first, or leave it pinned. Replies 'unpinned' with the event sequence, 'already unpinned', or the refusal text.", annotations(title = "Unpin an item", read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn unpin(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<UnpinArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(queued) = self.capture("unpin", &args) {
            return format!("{queued} {REPLICA_TAKEDOWN_NOTE}");
        }
        let stamp = self.stamp("unpin", meta, raw);
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        let root = self.root.clone();
        self.blocking(move |s| {
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot unpin: {e}"))?;
            if !existing.bindings.contains(&Binding::Always) {
                return Ok(format!("already unpinned: '{}' (no Always binding present)", existing.id));
            }
            // THE OWNER'S RULE (`serve::unpin_gate`): a reason first, then proof that the
            // note is out of date and unused - or the owner's own words, which only the
            // hook can check against the transcript and leaves a record of.
            let root = root.as_deref().cloned().or_else(|| std::env::current_dir().ok()).unwrap_or_default();
            let (because, stamped) = serve::unpin_gate::judge(
                s,
                &existing,
                args.because.as_deref(),
                &root,
                session.session_id.as_deref(),
                serve::time::now_unix(),
                serve::unpin_gate::Takedown::Unpin,
            )?;
            let remaining: Vec<Binding> = existing.bindings.iter().filter(|b| **b != Binding::Always).cloned().collect();
            if remaining.is_empty() {
                return Err(format!(
                    "REFUSED: removing Always from '{}' would leave it with no binding at all - a Rule or \
                     Orientation with no binding can never fire, so this refuses rather than silently create an \
                     unfireable item. Give it another binding (a Moment or a Target) before unpinning, or leave it \
                     pinned.",
                    existing.id
                ));
            }
            let mut updated = existing.clone();
            updated.bindings = remaining;
            write_binding_change(s, &corpus, &session, &existing, &updated, Some(&because), "unpinned", &stamp, Some(stamped))
        })
        .await
    }

    #[tool(description = "Code lane: shows one item whole, by id. Use lookup instead when the id is not already known. Read-only. Reports a plain, honest error - never a blank reply that could look like success - when the id is unknown, when the item is DIVERGED (more than one current head; read history, then use resolve), or when its stored body will not parse. With fired: true it also lists where the item fired recently in this session (when, and the command or file) - what a verdict is judged by. Replies with the item as formatted JSON (then the firings, when asked), or the error text.", annotations(title = "Get an item", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn get(&self, Parameters(args): Parameters<GetArgs>) -> String {
        let session = self.session.session_id.clone();
        self.blocking(move |s| match model::store::show(s, &args.id) {
            Ok(mut item) => {
                // The stored teeth label can be older than the refusals on record.
                serve::prove::with_current_teeth_label(s, &args.id, &mut item);
                let shown = serde_json::to_string_pretty(&item).map_err(|e| format!("could not render item: {e}"))?;
                match args.fired {
                    Some(true) => Ok(format!("{shown}\n\n{}", recent_firings(s, &item.id, session.as_deref()))),
                    _ => Ok(shown),
                }
            }
            Err(e) => Err(e.to_string()),
        })
        .await
    }

    #[tool(description = "Code lane: searches THOR's memory - every project, archive kinds (Report, Chunk) included - never scoped to only the current project. Call this before remember, so an existing near-duplicate becomes a revise instead. No arguments returns the catalogue of scopes; scope alone lists everything filed there; scope with query narrows a search to it; query alone searches everywhere; key answers only a Lookup item's own exact key (query, scope and kind are then ignored); kind narrows a search to rule, orientation, report or chunk - several at once with a comma, and 'fires' as shorthand for every kind that can fire at a moment, which is what you want when the fact has to steer an action (case-insensitive, an obvious plural such as 'rules' accepted) - without it, Report hits tend to dominate a plain search since their own text runs long, and asking for kind lookup is refused rather than silently answered empty, since a Lookup register only ever answers to its own key. THOR's own evaluation reports are left out of a search answer (the reply says how many); pass kind: report, include_evaluations: true, a query that names the evaluation-report tag, or an eval- id to get them, and note that other Reports rank after rules, orientations and chunks. Read-only, and never an injection surface - nothing here reaches you unprompted. A query word is looked for in an item's text, tags and id: an id is read as words only when it is a readable slug and the word has 4 or more letters, or when the word is the whole id (so a machine-made id can be pasted whole); a hit found only by its id comes after the others. When no item holds the exact words, a multi-word query is tried again with each long word matched by its first letters (other word forms), and the reply says so in one line. A lookup with no clear hit is not an answer: check the project's own files, and say 'not found' rather than guess. Replies with up to 25 matching lines (id, kind, text) and how many more exist, the catalogue, or a plain 'no matches'. The whole reply stays near 20000 characters: a long body (a Report) is cut to its first part and says to use get with its id for the rest, short rules stay whole, and the reply ends with how many were cut.", annotations(title = "Search the memory", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn lookup(&self, Parameters(args): Parameters<LookupArgs>) -> String {
        let vectors = self.vectors.clone();
        #[cfg(feature = "semantic")]
        let embedder_cache = self.embedder_cache.clone();
        self.blocking(move |s| {
            if let Some(key) = args.key.as_deref().filter(|k| !k.is_empty()) {
                return match serve::lookup::by_key(s, key) {
                    Some(hit) => Ok(format!(
                        "{} ({:?}): {}",
                        hit.id,
                        hit.item.kind,
                        cut_hit_text(&hit.id, &hit.item.text, LOOKUP_MAX_CHARS - LOOKUP_NOTES_ROOM)
                    )),
                    None => Ok(format!("no lookup found for key '{key}'")),
                };
            }
            // Parsed once, up front, so an unknown value or "lookup" itself is
            // refused before anything is searched - see `serve::lookup::parse_searchable_kind`'s
            // own doc comment for why `Kind::Lookup` gets a different refusal
            // than a plain typo.
            let kinds = match args.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                None => Vec::new(),
                Some(raw) => serve::lookup::parse_searchable_kinds(raw)?,
            };
            // NEITHER given is not a mistake any more: it asks what addresses
            // exist. Why: the store
            // held 2 Lookup items out of 3523 and neither had ever been
            // served, because `search` filters that kind out by design and
            // nothing could ask which keys exist. A holder nobody can discover
            // is a write-only holder, so the kind stayed unused and lists were
            // stored as loose facts instead - where an answer is capped and
            // looks complete.
            let scope = args.scope.as_deref().filter(|sc| !sc.trim().is_empty());
            let Some(query) = args.query.as_deref().filter(|q| !q.is_empty()) else {
                // A scope on its own opens that folder; nothing at all asks
                // which folders there are. Two steps, and the first one is
                // discoverable without knowing a single name in advance.
                return Ok(match scope {
                    Some(sc) => serve::lookup::render_scope(sc, &serve::lookup::in_scope(s, sc)),
                    None => serve::lookup::render_catalog(&serve::lookup::catalog(s)),
                });
            };
            // Letter AND meaning, exactly like the CLI's own `search` - see
            // `with_vectors` for the defect that came from these two doors
            // answering differently. Degrades to the literal search on its
            // own whenever no sidecar or model is present. The semantic arm
            // reuses this server's own cached embedder (GAP 1: this process
            // is long-lived, so the model is loaded at most once for its
            // whole life instead of once per call) rather than loading a
            // fresh one on every call the way the CLI's one-shot process can
            // afford to.
            let hits = match vectors.as_deref() {
                #[cfg(feature = "semantic")]
                Some(path) => {
                    let mut cache = embedder_cache.lock().unwrap_or_else(|p| p.into_inner());
                    serve::lookup::search_best_effort_cached(s, path, None, query, &mut cache)
                }
                #[cfg(not(feature = "semantic"))]
                Some(_) => serve::lookup::search(s, query),
                None => serve::lookup::search(s, query),
            };
            // The shared finishing step (`serve::lookup::finish`, the CLI's own too): the scope
            // narrows the finished ranking, the kinds narrow it again, evaluation reports go
            // unless asked for, and the other Reports rank behind the rules. It only ever
            // removes or moves hits, so a scoped search is the unscoped one minus what is filed
            // elsewhere. `unfiltered_count` is what `other_kind_hint` names when a kind
            // filter leaves nothing.
            let serve::lookup::Finished { hits, unfiltered_count, evaluations_left_out } = serve::lookup::finish(
                hits,
                &serve::lookup::Ask {
                    query,
                    scope,
                    kinds: &kinds,
                    include_evaluations: args.include_evaluations.unwrap_or(false),
                },
            );
            // How many the expiry rule held back, so a thin answer is never
            // mistaken for an empty memory (see lookup::search_with_expired),
            // and whether the LITERAL leg (search's own text match) found
            // anything at all for this query - the precondition
            // `meaning_only_note` below needs, independent of scope/kind.
            let leg = serve::lookup::literal_leg(s, query);
            let withheld = leg.withheld;
            let literal_found_any = leg.found_any();
            let stems_only = leg.stem_only();
            let mut out = String::new();
            if hits.is_empty() {
                // A thin answer must name the kind when one was asked for, so
                // it reads as "nothing of that kind" rather than "nothing at
                // all" - the same courtesy `scope` already gets below. When a
                // kind WAS asked for, it also says how many hits of other
                // kinds this ranking found - a bare "no matches" there would
                // be a lie by omission (see `other_kind_hint`'s own doc
                // comment).
                let kind_note = if kinds.is_empty() {
                    String::new()
                } else {
                    format!(
                        " of kind {}{}",
                        serve::lookup::kind_names(&kinds),
                        serve::lookup::other_kind_hint(unfiltered_count)
                    )
                };
                match scope {
                    Some(sc) => out.push_str(&format!(
                        "no matches for '{query}'{kind_note} in scope '{sc}'. Drop 'scope' to search \
                         everywhere, or pass scope alone to see everything it holds.\n"
                    )),
                    None => out.push_str(&format!("no matches for '{query}'{kind_note}\n")),
                }
            }
            // A CAP, AND IT SAYS SO. Reported from a real session and
            // reproduced: a single common word returned 270,000 characters
            // across 797 items, which the caller's own transport then cut off
            // at an arbitrary point. An answer that has to be truncated by
            // something downstream is not an answer, and a silent truncation
            // reads as "that is all there is".
            //
            // The whole set is still reachable - narrow the query, or ask for
            // one by id with get - and the line below says exactly how much is
            // not shown, because a cap nobody is told about is the same defect
            // in a politer form.
            //
            // A SECOND CAP, ON CHARACTERS (2.6.3). 25 whole Report bodies came to
            // 115k to 175k characters and Claude Code refused the answer. The
            // hit lines are held to `LOOKUP_MAX_CHARS`: the long bodies are
            // cut to a first part (with their id and "use get for the rest"),
            // the short rules stay whole, and the rank is untouched.
            const MAX_HITS: usize = 25;
            let shown: Vec<(String, String, String)> = hits
                .iter()
                .take(MAX_HITS)
                .map(|hit| (hit.id.clone(), format!("{} ({:?}): ", hit.id, hit.item.kind), hit.item.text.clone()))
                .collect();
            let exact_first = hits.first().is_some_and(|hit| hit.id == query.trim());
            let (lines, cut) = lookup_lines_for(&shown, LOOKUP_MAX_CHARS - LOOKUP_NOTES_ROOM, exact_first);
            out.push_str(&lines);
            // Every hit shown came from the meaning leg alone, nothing
            // literally matched the query at all - say so, since an answer
            // built entirely from semantic extras otherwise looks exactly
            // like an ordinary literal result (see `meaning_only_note`'s own
            // doc comment).
            if !hits.is_empty() {
                if let Some(note) = serve::lookup::meaning_only_note(literal_found_any) {
                    out.push_str(note);
                    out.push('\n');
                }
                // Nothing held the exact words: the literal hits above stand
                // on word stems alone. Said in one plain line.
                if stems_only {
                    out.push_str(serve::lookup::stem_match_note());
                    out.push('\n');
                }
            }
            // No literal answer (no matches, meaning-only or stem-only hits):
            // a memory search is one source, not the end of the road.
            if let Some(hint) = serve::lookup::look_in_files_hint(hits.is_empty(), literal_found_any, stems_only) {
                out.push_str(hint);
                out.push('\n');
            }
            if hits.len() > MAX_HITS {
                out.push_str(&format!(
                    "({} more match(es) not shown, of {} in total. Add a word to narrow it, or ask for one by id with get.)\n",
                    hits.len() - MAX_HITS,
                    hits.len()
                ));
            }
            if withheld > 0 {
                out.push_str(&format!(
                    "({withheld} match(es) held back: their own expiry date has passed. Ask for one by id with get if you need it.)\n"
                ));
            }
            if let Some(note) = serve::lookup::left_out_note(evaluations_left_out, "kind: report or include_evaluations: true") {
                out.push_str(&note);
                out.push('\n');
            }
            if cut > 0 {
                out.push_str(&format!(
                    "({cut} result(s) above were cut to fit about {LOOKUP_MAX_CHARS} characters. Each says where it was cut; ask for the whole text with get and the id.)\n"
                ));
            }
            Ok(out)
        })
        .await
    }

    #[tool(description = "Library lane: reads the owner's everyday knowledge - recipes, books, a training log, expenses - kept apart from the code lane; nothing here is ever injected, ranked against a rule, or counted toward any cap. Use shelve to write instead. No arguments lists the shelves and how much each holds; shelf lists that shelf's live entries (label narrows it); id returns one entry whole, retired or not, marked '(retired)' if so; query searches live entries, optionally within one shelf. Read-only. A search never answers 'nothing' - it hands back the shelf, or the shelf list, to read instead, since the words asked with are rarely the words written. Replies with the requested listing or entry, or that fallback.", annotations(title = "Read the library", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn library(&self, Parameters(args): Parameters<LibraryArgs>) -> String {
        const SHOWN: usize = 50;
        let Some(path) = self.library.clone() else {
            return "no library is configured for this server, so nothing can be read from it. This is not the same as an empty library - tell the owner the library path is not wired up.".to_string();
        };
        let lib = match ::library::Library::open(path.as_path()) {
            Ok(lib) => lib,
            Err(e) => return e,
        };
        if let Some(id) = args.id {
            return match lib.get(id) {
                Ok(Some(entry)) => ::library::render_entry(&entry),
                Ok(None) => format!("no entry {id} in the library"),
                Err(e) => e,
            };
        }
        if let Some(query) = args.query.as_deref().filter(|q| !q.trim().is_empty()) {
            return match lib.search(query, args.shelf.as_deref()) {
                Ok(found) => ::library::render_found(&found, SHOWN),
                Err(e) => e,
            };
        }
        match args.shelf.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(shelf) => match lib.entries(shelf, args.label.as_deref()) {
                // The size of the SHELF, never of the narrowed list: a count
                // that shrinks with the filter reads as "that is all there is".
                Ok(entries) => {
                    let total = lib.entries(shelf, None).map(|all| all.len()).unwrap_or(entries.len());
                    ::library::render_shelf(shelf, &entries, SHOWN, total)
                }
                Err(e) => e,
            },
            None => match lib.shelves() {
                Ok(shelves) => ::library::render_shelves(&shelves),
                Err(e) => e,
            },
        }
    }

    #[tool(description = "Library lane: files one new entry on an existing shelf, or corrects or retires one by id - never the code lane. Use remember instead for code or how to work, never the owner's own life. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, naming the shelves that exist, when none fits, unless new_shelf_named_by_owner repeats the owner's new name - then it is created (refused at the ceiling) and the entry filed on it in one call. Refused on a near-duplicate already there, pointing at it; refused past roughly 600 characters unless one_thing_because names the single thing the entry is. retire (id alone) removes it from the listing and search; library still shows it by number, refused without id, with a title/body/label change, or without retire_because. Replies 'filed <id>', 'revised <id>' or 'retired <id>', or the refusal text.", annotations(title = "Shelve a library entry", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn shelve(&self, Parameters(args): Parameters<ShelveArgs>) -> String {
        if let Some(queued) = self.capture("shelve", &args) {
            return queued;
        }
        if args.retire && args.id.is_none() {
            return "REFUSED: retire needs an id - name the entry to retire, exactly as the shelf listing \
                     shows it. Nothing was changed."
                .to_string();
        }
        {
            let key = pile_key(&args);
            let mut asked = self.asked_piles.lock().unwrap();
            let already = asked.contains(&key);
            if let Err(why) = refuse_a_pile(&args, already) {
                asked.insert(key);
                return why;
            }
        }
        let Some(path) = self.library.clone() else {
            return "no library is configured for this server, so nothing can be filed. Tell the owner the library path is not wired up - do not fall back to remember for everyday knowledge.".to_string();
        };
        let lib = match ::library::Library::open(path.as_path()) {
            Ok(lib) => lib,
            Err(e) => return e,
        };
        if let Some(id) = args.id {
            // THE SILENT MOVE THIS PREVENTS: `revise` works on the number
            // alone, so naming another shelf must not be ignored and answered
            // with "revised" - an agent that thought it moved an entry got a
            // success and the entry never went anywhere. Retire reuses the
            // same guard: it is exactly as wrong to retire entry 4 while
            // believing it lives on 'sport' when it is really on 'eten'.
            match lib.get(id) {
                Ok(Some(entry)) if !entry.shelf.eq_ignore_ascii_case(args.shelf.trim()) => {
                    return format!(
                        "REFUSED: entry {id} is on shelf '{}', not on '{}'. Correcting works on the entry where                          it is. If it is on the wrong shelf, say so to the owner - moving an entry is his own                          command, and it keeps the number and the history. Name its own shelf to correct it.",
                        entry.shelf,
                        args.shelf.trim()
                    );
                }
                Ok(None) => return format!("REFUSED: there is no entry {id} - check the number in the shelf listing"),
                Err(e) => return e,
                _ => {}
            }
            if args.retire {
                // ONE THING PER CALL. A retire that also snuck in a body
                // change would leave no way to tell, later, whether the new
                // wording was ever actually read before the entry vanished
                // from the shelf - retire it, or correct it, never in the
                // same breath.
                let body_change =
                    !args.title.trim().is_empty() || !args.body.trim().is_empty() || !args.labels.is_empty();
                if body_change {
                    return "REFUSED: retire cannot share a call with a title, body or label change - one \
                             thing per call. Retire this entry on its own; if it also needs correcting, do \
                             that as a separate call, before or after."
                        .to_string();
                }
                let why = args.retire_because.as_deref().unwrap_or("");
                return match lib.retire(id, why) {
                    Ok(()) => format!(
                        "retired {id} - it is out of the shelf listing and out of search, and stays fully \
                         readable whole by its own number"
                    ),
                    Err(refusal) => format!("REFUSED: {refusal}"),
                };
            }
            let labels = if args.labels.is_empty() { None } else { Some(args.labels.as_slice()) };
            let body = if args.body.trim().is_empty() { None } else { Some(args.body.as_str()) };
            let title = if args.title.trim().is_empty() { None } else { Some(args.title.as_str()) };
            return match lib.revise(id, title, body, labels) {
                Ok(()) => format!(
                    "revised {id} - what it said before stays readable, and its number did not change"
                ),
                Err(refusal) => format!("REFUSED: {refusal}"),
            };
        }
        if let Err(why) =
            open_a_new_shelf_if_named_by_owner(&lib, &args.shelf, args.new_shelf_named_by_owner.as_deref())
        {
            return why;
        }
        match lib.add(&args.shelf, &args.title, &args.body, &args.labels) {
            Ok(id) => format!("filed {id} on shelf {}", args.shelf.trim()),
            Err(refusal) => format!("REFUSED: {refusal}"),
        }
    }

    #[tool(description = "Code lane: judges an item you were served or looked up. Default records that it HELPED, which clears noise recorded before it (a later noise mark still counts - the newest verdict wins). Pass noise:true for the opposite. A verdict is about a PLACE: the file, directory, command, tool or moment the item is bound to where it last fired in this session, or the one you name in `place` (one of the places `get` shows). Two noise marks at the SAME place (since the last useful mark there, or since the last change to its text, check or bindings) silence the item at that place only - it is still served elsewhere; marks at three different places, or two marks with no place, silence it everywhere. The item stays fully findable via lookup, and a rule whose check can refuse is never silenced this way. A useful mark at a place clears that place's noise only; one with no place clears all. A second call THIS SESSION for the same id with the same verdict writes nothing and says so, unless the earlier one was set aside by the Stop (not an attested THOR call), in which case it is written again and the reply says why, or unless the item fired in 10 more sessions since, in which case it is owed again and written; a different verdict is written and the earlier one is named in the reply. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused when the item is not live (retracted or archived) - there is nothing to judge. A pinned (Always-bound) item is the owner's standing choice: a useful mark on it is recorded (a re-read found it still right and still needed at every start; it stays pinned), but a noise mark is refused with nothing written - correct its text with revise, or tell the owner it may not belong pinned; never unpin it yourself. Replies with the verdict recorded and its event sequence, or the refusal text.", annotations(title = "Record a verdict", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    async fn mark(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<MarkArgs>) -> String {
        refuse_a_secret!(raw);
        // A repeat of the SAME verdict on the SAME id, from THIS process, is
        // caught before anything else runs - before even a replica's own
        // queue - see `mark_history`'s own doc comment for why a process
        // boundary is the only session boundary this server can observe.
        // Nothing is written and nothing is queued: the store (or the drain,
        // for a replica) never sees a second identical judgement to count.
        //
        // EXCEPT WHEN THE ITEM WAS OWED AGAIN,. Measured
        // (Printer-stuff eval 1): six items judged earlier in a long session
        // fired 40+ more times since, doctor listed them as owed again, and
        // this refusal had no way to pay that debt down in the same session
        // - the project's own debt count stayed put no matter how many more
        // times the item fired. So this refusal is no longer unconditional:
        // it holds here, immediately, ONLY for a replica repeat (`prev.seq:
        // None` - `capture` below never hands this process a real event seq
        // to count firings against, so there is nothing here that could ever
        // decide "owed again" for one). An AUTHORITY repeat (`prev.seq:
        // Some`) is deferred into `self.blocking` below instead, where the
        // real store can count `item_served` events since that seq - see the
        // matching check inside the closure for the rest of this reasoning.
        let previous = self.mark_history.lock().unwrap_or_else(|p| p.into_inner()).get(&args.id).copied();
        if let Some(prev) = previous {
            if prev.noise == args.noise && prev.seq.is_none() {
                return format!(
                    "already judged {} this session{}; not counted again",
                    prev.verdict_word(),
                    prev.seq_suffix()
                );
            }
        }
        if let Some(queued) = self.capture("mark", &args) {
            // Replica mode keeps queuing exactly as before - the reply below
            // is unchanged for a first verdict on this id. What changes is
            // bookkeeping only: recording what was queued (with no real
            // event seq to name - the drain has not run yet) so a REPEAT
            // within this same session is caught above next time, the same
            // way an authority write is.
            self.mark_history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(args.id.clone(), MarkRecord { noise: args.noise, seq: None });
            return match previous {
                Some(prev) => format!(
                    "{queued} - this session's earlier {}{} stands in history; the later verdict is the one \
                     that stands",
                    prev.verdict_word(),
                    prev.seq_suffix()
                ),
                None => queued,
            };
        }
        let stamp = self.stamp("mark", meta, raw);
        let mark_history = self.mark_history.clone();
        let id_for_history = args.id.clone();
        let noise = args.noise;
        self.blocking(move |s| {
            // THE AUTHORITY HALF OF THE "OWED AGAIN" CHECK (see the doc
            // comment above this function's own early, replica-only refusal
            // for the reasoning). `previous.seq` is `Some` here, never
            // `None`: a `None` (replica) repeat already returned before this
            // closure was ever built. Counted with `get_events_by_entity`
            // rather than `serve::usefulness::served_since_last_verdict`
            // (which folds the WHOLE log and resets on ANY verdict, not this
            // session's own earlier one specifically) because the question
            // here is narrower and exact: how many `item_served` events does
            // THIS id carry with a seq past THIS session's own earlier
            // verdict, regardless of what any other session judged before or
            // after it.
            let mut owed_again_note = String::new();
            if let Some(prev) = previous {
                // AN EARLIER VERDICT THE STOP SET ASIDE (it was not an
                // attested THOR call) counts for nothing, so giving it
                // again is not a repeat: write it afresh and say so.
                let set_aside = prev.seq.and_then(|seq| {
                    let events = s.events_of_kinds(&[thor_core::event_store::EventKind::GateStoodAside], 0).ok()?;
                    let verdict = model::store::recorded_write_verdicts(&events).remove(&seq)?;
                    (!verdict.attested).then_some(verdict.why)
                });
                let revised_since = prev.seq.is_some_and(|seq| {
                    let Ok(events) = s.get_events_by_entity(&args.id) else { return false };
                    events
                        .iter()
                        .filter(|e| e.seq > seq && e.kind == thor_core::event_store::EventKind::FactRevised)
                        .any(|e| revise_changed_the_rule(&events, e.seq))
                });
                let set_aside = match (set_aside, revised_since) {
                    (None, true) => Some("the item was revised after it, so it judged the old version".to_string()),
                    (other, _) => other,
                };
                if let Some(why) = set_aside {
                    owed_again_note = format!(
                        "this session's earlier {}{} was SET ASIDE and counted for nothing ({why}); this one is \
                         written afresh. ",
                        prev.verdict_word(),
                        prev.seq_suffix()
                    );
                } else if prev.noise == noise {
                    let prev_seq = prev.seq.unwrap_or_else(|| {
                        unreachable!("a seq:None repeat already returned before self.blocking")
                    });
                    // Once per session, like every judgement count.
                    let fired_since = s
                        .get_events_by_entity(&args.id)
                        .map(|events| {
                            events
                                .iter()
                                .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.seq > prev_seq)
                                .map(|e| e.session_id.as_str())
                                .collect::<std::collections::HashSet<_>>()
                                .len()
                        })
                        .unwrap_or(0);
                    if fired_since < serve::usefulness::JUDGEMENT_DEBT_AFTER {
                        return Err(format!(
                            "already judged {} this session{}; not counted again",
                            prev.verdict_word(),
                            prev.seq_suffix()
                        ));
                    }
                    owed_again_note = format!(
                        "judged {} again: it fired in {fired_since} more sessions since this session's earlier verdict \
                         (event seq {prev_seq}), so it was owed a fresh one; ",
                        prev.verdict_word()
                    );
                }
            }
            // A VERDICT ON SOMETHING THAT IS GONE IS NOT A VERDICT. Measured
            // Doctor named four items owed a judgement, all four
            // retracted, and marking one moved the counter to three. So the
            // debt could be paid with the dead, which makes the number
            // worthless - and the question itself ("did it belong where it
            // fired") has no honest answer for an item nobody serves any more.
            let live = serve::live::live_items(s);
            let Some(live_item) = live.iter().find(|li| li.id == args.id) else {
                return Err(format!(
                    "'{}' is not live - it was retracted or archived, so it fires nowhere and there is nothing \
                     to judge. Nothing was recorded. If it should fire again, that is a fresh remember; if you \
                     meant a different item, check the id in the block you were served.",
                    args.id
                ));
            };
            // A PINNED ITEM IS RE-READ, NEVER CALLED NOISE. A pin
            // is the owner's standing choice (`serve::decay::DecayContext::
            // is_stale` ignores every noise mark on an `Always`-bound item
            // outright), so a noise verdict could only be read by nothing, and
            // it would be a way to say "unpin this" without the owner. What the
            // evaluation asks of a pinned note is a RE-READ: a useful mark says
            // it is still right and still needed at every start, and a revise
            // makes its text right or shorter. A useful mark is therefore
            // recorded; a noise mark is refused, with the two honest exits.
            // Checked before any write, and before `mark_history` is touched.
            let pinned = serve::usefulness::is_pinned(&live_item.item.bindings);
            if pinned && noise {
                return Err(format!(
                    "pinned: '{}' is served at every session start by the owner's choice, so it is never called noise. \
                     If what it says is no longer fully right, correct it with mcp__thor__revise (its text, made right \
                     or shorter). If you think it should not be pinned any more, tell the owner and let them decide - \
                     do not unpin it yourself. If it is still right and still needed at every start, \
                     mcp__thor__mark(id: \"{}\") records that. Nothing was recorded",
                    args.id, args.id
                ));
            }
            // A VERDICT ON SOMETHING THAT NEVER FIRED IS NOT A VERDICT
            // The question a mark answers is "did it belong
            // where it fired", and an item that has never been served
            // anywhere has no answer to give. Measured on a copy of a real
            // store: blind marks went through on items picked by name, which
            // turns the judgement debt into a count anyone can pay without
            // reading anything.
            let ever_served = s
                .get_events_by_entity(&args.id)
                .map(|events| events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemServed))
                .unwrap_or(false);
            if !ever_served {
                return Err(format!(
                    "'{}' has never fired anywhere - it was never served to a session, so there is no place it \
                     fired to judge. Nothing was recorded. Judge an item once it has actually come up; if you \
                     meant a different item, check the id in the block you were served.",
                    args.id
                ));
            }
            // THE PLACE THIS VERDICT IS ABOUT: the one the marker
            // named, which must be one of the places the item is bound to, else
            // the binding the item last fired through in THIS session. An item
            // that did not fire here (or fired with no place of its own)
            // records no place, and counts for everywhere, as a verdict always did.
            let place: Option<String> = match args.place.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                Some(named) => match serve::rank::resolve_place(&live_item.item, named) {
                    Ok(label) => Some(label),
                    Err(problem) => return Err(problem),
                },
                None => s
                    .get_events_by_entity(&args.id)
                    .ok()
                    .and_then(|events| {
                        events
                            .iter()
                            .rev()
                            .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed && e.session_id == stamp.column())
                            .filter_map(|e| serde_json::from_str::<model::served::ItemServed>(&e.body).ok().and_then(|b| b.trigger))
                            .find_map(|trigger| serve::rank::places_of_trigger(&live_item.item, &trigger).into_iter().next())
                    }),
            };
            let now = serve::time::now_iso8601();
            let att = stamp.att();
            let written = if noise {
                serve::mark::record_noise_at(s, stamp.column(), LINEAGE_ID, ACTOR, &serve::mark::MarkVerdict { marked_at: &now, id: &args.id, att: Some(&att), place: place.as_deref() })
            } else {
                serve::mark::record_useful_at(s, stamp.column(), LINEAGE_ID, ACTOR, &serve::mark::MarkVerdict { marked_at: &now, id: &args.id, att: Some(&att), place: place.as_deref() })
            };
            match written {
                Ok(event) => {
                    mark_history
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(id_for_history, MarkRecord { noise, seq: Some(event.seq) });
                    let mut reply = mark_reply(&*s, &args.id, noise, place.as_deref(), pinned, serve::sweep::can_refuse(&live_item.item));
                    // The "stands in history" clause is about a DIFFERENT
                    // earlier verdict this session gave way to - never about
                    // the SAME verdict written again because it was owed
                    // again (`owed_again_note`, prepended below, already
                    // says everything that case needs said). Before the
                    // "owed again" repeat existed, reaching this line with
                    // `previous.is_some()` always meant a different verdict
                    // - the same-verdict case returned earlier, before any
                    // write - so this guard was implicit; now it has to be
                    // explicit.
                    if let Some(prev) = previous {
                        if prev.noise != noise && owed_again_note.is_empty() {
                            reply.push_str(&format!(
                                " - this session's earlier {}{} stands in history; the later verdict is the one \
                                 that stands",
                                prev.verdict_word(),
                                prev.seq_suffix()
                            ));
                        }
                    }
                    // Named last, the way every write tool's reply names it:
                    // the Stop reads it back to tie this call to its event.
                    Ok(format!("{owed_again_note}{reply} - {} (event seq {})", verdict_standing(&att), event.seq))
                }
                Err(e) => Err(format!("could not record the mark: {e}")),
            }
        })
        .await
    }

    #[tool(description = "Code lane: reports what the memory holds right now - live item counts per kind, how many Rule/Orientation items exist, how many were declared but have never once fired, how many were served repeatedly without ever being marked useful, and how many carry no falsifier. Use get or history instead for one specific item. Read-only, takes no arguments. Replies with a 'THOR <version>' line first, so a pasted reply always names the build, then one count per line.", annotations(title = "Show memory status", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn status(&self) -> String {
        self.blocking(move |s| {
            let st = serve::status::store_status(s);
            // Why: a pasted status reply carried no build
            // number at all, so a bug report could not say which THOR was
            // running except by build log or git tag - see
            // `thor_core::is_version_flag`'s own doc comment for the fuller
            // survey this line is one half of (the other half is every
            // binary's own `--version`).
            let mut out = format!("THOR {}\n", env!("CARGO_PKG_VERSION"));
            for row in &st.counts {
                out.push_str(&format!("{:?}: {}\n", row.kind, row.count));
            }
            out.push_str(&format!(
                "fireable total (Rule + Orientation): {}\n\
                 declared, never fired: {}\n\
                 served repeatedly, never marked useful: {} (a count, not a filter)\n\
                 retired as noise (called noise {}+ times, never marked useful): {}\n\
                 missing falsifier: {}\n",
                st.fireable_total,
                st.declared_never_fired,
                st.served_never_marked,
                serve::decay::NOISE_MARKS_BEFORE_STALE,
                st.decayed,
                st.missing_falsifier
            ));
            Ok(out)
        })
        .await
    }

    #[tool(description = "Code lane: walks one item's whole life by id, oldest first - every declare, revise and retraction, each with its sequence number, revision hash and author. Use get instead for only the current version. Read-only; nothing is ever deleted from the log, so this still answers for a retracted item - read it before you revise or retract again. Consecutive item_served events (hundreds, for a rule that fires often) are summarised as ONE line with a count and the date range; every other event is kept in full; pass all: true for the full raw history. For a long life pass since_seq (only the events from that sequence number on) and last (only the newest N): an answer never holds more than about 20,000 characters, and one that would says how many older lines it left out. Replies with one line per revision, or the plain 'no history for id X' for an unknown id (not an error).", annotations(title = "Show item history", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn history(&self, Parameters(args): Parameters<HistoryArgs>) -> String {
        self.blocking(move |s| match model::store::history(s, &args.id) {
            Ok(log) if log.is_empty() => Ok(format!("no history for id '{}'", args.id)),
            Ok(log) => Ok(history_answer(&log, &args)),
            Err(e) => Err(e.to_string()),
        })
        .await
    }

    #[tool(description = "Code lane: removes an item that is simply WRONG or no longer applies - it stops being live everywhere (session start, the moment of action, lookup), but nothing is deleted, and history still walks it. Use revise instead when the item merely changed. A reason is required; a blank one is refused. A rule marked costly or irreversible is refused on a reason that would fit any rule: the reason must name that rule's own command, file or moment, or quote what replaced it. A PINNED note is the owner's standing choice and passes the unpin rule: the reason must be at least 20 characters and the retract is refused while the note's own check holds, it got a useful mark in the last 90 days or it was revised in the last 30 days (rewrite its text with revise instead), unless the reason quotes, between double quotes, the owner's own whole message about that note. A rule whose check bites is refused unless the reason names, by id, a live item whose check covers it; the refusal prints the revise that carries the check over. On a replica this queues instead of writing ('queued for the main machine' is not an error). Bringing the fact back later is a fresh remember, never a revise of the tombstone. Replies 'retracted <id> (<reason>) (event seq N)', or the refusal text.", annotations(title = "Retract an item", read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false))]
    async fn retract(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<RetractArgs>) -> String {
        refuse_a_secret!(raw);
        // THOR's own open point is never a writer's to close: it
        // closes itself at the first evaluation start after its subject
        // settles. Refused before anything is queued or written; the store's
        // fence is the authority, this is the plain first message.
        if model::store::is_machine_point_id(args.id.trim()) {
            return format!(
                "{}. Nothing was written. What clears it is in its own text (get shows it): for a project with no \
                 registered working copy, the owner registers the folder; for a working tree that is mid-change, the \
                 change is committed or dropped. The next evaluation start then closes the point by itself.",
                model::store::MACHINE_POINT_REFUSAL
            );
        }
        let replica_takedown = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| serve::unpin_gate::is_pinned(&existing.bindings))
        };
        let replica_loosen = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| model::store::is_owner_approval(&existing))
        };
        if let Some(queued) = self.capture("retract", &args) {
            return if replica_takedown {
                format!("{queued} {REPLICA_TAKEDOWN_NOTE}")
            } else if replica_loosen {
                format!("{queued} {REPLICA_LOOSEN_NOTE}")
            } else {
                queued
            };
        }
        let stamp = self.stamp("retract", meta, raw);
        let root = self.root.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let mut att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            // A rule that needs the owner's go is retracted only on his own words.
            let owner_rule = model::store::show(s, &args.id).ok().is_some_and(|existing| model::store::is_owner_approval(&existing));
            if owner_rule {
                serve::unpin_gate::owner_rule_go(
                    s,
                    &args.id,
                    Some(&args.reason),
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    &["this retracts it".to_string()],
                    "reason",
                )?;
            }
            // A retract of a pinned note takes it down: the same gate as the unpin tool, and
            // its refusal says to rewrite the text or bring the owner's own words.
            if let Ok(existing) = model::store::show(s, &args.id) {
                if serve::unpin_gate::is_pinned(&existing.bindings) {
                    let root = root.as_deref().cloned().or_else(|| std::env::current_dir().ok()).unwrap_or_default();
                    let (_, stamped) = serve::unpin_gate::judge(
                        s,
                        &existing,
                        Some(&args.reason),
                        &root,
                        session.session_id.as_deref(),
                        serve::time::now_unix(),
                        serve::unpin_gate::Takedown::Retract,
                    )?;
                    att.unpin = Some(stamped);
                }
            }
            let lost = model::store::show(s, &args.id).ok().and_then(|item| lost_check_warning(s, &item));
            // His quoted words are the decision: one call takes the rule down, whatever its check says.
            let retracted = if owner_rule {
                model::store::retract_on_owner_words(s, stamp.column(), LINEAGE_ID, ACTOR, &args.id, &args.reason, Some(&att))
            } else {
                model::store::retract(s, stamp.column(), LINEAGE_ID, ACTOR, &args.id, &args.reason, Some(&att))
            };
            match retracted {
                Ok(event) => Ok(format!(
                    "retracted {} ({}) (event seq {}){}",
                    args.id,
                    args.reason.trim(),
                    event.seq,
                    lost.map(|w| format!(" - {w}")).unwrap_or_default()
                )),
                Err(e) => Err(format!("refused: {e}")),
            }
        })
        .await
    }

    #[tool(description = "Code lane: settles an item with more than one current head - what get reports as DIVERGED, from two machines revising the same fact apart. Read history first; never guess which head is real. Name the surviving revision hash in keep and every other current head in discard - leaving one out fails rather than silently discarding it. On a replica this queues instead of writing ('queued for the main machine' is not an error). The head set is rechecked under the write lock, so a head that appears mid-decision fails the call loudly instead of being dropped. Replies 'resolved <id> onto <keep> (event seq N)', or the refusal text.", annotations(title = "Resolve a divergence", read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false))]
    async fn resolve(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<ResolveArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(queued) = self.capture("resolve", &args) {
            return queued;
        }
        let stamp = self.stamp("resolve", meta, raw);
        let resolve_root = self.root.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            let att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            refuse_a_resolve_that_loosens(s, &args, resolve_root.as_deref().map(PathBuf::as_path), session.session_id.as_deref())?;
            match model::store::resolve(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &args.id,
                &args.keep,
                &args.discard,
                Some(&att),
            ) {
                Ok(event) => Ok(format!("resolved {} onto {} (event seq {})", args.id, args.keep, event.seq)),
                Err(e) => Err(format!("could not resolve: {e}")),
            }
        })
        .await
    }

    #[tool(description = "Code lane: answers who defines and who uses one symbol name - the question to ask before changing a function, struct or variable, since the reference list IS the blast radius. Use outline instead to see everything one file declares. Read-only. Resolution is by bare name only, so two unrelated things sharing a name come back together - open the files rather than treating the list as a conclusion. Replies with every definition and use site as file:line, the indexed commit, and whether the checkout has since moved on.", annotations(title = "Find symbol usage", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn where_used(&self, Parameters(args): Parameters<WhereUsedArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return NO_CODE_INDEX.to_string();
        };
        let limit = args.limit.unwrap_or(30).clamp(1, 200);
        match serve::lookup::where_used(&code.index_db, &code.repo, &args.name, limit) {
            Err(e) => format!("where_used failed: {e}"),
            Ok(usage) => {
                if usage.defined_at.is_empty() && usage.referenced_at.is_empty() {
                    return format!(
                        "the index knows no symbol named '{}'. {} {}",
                        args.name,
                        drift_line(&usage.provenance),
                        usage.notes.join(" ")
                    );
                }
                let mut out = format!("{}\n", drift_line(&usage.provenance));
                out.push_str(&format!("defined at ({}):\n", shown_of(usage.defined_at.len(), usage.defined_total)));
                for s in &usage.defined_at {
                    out.push_str(&format!("  {}:{}\n", s.path, s.line));
                }
                out.push_str(&format!("used at ({}):\n", shown_of(usage.referenced_at.len(), usage.referenced_total)));
                for s in &usage.referenced_at {
                    out.push_str(&format!("  {}:{}\n", s.path, s.line));
                }
                for note in &usage.notes {
                    out.push_str(note);
                    out.push('\n');
                }
                out
            }
        }
    }

    #[tool(description = "Code lane: lists what one file declares, in line order - its shape without reading the whole thing. Use where_used instead to find every caller of one symbol. Takes a repository-relative path. Read-only. States plainly when the index has never seen that path, which differs from 'this file defines nothing' - a file added since the last index build falls in the first case. Replies with one line per definition (name and line number), or the plain 'not indexed' or 'defines nothing' text.", annotations(title = "Outline a file", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn outline(&self, Parameters(args): Parameters<OutlineArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return NO_CODE_INDEX.to_string();
        };
        // Claude Code's Edit gives an absolute path; the index holds repository-relative ones.
        let wanted = serve::lookup::repo_relative(&code.repo, &args.path);
        match serve::lookup::outline(&code.index_db, &wanted) {
            Err(e) => format!("outline failed: {e}"),
            Ok(None) => format!(
                "'{}' is not in the code index - check the path is repository-relative, or the \
                 file was added after the index was last built",
                args.path
            ),
            Ok(Some(names)) if names.is_empty() => {
                format!("'{}' is indexed but defines no named symbols", args.path)
            }
            Ok(Some(names)) => {
                let mut out = format!("{} ({} definitions):\n", args.path, names.len());
                for (name, line) in &names {
                    out.push_str(&format!("  {line}: {name}\n"));
                }
                out
            }
        }
    }

    #[tool(description = "Code lane: searches the indexed SOURCE CODE of the current project, not the memory - a case-insensitive substring search. Use lookup instead for facts stored in memory, or where_used for one symbol's callers. Read-only. Every answer names the commit the text was read at and whether the working copy has since moved on - open the real file before trusting a line number. States plainly when no code index is configured, rather than returning an empty result. Replies with up to 10 matching snippets as path:start-end plus text.", annotations(title = "Search the code", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn search_code(&self, Parameters(args): Parameters<SearchCodeArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return NO_CODE_INDEX.to_string();
        };
        let limit = args.limit.unwrap_or(10).clamp(1, 50);
        match serve::lookup::search_code(&code.index_db, &code.repo, &args.query, limit) {
            Err(e) => format!("code search failed: {e}"),
            Ok(answer) => {
                let drift = drift_line(&answer.provenance);
                if answer.hits.is_empty() {
                    return format!("no code matches '{}'. {drift}", args.query);
                }
                let mut out = format!("{drift}\n");
                for hit in &answer.hits {
                    out.push_str(&format!(
                        "{}:{}-{}\n{}\n\n",
                        hit.path, hit.start_line, hit.end_line, hit.text
                    ));
                }
                if let Some(note) = &answer.note {
                    out.push_str(note);
                    out.push('\n');
                }
                out
            }
        }
    }
}

/// What replaying one captured call did at the authority.
///
/// Deliberately two cases and not a bool: the drain has to be able to PRINT
/// what happened, and "refused because the falsifier is missing" is the only
/// thing that will ever tell the owner why a thought he wrote on his phone is
/// not in his memory.
#[derive(Debug, Clone)]
pub enum CapturedOutcome {
    /// The write landed. Carries the tool's own success line.
    Applied(String),
    /// The write did not land, with the reason: the gate refused it, the
    /// arguments would not parse, or this build does not know that tool.
    NotApplied(String),
}

/// Every tool this build can replay from a capture inbox.
///
/// THE HANDSHAKE THIS EXISTS FOR. A replica queues CALLS, and the authority
/// replays them; if the replica runs a newer build it can queue a call this
/// one has never heard of. Discovering that one op at a time, in the middle of
/// applying a batch, would ack the batch anyway and lose the write, with a message
/// claiming it had been kept. With this list the
/// drain can check the WHOLE batch before applying any of it and stop.
///
/// Kept beside `apply_captured` and asserted against it by
/// `mcp/tests/replica_never_writes_locally.rs`, so a new tool cannot be
/// replayable-but-unlisted or listed-but-unreplayable.
pub const REPLAYABLE_TOOLS: &[&str] =
    &["remember", "revise", "retract", "pin", "unpin", "resolve", "mark", "shelve"];

/// The captures in `ops` naming a tool THIS build cannot replay, deduplicated
/// and in a stable order. Empty means the batch can be applied in full.
pub fn unreplayable_tools(ops: &[InboxOp]) -> Vec<String> {
    let mut unknown: Vec<String> = ops
        .iter()
        .map(|op| op.tool.clone())
        .filter(|tool| !REPLAYABLE_TOOLS.contains(&tool.as_str()) && tool.as_str() != serve::copy_eval::LEGACY_ATTEST_TOOL)
        .collect();
    unknown.sort();
    unknown.dedup();
    unknown
}

impl ThorMcpServer {
    /// Replay one captured call against THIS store, as if the caller had made
    /// it here. The write gate runs now, at the authority, which is the whole
    /// reason the capture kept the CALL instead of a finished item.
    ///
    /// WHY THE CLASSIFICATION MATCHES THE SUCCESS SHAPE AND NOT A FAILURE
    /// SHAPE: the tools answer in prose, and their refusals share no single
    /// prefix ("REFUSED: " from the gate on remember/revise, "refused: " from
    /// retract, "invalid 'kind': " from argument parsing). Matching the three
    /// success lines instead means an answer nobody anticipated counts as NOT
    /// applied. That is the safe direction: a capture wrongly reported failed
    /// gets looked at, while one wrongly reported applied is simply gone.
    pub async fn apply_captured(&self, op: &InboxOp) -> CapturedOutcome {
        if self.inbox.is_some() {
            return CapturedOutcome::NotApplied(
                "this server is itself in replica divert mode, so replaying here would only \
                 re-queue the call. Drain into the authority's store, never into a replica."
                    .to_string(),
            );
        }
        let text = match op.tool.as_str() {
            "remember" => match serde_json::from_value::<RememberArgs>(op.args.clone()) {
                Ok(args) => self.remember(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a remember call: {e}"),
            },
            "revise" => match serde_json::from_value::<ReviseArgs>(op.args.clone()) {
                Ok(args) => self.revise(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a revise call: {e}"),
            },
            "retract" => match serde_json::from_value::<RetractArgs>(op.args.clone()) {
                Ok(args) => self.retract(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a retract call: {e}"),
            },
            // THE FOUR THAT LEAKED, wired. Every one of these
            // appends to the log (mark writes an event; pin/unpin go through
            // revise; resolve settles a divergence), and every one of them was
            // running STRAIGHT INTO THE REPLICA'S OWN LOG - the exact thing
            // `capture`'s own doc comment says a replica must never do,
            // because its chain has to stay a pure prefix of the authority's
            // or the next shipment is refused as a fork. `mark` is the worst
            // of the four in practice: every session is nudged to judge what
            // it was served, so it is the write a remote agent makes most.
            "pin" => match serde_json::from_value::<PinArgs>(op.args.clone()) {
                Ok(args) => self.pin(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a pin call: {e}"),
            },
            "unpin" => match serde_json::from_value::<UnpinArgs>(op.args.clone()) {
                Ok(args) => self.unpin(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as an unpin call: {e}"),
            },
            "resolve" => match serde_json::from_value::<ResolveArgs>(op.args.clone()) {
                Ok(args) => self.resolve(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a resolve call: {e}"),
            },
            "mark" => match serde_json::from_value::<MarkArgs>(op.args.clone()) {
                Ok(args) => self.mark(Meta::new(), RawArgs(op.args.clone()), Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a mark call: {e}"),
            },
            // The second lane travels the same road. One inbox, one owner:
            // a library written on the replica could never be reconciled with
            // the one here, so a filing is queued exactly like a fact.
            "shelve" => match serde_json::from_value::<ShelveArgs>(op.args.clone()) {
                Ok(args) => self.shelve(Parameters(args)).await,
                Err(e) => format!("arguments do not parse as a shelve call: {e}"),
            },
            // The reply must not promise "the capture is kept
            // until it applies": the drain acks the batch whether or not a call landed, so
            // the capture is gone. A message that says a write is safe when it is not is
            // worse than no message, so it says where the copy actually is.
            other => format!(
                "unknown captured tool '{other}' - the replica that captured this runs a NEWER \
                 build than this authority, so this call cannot be replayed here and the queue \
                 clears anyway. It is written to the store's own .stranded-captures.jsonl. \
                 Update the authority to the replica's build, then replay it from that file."
            ),
        };
        // Every success line of every captured tool, listed once. A tool whose
        // line is missing here is reported NOT applied even when it landed -
        // the safe direction, per this function's own doc comment: a capture
        // wrongly reported failed gets looked at, one wrongly reported applied
        // is simply gone.
        const LANDED: &[&str] = &[
            "stored ",
            "revised ",
            "retracted ",
            "pinned ",
            "unpinned ",
            "resolved ",
            "marked useful: ",
            "marked noise: ",
            "filed ",
            "retired ",
        ];
        let landed = LANDED.iter().any(|prefix| text.starts_with(prefix));
        if landed {
            CapturedOutcome::Applied(text)
        } else {
            CapturedOutcome::NotApplied(text)
        }
    }
}

/// Whether a tool's answer is a refusal: the write gate's `REFUSED: ...` and the
/// retract tool's `refused: ...`. Such an answer is a failed call, and the client
/// is told so (`isError`), so one that looks only at that flag never reads a
/// refusal as a success. Nothing in THOR reads that flag back as a reason to
/// doubt a write: `serve::attest` and the copy attestation look for a result that
/// is NOT an error and names `event seq N` (or a queued capture), and a refusal
/// holds neither.
pub fn is_refusal_text(text: &str) -> bool {
    text.starts_with("REFUSED") || text.starts_with("refused:")
}

tokio::task_local! {
    /// Set by `blocking` when the tool's own work answered with an error: an argument that
    /// cannot be used, an id that does not exist, a mark that is not taken. Every such answer
    /// is flagged, not only one that opens with the word REFUSED, so "invalid 'kind'", "cannot
    /// revise" and a mark that was not recorded reach the client as failed calls.
    static CALL_FAILED: std::cell::Cell<bool>;
}

/// `result` with `isError` set when its first text is a refusal, or the tool's work failed.
fn flag_a_refusal(mut result: rmcp::model::CallToolResult, failed: bool) -> rmcp::model::CallToolResult {
    let refused = result.content.first().and_then(|c| c.as_text()).is_some_and(|t| is_refusal_text(&t.text));
    if refused || failed {
        result.is_error = Some(true);
    }
    result
}

#[tool_handler]
impl ServerHandler for ThorMcpServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        CALL_FAILED
            .scope(std::cell::Cell::new(false), async {
                let result = self.tool_router.call(tcc).await;
                let failed = CALL_FAILED.with(|failed| failed.get());
                result.map(|result| flag_a_refusal(result, failed))
            })
            .await
    }

    /// Why: `ServerInfo::new` alone leaves `server_info` at
    /// rmcp's own `Implementation::from_build_env()` default, which expands
    /// `env!("CARGO_PKG_VERSION")` (and `CARGO_CRATE_NAME`) INSIDE RMCP'S OWN
    /// crate - verified against rmcp 1.8.0's source
    /// (`Implementation::from_build_env`, `~/.cargo/registry/src/.../
    /// rmcp-1.8.0/src/model.rs`). So a client's server list, and the public
    /// directory, showed the SDK's own name and version, never THOR's - the
    /// only way to know which THOR build answered was a build log or git
    /// tag. `with_server_info` overrides both fields: "thor" (the same name
    /// `ops::install::install_tool_server` already registers this server
    /// under) and this crate's own `CARGO_PKG_VERSION`.
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("thor", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Entry point for the `mcp` binary: open the store (never creating one -
/// see `EventStore::open_existing`'s own doc comment: a typo'd path must
/// never quietly produce a brand-new, healthy-looking empty store) and serve
/// stdio, blocking until the client disconnects.
pub fn run(db: &Path, code: Option<CodeIndexPaths>) -> anyhow::Result<()> {
    run_in(db, code, None, None)
}

/// `run`, told which checkout it was started in so the write gate's
/// neighbourhood toll has somewhere to run its checks (see
/// `model::store::declare_in`). `None` means the toll does not exist for
/// this session, exactly like every other check with no anchor to resolve.
pub fn run_in(db: &Path, code: Option<CodeIndexPaths>, root: Option<PathBuf>, worktree: Option<PathBuf>) -> anyhow::Result<()> {
    let store = EventStore::open_existing(db)?;
    let server = match code {
        Some(paths) => ThorMcpServer::with_code_index(store, paths),
        None => ThorMcpServer::new(store),
    }
    // Same sidecar path the CLI derives, from the one place that derives it.
    .with_vectors(serve::semantic_paths::default_vectors_path(db))
    // The everyday lane, in its own file beside the store. Wired on THIS
    // path only - the stdio server, which is the machine that owns its data.
    // The HTTP replica deliberately gets no library: a replica may not append
    // to anything of its own, and unlike remember/revise there is no capture
    // inbox to divert a filing into. There the two tools say plainly that no
    // library is configured, which is the truth, rather than writing a second
    // copy that could never be reconciled.
    .with_library(library::default_path(db));
    // The session this server writes for (K20, K8(c)): Claude Code starts it
    // in the session's own project folder, so that folder's checkout and
    // project are the session's own, and its session id is in the
    // environment. Only for the refusal that names the one fix to run right
    // here, the pending check of a worktree, and which real calls are the
    // writer's own - the trial's root is always the project's REGISTERED
    // working copy, never this folder.
    let session = serve::teeth::SessionCtx {
        own_checkout: worktree.clone().or_else(|| root.clone()),
        own_project: std::env::current_dir().ok().and_then(|cwd| serve::project::resolve_project(&cwd)),
        session_id: std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|id| !id.trim().is_empty()),
    };
    let server = server.with_session(session);
    let server = match root {
        Some(root) => server.with_root(root),
        None => server,
    };
    let server = match worktree {
        Some(worktree) => server.with_worktree(worktree),
        None => server,
    };
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let service = server.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        Ok(())
    })
}

/// True when `bind` can only be reached from this machine. Anything else -
/// including `0.0.0.0`, which is every interface - is a remote surface.
fn is_loopback_bind(bind: &str) -> bool {
    let host = bind.rsplit_once(':').map(|(h, _)| h).unwrap_or(bind).trim_matches(['[', ']']);
    host == "127.0.0.1" || host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// Serve the same tools over Streamable-HTTP, for ONE purpose: a connector
/// that a session away from the main machine can reach.
///
/// WHY THIS REFUSES TO START WITHOUT A CAPTURE INBOX. A machine that is not
/// the authority must never append to its own log - its chain has to stay a
/// pure prefix of the authority's, or the next shipment is refused as a fork
/// and the only way back is rebuilding the replica (see `thor_core::inbox`).
/// 1.0 made divert mode an environment variable, which meant forgetting to
/// set it did not fail: it quietly produced exactly that fork. Here the port
/// simply does not open without somewhere to queue writes, so the dangerous
/// configuration cannot be reached by forgetting something.
///
/// The transport carries no auth of its own. Run it on a LAN or a private
/// tunnel, behind whatever gate the connector already sits behind - the same
/// rule as `ops::transport`, and the same reason.
pub fn run_http(
    db: &Path,
    bind: &str,
    code: Option<CodeIndexPaths>,
    inbox: Option<PathBuf>,
    allowed_hosts: Vec<String>,
) -> anyhow::Result<()> {
    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };

    // WHY A REMOTE BIND MUST NAME ITS HOSTS. The transport refuses any
    // request whose `Host` header is not on an allow-list, and that list
    // defaults to loopback only - protection against a browser being tricked
    // into reaching a server that is meant to be local. A connector bound to
    // 0.0.0.0 for a NAS is exactly the case that default does not fit: it
    // came up healthy, logged nothing, and answered every real request with
    // `403 Forbidden: Host header is not allowed`. Deployed and
    // found only by calling it. So the mistake is moved to startup, where it
    // is one line instead of an hour.
    if !is_loopback_bind(bind) && allowed_hosts.is_empty() {
        anyhow::bail!(
            "binding {bind} reaches beyond this machine, so every request will arrive with a Host              header this transport refuses by default (403), and nothing in the log will say so.              Name the address clients will actually use, e.g. --allowed-host 10.0.0.50 (a bare              host matches any port). Bind 127.0.0.1 instead if this was only ever meant to be local."
        );
    }

    let Some(inbox) = inbox else {
        anyhow::bail!(
            "refusing to open an HTTP surface without --capture-inbox. A machine reachable over \
             HTTP is not the authority, and a write applied there forks the log away from the \
             main store: the next ship is refused and the replica has to be rebuilt. Give a file \
             to queue writes into, and drain it from the main machine with `sync drain`."
        );
    };

    let store = EventStore::open_existing(db)?;
    let server = match code {
        Some(paths) => ThorMcpServer::with_code_index(store, paths),
        None => ThorMcpServer::new(store),
    }
    .with_vectors(serve::semantic_paths::default_vectors_path(db))
    .with_capture_inbox(inbox.clone());

    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let service = StreamableHttpService::new(
            move || Ok(server.clone()),
            LocalSessionManager::default().into(),
            {
                // Non-exhaustive upstream, so it is built by mutation rather
                // than by a struct literal: a new field there must never
                // become a compile error here.
                let mut cfg = StreamableHttpServerConfig::default();
                if !allowed_hosts.is_empty() {
                    cfg.allowed_hosts = allowed_hosts.clone();
                }
                cfg
            },
        );
        let app = axum::Router::new().nest_service("/mcp", service);
        let listener = tokio::net::TcpListener::bind(bind).await?;
        let actual = listener.local_addr()?;
        println!("THOR replica connector listening on http://{actual}/mcp");
        println!(
            "writes are QUEUED to {} and applied when the main machine drains them - reads answer \
             from this copy of the store",
            inbox.display()
        );
        axum::serve(listener, app).await?;
        Ok::<(), anyhow::Error>(())
    })
}

/// One revision as one history line: a refusal has no item body, so it names
/// the call the hook refused instead, which is what a reader needs to judge
/// whether the refusal was right.
fn history_line(rev: &model::store::Revision) -> String {
    let text = rev.item.as_ref().map(|i| i.text.clone()).unwrap_or_else(|| match (rev.kind.as_str(), &rev.refused_call) {
        ("gate_refused", Some(call)) => format!("refused call: '{call}'"),
        ("gate_refused", None) => "refused call: (the log kept no text for it)".to_string(),
        _ => "(no readable item body at this step)".to_string(),
    });
    let mut out = format!(
        "seq {} {} by {} [{}]: {}",
        rev.seq,
        rev.kind,
        rev.actor,
        &rev.rev_hash[..rev.rev_hash.len().min(12)],
        text
    );
    // Present only on a revision `gate::revise_weakening` judged a weakening
    // (see `store::because_reason`) - so the owner can see, right on this
    // line, why a rule that could refuse a write lost its teeth.
    if let Some(reason) = &rev.because {
        out.push_str(&format!(" (because: {reason})"));
    }
    // THOR's own mark (Q24), from the step's trial record - never from
    // anything a writer passes: an old contains check counted as a tooth
    // although the text does not name it, and the fragment it guards.
    if let Some(mark) = &rev.a4_old_stock {
        out.push_str(&format!(
            " (THOR: old contains check counted as a tooth although the text does not name it - {})",
            mark.describe()
        ));
    }
    // The rule as it stood at this step, so a weakening or a retract can be
    // read - and undone - without guessing what it took away.
    if let Some(stood) = rev.item.as_ref().and_then(model::store::rule_as_it_stood) {
        out.push_str(&format!("\n    as it stood: {stood}"));
    }
    out
}

/// The `history` reply. With `all` every event is one full line. Without it a
/// run of consecutive `item_served` events (hundreds, for a rule that fires
/// often, which drowned the refusals and revisions) is ONE line with the
/// count and the date range; every other event stays in full.
/// `lookup_hit_lines` for a query that IS the first hit's own id. Whoever types a whole id wants
/// that item: it is shown first and as whole as the limit allows, and every other hit (an item
/// that merely mentions the id) is shown short. Otherwise one such lookup brings the item
/// and then some 20,000 characters of long reports that name it.
fn lookup_lines_for(hits: &[(String, String, String)], budget: usize, exact_first: bool) -> (String, usize) {
    if !exact_first || hits.len() < 2 {
        return lookup_hit_lines(hits, budget);
    }
    let (first, rest) = hits.split_at(1);
    let mut short = String::new();
    let mut cut = 0;
    for (id, head, text) in rest {
        if text.chars().count() > LOOKUP_MIN_TEXT_CHARS {
            cut += 1;
        }
        short.push_str(head);
        short.push_str(&cut_hit_text(id, text, LOOKUP_MIN_TEXT_CHARS));
        short.push('\n');
    }
    let note = "(the query is this item's own id; the hits below only mention it and are shown short)\n";
    let room = budget.saturating_sub(short.chars().count() + note.len()).max(LOOKUP_MIN_TEXT_CHARS);
    let (mut out, first_cut) = lookup_hit_lines(first, room);
    out.push_str(note);
    out.push_str(&short);
    (out, cut + first_cut)
}

/// The answer of the `history` tool: the stretch the caller asked for (`since_seq`, `last`),
/// and never more than `HISTORY_MAX_CHARS`. When the limit cuts it, the NEWEST lines are kept
/// and the first line says how many older ones were left out and how to read them.
fn history_answer(log: &[model::store::Revision], args: &HistoryArgs) -> String {
    let from = args.since_seq.map_or(0, |since| log.iter().position(|r| r.seq >= since).unwrap_or(log.len()));
    let mut stretch = &log[from..];
    if let Some(last) = args.last {
        stretch = &stretch[stretch.len().saturating_sub(last)..];
    }
    if stretch.is_empty() {
        return format!(
            "no event of '{}' in that stretch ({} event(s) in all, seq {} to {})",
            args.id,
            log.len(),
            log.first().map_or(0, |r| r.seq),
            log.last().map_or(0, |r| r.seq)
        );
    }
    let whole = render_history(stretch, args.all);
    if whole.chars().count() <= HISTORY_MAX_CHARS {
        return whole;
    }
    let lines: Vec<&str> = whole.lines().collect();
    let mut kept = 0;
    let mut size = 0;
    for line in lines.iter().rev() {
        size += line.chars().count() + 1;
        if size > HISTORY_MAX_CHARS && kept > 0 {
            break;
        }
        kept += 1;
    }
    let dropped = lines.len() - kept;
    format!(
        "({dropped} older line(s) left out to keep this answer under {HISTORY_MAX_CHARS} characters; the newest {kept} follow. \
         For an older stretch pass since_seq and last, for example since_seq: {} with last: 20.)\n{}\n",
        stretch.first().map_or(0, |r| r.seq),
        lines[dropped..].join("\n")
    )
}

fn render_history(log: &[model::store::Revision], all: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < log.len() {
        if !all && log[i].kind == "item_served" {
            let run = log[i..].iter().take_while(|r| r.kind == "item_served").count();
            let served = &log[i..i + run];
            let mut dates: Vec<&str> = served.iter().filter_map(|r| r.served_at.as_deref()).collect();
            dates.sort_unstable();
            let when = match (dates.first(), dates.last()) {
                (Some(a), Some(b)) if a == b => format!(", at {a}"),
                (Some(a), Some(b)) => format!(", {a} to {b}"),
                _ => String::new(),
            };
            out.push_str(&format!(
                "seq {}-{} item_served x{}{} (summarised; pass all: true for each one)\n",
                served[0].seq,
                served[run - 1].seq,
                run,
                when
            ));
            i += run;
            continue;
        }
        out.push_str(&history_line(&log[i]));
        out.push('\n');
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::item::{Check, Kind as ItemKind, Severity as ItemSeverity};

    /// A Claude Code session id, the shape `serve::attest` requires of a
    /// session whose refusals count as field evidence.
    const FIXTURE_SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

    /// A token in what a call says beside the note (a reason, a disputed call, a place) is
    /// refused and never said back; the arguments the write gate reads itself are left to it.
    #[test]
    fn a_secret_in_an_argument_beside_the_note_is_refused() {
        let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
        for raw in [
            serde_json::json!({"id": "x", "because": format!("the deploy logs in with {token}")}),
            serde_json::json!({"id": "x", "reason": format!("wrong since {token} was rotated")}),
            serde_json::json!({"id": "x", "kind": "rule", "text": "t", "legitimate_calls": [format!("curl -H {token} https://a.example")]}),
            serde_json::json!({"id": "x", "place": {"command": format!("gh auth login --with-token {token}")}}),
        ] {
            let refused = secret_in_arguments(&RawArgs(raw)).expect("a token in an argument is refused");
            assert!(refused.starts_with("REFUSED:") && refused.contains("GitHub token") && refused.contains("Nothing was written"), "{refused}");
            assert!(!refused.contains(&token) && !refused.contains("ghp_Q"), "never says the value back: {refused}");
        }
        for raw in [
            serde_json::json!({"id": "x", "because": "the version line moves with every release"}),
            serde_json::json!({"id": "x", "replace_from": token.clone(), "replace_to": "the GH_TOKEN variable in .env"}),
            serde_json::json!({"id": "x", "text": format!("left to the gate: {token}"), "tags": [token.clone()]}),
        ] {
            assert_eq!(secret_in_arguments(&RawArgs(raw)), None);
        }
    }

    /// A code answer whose index came from another checkout says so, and a list the limit cut
    /// says how many there are in all.
    #[test]
    fn a_code_answer_names_another_checkout_and_a_cut_list() {
        let mut p = serve::lookup::CodeProvenance {
            indexed_commit: "abc1234".to_string(),
            current_commit: Ok("abc1234".to_string()),
            files_differ: Some(0),
            uncommitted_changed: Some(0),
            other_checkout: None,
        };
        assert_eq!(drift_line(&p), "indexed at commit abc1234, checkout matches.");
        p.other_checkout = Some(("C:/work/repo".to_string(), "C:/work/repo-worktree".to_string()));
        let line = drift_line(&p);
        assert!(line.contains("another checkout") && line.contains("C:/work/repo-worktree") && line.contains("open the real file"), "{line}");
        assert_eq!((shown_of(3, 3), shown_of(3, 12)), ("3".to_string(), "3 of 12".to_string()));
    }

    /// Defect 63: `targets` given as a plain string names the shape wanted.
    #[test]
    fn a_wrong_targets_shape_names_the_shape_wanted() {
        let remember = |targets: serde_json::Value| {
            serde_json::from_value::<RememberArgs>(serde_json::json!({"id": "x", "kind": "rule", "text": "t", "targets": targets}))
        };
        let revise = |targets: serde_json::Value| serde_json::from_value::<ReviseArgs>(serde_json::json!({"id": "x", "targets": targets}));
        for err in [
            remember(serde_json::json!("git push")).err().unwrap().to_string(),
            remember(serde_json::json!(["git push"])).err().unwrap().to_string(),
            remember(serde_json::json!([{"value": "git push"}])).err().unwrap().to_string(),
            revise(serde_json::json!("git push")).err().unwrap().to_string(),
        ] {
            assert!(err.contains("\"kind\": \"path\"|\"dir\"|\"symbol\"|\"command\"|\"project\"|\"route\"|\"host\""), "{err}");
            assert!(err.contains("\"value\""), "{err}");
        }
        let ok = remember(serde_json::json!([{"kind": "command", "value": "git push"}])).unwrap();
        assert_eq!(ok.targets.len(), 1);
        assert!(remember(serde_json::Value::Null).unwrap().targets.is_empty());
        assert!(revise(serde_json::Value::Null).unwrap().targets.is_none());
    }

    /// A list given as one string, or an entry that is not a string, names the
    /// field and the shape wanted, the same way `targets` does.
    #[test]
    fn a_wrong_list_shape_names_the_field_and_the_shape_wanted() {
        let remember = |field: &str, value: serde_json::Value| {
            let mut args = serde_json::json!({"id": "x", "kind": "rule", "text": "t"});
            args[field] = value;
            serde_json::from_value::<RememberArgs>(args)
        };
        let revise = |field: &str, value: serde_json::Value| {
            let mut args = serde_json::json!({"id": "x"});
            args[field] = value;
            serde_json::from_value::<ReviseArgs>(args)
        };
        for field in ["moments", "tags", "check_literals", "legitimate_calls", "may_change", "accept_refusing"] {
            let err = remember(field, serde_json::json!("push")).err().unwrap().to_string();
            assert!(err.contains(&format!("{field} was given a string")) && err.contains(&format!("{field}: [\"push\"]")), "{err}");
            assert!(!err.contains("invalid type"), "serde's bare wording must not be what the caller reads: {err}");
            let err = revise(field, serde_json::json!("push")).err().unwrap().to_string();
            assert!(err.contains(&format!("{field} was given a string")) && err.contains("list of strings"), "{err}");
            let err = revise(field, serde_json::json!(["ok", 7])).err().unwrap().to_string();
            assert!(err.contains(&format!("{field}[1] is a number")) && err.contains("must be a string"), "{err}");
            let ok = remember(field, serde_json::json!(["a", "b"]));
            assert!(ok.is_ok(), "{field}: a real list still parses");
            assert!(remember(field, serde_json::Value::Null).is_ok(), "{field}: null reads as no list");
        }
        let err = remember("always", serde_json::json!("true")).err().unwrap().to_string();
        assert!(err.contains("always was given the string \"true\"") && err.contains("always: true"), "{err}");
        let err = revise("always", serde_json::json!(1)).err().unwrap().to_string();
        assert!(err.contains("always was given a number"), "{err}");
        assert!(remember("always", serde_json::json!(true)).unwrap().always);
        assert_eq!(revise("always", serde_json::json!(false)).unwrap().always, Some(false));
        assert_eq!(revise("always", serde_json::Value::Null).unwrap().always, None);
        assert_eq!(revise("moments", serde_json::json!(["push"])).unwrap().moments, Some(vec!["push".to_string()]));
        assert_eq!(revise("tags", serde_json::json!([])).unwrap().tags, Some(Vec::new()));
        assert_eq!(revise("tags", serde_json::Value::Null).unwrap().tags, None);
    }

    /// Field case: `append` together with `replace_from` was refused with a
    /// sentence that did not say what to do, and the tool description did not
    /// say that the two cannot be combined.
    #[tokio::test]
    async fn append_with_replace_from_is_refused_and_says_what_to_do() {
        let srv = server();
        stored(&srv, "combo-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                append: Some("and more".to_string()),
                replace_from: Some("CHANGELOG.md".to_string()),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("append and replace_from together"), "it names what was combined: {reply}");
        assert!(reply.contains("two revise calls") && reply.contains("Nothing was changed"), "it names the way on: {reply}");
        assert_eq!(body(&srv, "combo-1").await, "the changelog lives in CHANGELOG.md at the repo root");

        // The two steps it suggests each work on their own.
        let first = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                replace_from: Some("CHANGELOG.md".to_string()),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(first.starts_with("revised"), "{first}");
        let second = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-1".to_string(),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(second.starts_with("revised"), "{second}");
        assert_eq!(body(&srv, "combo-1").await, "the changelog lives in HISTORY.md at the repo root and more");
    }

    #[tokio::test]
    async fn replace_to_without_replace_from_is_refused_instead_of_ignored() {
        let srv = server();
        stored(&srv, "combo-2", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "combo-2".to_string(),
                replace_to: Some("HISTORY.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED") && reply.contains("replace_to was given without replace_from"), "{reply}");
        assert!(reply.contains("Nothing was changed"), "{reply}");
    }

    #[test]
    fn the_revise_description_says_the_body_changes_one_way_per_call() {
        let description = ThorMcpServer::tool_router()
            .list_all()
            .into_iter()
            .find(|tool| tool.name == "revise")
            .and_then(|tool| tool.description.map(|d| d.to_string()))
            .expect("revise has a description");
        assert!(description.contains("exactly ONE way per call") && description.contains("never two of them together"), "{description}");
    }

    // ----------------------------------------------- the lookup answer's size cap

    fn big_report(id: &str, text: String) -> RememberArgs {
        RememberArgs { text, expires: Some("2027-01-01".to_string()), ..blank_report(id) }
    }

    /// Field case: a lookup returned 115k to 175k characters and Claude Code
    /// refused it. Long Report bodies are cut with their id and the way to read
    /// the rest; a short rule stays whole and keeps its rank.
    #[tokio::test]
    async fn a_lookup_answer_is_capped_and_a_short_rule_is_never_pushed_out_by_a_long_report() {
        let srv = server_knowing(&["test-project"]);
        for n in 0..12 {
            let words: Vec<String> = (0..900).map(|i| format!("w{n}x{i}")).collect();
            let text = format!("zebrafish evaluation report {n}: {}", words.join(" "));
            let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report(&format!("long-report-{n:02}"), text))).await;
            assert!(stored.starts_with("stored"), "{stored}");
        }
        stored(&srv, "short-zebrafish-rule", "A zebrafish rule that is short and must stay whole.").await;

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("zebrafish".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.chars().count() <= 20_000, "{} characters", reply.chars().count());
        assert!(reply.contains("A zebrafish rule that is short and must stay whole."), "the short rule stays whole: {reply}");
        assert!(reply.contains("short-zebrafish-rule"), "{reply}");
        assert!(reply.contains("use get with id long-report-"), "a cut hit names its id and get: {reply}");
        let cut_line = reply.lines().last().unwrap_or("");
        assert!(cut_line.contains("12 result(s) above were cut"), "the reply ends with how many were cut: {reply}");
    }

    #[tokio::test]
    async fn a_lookup_answer_that_fits_is_not_changed_and_says_nothing_about_cuts() {
        let srv = server_knowing(&["test-project"]);
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(big_report("small-1", "a short octopus note".to_string()))).await;
        assert!(stored.starts_with("stored"), "{stored}");
        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("octopus".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("small-1 (Report): a short octopus note\n"), "{reply}");
        assert!(!reply.contains("cut"), "{reply}");
    }

    #[test]
    fn the_cap_cuts_only_what_it_must() {
        let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
        // Fits whole: nothing is cut.
        let (lines, cut) = lookup_hit_lines(&[hit("a", 100), hit("b", 200)], 18_500);
        assert_eq!(cut, 0);
        assert!(!lines.contains("cut"), "{lines}");
        // Two long, one short: only the long ones are cut, the short one is whole.
        let hits = [hit("long-1", 50_000), hit("short", 80), hit("long-2", 50_000)];
        let (lines, cut) = lookup_hit_lines(&hits, 18_500);
        assert_eq!(cut, 2);
        assert!(lines.chars().count() <= 18_500, "{} characters", lines.chars().count());
        assert!(lines.contains(&format!("short (Report): {}\n", "x".repeat(80))), "the short hit is whole");
        assert!(lines.contains("use get with id long-1 for the rest") && lines.contains("use get with id long-2 for the rest"));
        assert!(lines.find("long-1").unwrap() < lines.find("short").unwrap() && lines.find("short").unwrap() < lines.find("long-2").unwrap(), "order is kept");
        // The cut keeps the first part, on a character boundary.
        let (lines, _) = lookup_hit_lines(&[("e".to_string(), "e (Report): ".to_string(), "\u{e9}".repeat(40_000))], 1_000);
        assert!(lines.starts_with("e (Report): \u{e9}\u{e9}"), "{}", &lines[..40]);
        // Even 25 huge hits keep a readable first part each.
        let many: Vec<_> = (0..25).map(|n| hit(&format!("r{n:02}"), 100_000)).collect();
        let (lines, cut) = lookup_hit_lines(&many, 18_500);
        assert_eq!(cut, 25);
        assert!(lines.chars().count() <= 20_000, "{} characters", lines.chars().count());
    }

    fn server() -> ThorMcpServer {
        ThorMcpServer::new(EventStore::in_memory().unwrap())
    }

    /// A server whose store already holds these collections, seeded through the
    /// OWNER'S path rather than the agent's door.
    ///
    /// Since `refuse_a_new_collection`, filing into a collection nobody has
    /// named is refused at the agent door on purpose, so a fixture that needs a
    /// scope can no longer conjure one by writing into it - which is the whole
    /// point of that door and would otherwise be quietly untested.
    fn server_knowing(scopes: &[&str]) -> ThorMcpServer {
        let mut store = EventStore::in_memory().unwrap();
        for scope in scopes {
            let seed = model::item::Item {
                id: format!("seed-{scope}"),
                kind: Kind::Report,
                text: format!("the owner named the collection '{scope}'"),
                bindings: Vec::new(),
                severity: None,
                project: Some(scope.to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        ThorMcpServer::new(store)
    }

    /// One real firing of `id`, recorded the way the hook records it - a
    /// verdict needs something it fired on (see `mark`'s never-served
    /// refusal).
    fn fired_once(srv: &ThorMcpServer, id: &str) {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            "s",
            "l",
            "hook",
            "2026-09-26T00:00:00Z",
            &[id.to_string()],
            Some("a test call"),
        );
    }

    // --------------------------------------------- two-track fixtures

    /// `tags` without THOR's own `teeth:` label - the label every tried
    /// Rule/Orientation carries which a test about the
    /// writer's own tags does not care about.
    fn teeth_free(tags: &[String]) -> Vec<String> {
        tags.iter().filter(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX)).cloned().collect()
    }

    /// The check the roadmap fixtures carry: a forbidden marker on an Always
    /// rule, named in the text (A4) and biting through THOR's own trial (a
    /// write carrying it is refused, an empty one is not) - so these tests
    /// about check PLUMBING keep a real, stored check with no working copy.
    fn roadmap_check() -> Check {
        Check::Forbidden { literals: vec!["zz-roadmap-marker".to_string()] }
    }

    fn roadmap_rule(id: &str) -> RememberArgs {
        let mut args = base_remember(id);
        // A check that refuses and a reason tag saying nothing can catch the
        // mistake are never introduced together (the gate refuses it).
        args.tags = vec!["roadmap".to_string()];
        args.text = "the roadmap lives in ROADMAP.md at the repo root; never write zz-roadmap-marker".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["zz-roadmap-marker".to_string()];
        args
    }

    /// A git checkout of project `key` holding `files`, registered as that
    /// project's working copy the way the installer writes it (raw: a test
    /// holds no `SystemActor`). Its own empty hooks path (builder rule 11).
    fn registered_checkout(srv: &ThorMcpServer, key: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(key);
        std::fs::create_dir_all(&root).unwrap();
        let hooks = dir.path().join("no-hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        for args in [vec!["init", "-q"], vec!["config", "core.hooksPath", hooks.to_str().unwrap()]] {
            let out = std::process::Command::new("git").arg("-C").arg(&root).args(&args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        std::fs::write(root.join(".thor-project"), format!("{key}\n")).unwrap();
        for (rel, content) in files {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let top = serve::project::checkout_top(&root);
        let record = Item {
            id: model::store::project_opened_id(key),
            kind: Kind::Report,
            text: format!("Project {key}: a fixture record."),
            bindings: vec![],
            severity: None,
            project: Some(key.to_string()),
            tags: vec!["project-record".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        let body = model::store::canonical_body(&record).unwrap();
        let body = format!(
            "{},\"root\":{},\"root_at\":\"2026-09-28T10:00:00Z\"}}",
            &body[..body.len() - 1],
            serde_json::to_string(&top.to_string_lossy()).unwrap()
        );
        srv.store
            .lock()
            .unwrap()
            .append_event("install", "install", "installer", thor_core::event_store::EventKind::FactCreated, &record.id, None, &body)
            .unwrap();
        assert!(serve::project::registered_checkout(&srv.store.lock().unwrap(), Some(key)).is_ok(), "fixture: registered");
        dir
    }

    /// An item written straight into the log, the way an older build wrote
    /// it - for a test about what the log already holds (a check that went
    /// false), which the trial would refuse to write today.
    fn seed_raw(srv: &ThorMcpServer, item: &Item) {
        let body = serde_json::to_string(item).unwrap();
        srv.store
            .lock()
            .unwrap()
            .append_event("legacy", &item.id, "migration", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body)
            .unwrap();
    }

    fn base_remember(id: &str) -> RememberArgs {
        RememberArgs {
            // These fixtures pin rules that also name a place; the owner's pin rule asks a reason for that.
            because: Some("fixture: this note must hold in every conversation".to_string()),
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: id.to_string(),
            kind: "rule".to_string(),
            text: "never force-push to main".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            // Gate ground 11 asks every heavy rule whether it can refuse. This
            // one is bound Always, so there is no literal to forbid: banning
            // "--force" everywhere would refuse the sentence that documents the
            // rule. The tag is the honest answer, not a way around the gate.
            // Carries BOTH teeth answers on purpose: the tests below rebind this
            // fixture to a command target, and a heavy command-anchored item needs
            // the sharper answer (ground 11, continued) while the unbound form needs
            // the generic one. Saying both keeps one fixture usable for either shape.
            tags: vec![
                format!("{}a test fixture where 'the same call' is also the legitimate one", model::store::NO_LITERAL_REASON_PREFIX),
                format!(
                    "{}a test fixture where 'the same command' is also the legitimate one",
                    model::store::NO_CATCH_ON_COMMAND_REASON_PREFIX
                ),
            ],
            expires: None,
            key: None,
            falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![],
            always: true,
        }
    }

    // ----------------------------------------------------- refusal is loud

    /// The tool says an Orientation with no binding is refused, so it is: the
    /// same call that a Rule gets refused for.
    #[tokio::test]
    async fn an_orientation_with_no_binding_is_refused_through_the_tool() {
        let srv = server();
        let mut args = base_remember("unbound-orientation");
        args.kind = "orientation".to_string();
        args.severity = None;
        args.always = false;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("Orientation with no binding"), "{reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "nothing is written on a refusal");
    }

    /// A tool server pointed at a read-only copy writes nothing, whichever
    /// writing tool is called, and says so in one plain line.
    #[tokio::test]
    async fn every_writing_tool_on_a_read_only_copy_answers_with_one_plain_line_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("copy.db");
        let before = {
            let store = EventStore::new(&db).unwrap();
            store.get_all_events().unwrap().len()
        };
        thor_core::copy_mode::write_marker(&db, &thor_core::copy_mode::Marker::default()).unwrap();
        let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());

        let mut args = base_remember("copy-note");
        args.project = None;
        args.always = false;
        let replies = vec![
            srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await,
            srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "x".to_string(), reason: "no longer true here".to_string() })).await,
            srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "x".to_string(), noise: false, place: None })).await,
        ];
        for reply in replies {
            assert_eq!(reply, READ_ONLY_COPY_LINE);
            assert!(reply.contains("read-only copy") && reply.contains("main computer"), "{reply}");
        }
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "a copy's log is never appended to");
    }

    /// A costly rule bound only to a project name reaches no tool call.
    #[tokio::test]
    async fn a_costly_rule_bound_only_to_a_project_is_refused_through_the_tool() {
        let srv = server_knowing(&["acme"]);
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let mut args = base_remember("project-only-costly");
        args.severity = Some("costly".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "project".to_string(), value: "acme".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("only binding is the project name"), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");
    }

    /// A token in a note is refused for remember and for revise, the reply
    /// never says it back, and nothing is written.
    #[tokio::test]
    async fn a_token_in_a_note_is_refused_through_remember_and_revise_and_never_echoed() {
        let srv = server_knowing(&["acme"]);
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));

        let mut args = base_remember("leaky-remember");
        args.kind = "report".to_string();
        args.project = Some("acme".to_string());
        args.severity = None;
        args.always = false;
        args.tags = vec![];
        args.falsifier = None;
        args.text = format!("deploys log in with {token}");
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
        assert!(!reply.contains(&token), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing is written on a refusal");

        stored(&srv, "clean-note", "the deploy token lives in the GH_TOKEN variable").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clean-note".to_string(),
                append: Some(format!("it is {token}")),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED") && reply.contains("GitHub token"), "{reply}");
        assert!(!reply.contains(&token), "{reply}");
        assert_eq!(body(&srv, "clean-note").await, "the deploy token lives in the GH_TOKEN variable");
    }

    #[tokio::test]
    async fn a_refused_remember_is_loud_and_writes_nothing() {
        // Named after the defect it prevents: a Rule with no falsifier must
        // be refused with the reason visible in the reply, and the store
        // must stay completely empty - never a silent partial write.
        let srv = server();
        let mut args = base_remember("no-falsifier-1");
        args.falsifier = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("falsifier"), "expected the reason to name the missing field: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    /// A heavy Orientation with no check and no reason tag is no
    /// longer refused for lacking an answer to the old teeth question - it is
    /// TRIED like every Rule/Orientation, and with nothing to build a tooth
    /// from it lands as a note. Proven at the MCP surface, the door a session
    /// really writes through.
    #[tokio::test]
    async fn a_heavy_orientation_with_no_check_is_tried_and_stored_as_a_note() {
        let srv = server();
        let mut args = base_remember("heavy-orientation-no-check-1");
        args.kind = "orientation".to_string();
        args.tags = vec![];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: note - "), "{reply}");
        assert!(!reply.contains(model::store::NO_LITERAL_REASON_PREFIX), "no reason tag is asked for: {reply}");
    }
    #[tokio::test]
    async fn a_refused_revise_that_drops_a_field_is_loud_and_writes_nothing() {
        // `tags` is not the fixture field for this test: it
        // carries the same "omit keeps, empty clears" convention as
        // severity/project/expires/key/falsifier/check - see the
        // tags-clearing tests below - so an explicit empty list is a
        // deliberate clear, not a silent drop, and there is no way to reach ground 9
        // through `tags` from this crate at all.
        // `bindings` is the one field with no legitimate clear (an
        // item with zero bindings can never fire, so there is nothing a
        // deliberate empty would even mean), so this test uses it.
        //
        // The fixture is an Orientation, not a Rule: `gate::declare`'s own
        // "a Rule with no binding can never fire" ground would refuse a
        // bindings-empty RULE before ground 9 ever got a turn, proving the
        // wrong ground fired.
        let srv = server();
        let mut args = base_remember("drop-bindings-1");
        args.kind = "orientation".to_string();
        // Ground 9 is what this test is about, so keep ground 11 out of it: a
        // heavy rule that loses its no-literal tag is refused for the teeth
        // question first, and the bindings message never gets a turn.
        args.severity = Some("house_style".to_string());
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored"), "fixture setup must succeed: {stored}");

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "drop-bindings-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            // Naming any one of the three replaces the WHOLE binding list
            // (see `moments`' own doc comment on `ReviseArgs`) - all three
            // empty/false drops the fixture's only binding (Always),
            // exactly the ground-9 shape this test is about.
            moments: Some(vec![]),
            targets: Some(vec![]),
            always: Some(false),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "a refused revise must append nothing beyond the original declare");
    }

    // ------------------------------------------------- notes that read a file

    fn item_with_contains(path: &str, literal: &str) -> Item {
        let mut item = model::item::Item {
            id: "probe".to_string(),
            kind: model::item::Kind::Rule,
            text: "some rule about this file".to_string(),
            bindings: vec![model::item::Binding::Always],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the file stops saying it".to_string()),
            check: None,
        };
        item.check =
            Some(model::item::Check::Contains { path: path.to_string(), literal: literal.to_string() });
        item
    }

    /// The measured defect: a check matched a passing remark in a comment
    /// while the behaviour it claimed to guard lived in another file, so the
    /// rule looked enforced and reached nobody editing the real code.
    #[test]
    fn a_literal_only_in_a_comment_is_flagged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn real() {}\n// mentions handleCreated in passing\n").unwrap();
        let notes = file_aware_warnings(&item_with_contains("a.rs", "handleCreated"), dir.path());
        assert!(notes.iter().any(|n| n.contains("only inside comments")), "{notes:?}");
    }

    /// The blind spot that had to be corrected by hand: reading a leading
    /// hash as a comment marker turns a Markdown heading and a C `#define`
    /// into commentary. That over-reported 28 hollow checks where 6 were
    /// real.
    #[test]
    fn a_markdown_heading_and_a_define_are_content_not_commentary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README.md"), "# How it works\nplain text\n").unwrap();
        std::fs::write(dir.path().join("pins.h"), "#define PANEL_R0 8\n").unwrap();

        let heading = file_aware_warnings(&item_with_contains("README.md", "# How it works"), dir.path());
        assert!(heading.is_empty(), "a heading is content: {heading:?}");
        let define = file_aware_warnings(&item_with_contains("pins.h", "#define PANEL_R0"), dir.path());
        assert!(define.is_empty(), "a preprocessor directive is code: {define:?}");
    }

    #[test]
    fn a_literal_that_is_everywhere_is_flagged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.js"), "setTimeout();\n".repeat(30)).unwrap();
        let notes = file_aware_warnings(&item_with_contains("a.js", "setTimeout"), dir.path());
        assert!(notes.iter().any(|n| n.contains("occurs 30 times")), "{notes:?}");
    }

    #[test]
    fn a_file_that_is_not_there_produces_no_note_rather_than_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        assert!(file_aware_warnings(&item_with_contains("gone.rs", "anything"), dir.path()).is_empty());
    }

    /// A rule with no check whose own falsifier names a real file: the check
    /// nearly writes itself, and nobody thought to ask for one.
    #[test]
    fn a_falsifier_naming_a_real_file_suggests_a_check() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

        let mut item = item_with_contains("x", "y");
        item.check = None;
        item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
        let notes = suggested_check(&item, dir.path());
        assert!(notes.iter().any(|n| n.contains("src/gate.rs")), "{notes:?}");
    }

    #[test]
    fn nothing_is_suggested_when_a_check_is_already_there() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/gate.rs"), "fn gate() {}\n").unwrap();

        let mut item = item_with_contains("src/gate.rs", "fn gate");
        item.falsifier = Some("src/gate.rs stops refusing an unbound rule".to_string());
        assert!(suggested_check(&item, dir.path()).is_empty());
    }

    /// It never guesses: a falsifier naming a file that is not there says
    /// nothing at all, because a suggested proof nobody can verify is worse
    /// than no suggestion.
    #[test]
    fn a_falsifier_naming_a_missing_file_suggests_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut item = item_with_contains("x", "y");
        item.check = None;
        item.falsifier = Some("src/never-existed.rs changes".to_string());
        assert!(suggested_check(&item, dir.path()).is_empty());
    }

    // ------------------------------------------------------- small edits

    async fn stored(srv: &ThorMcpServer, id: &str, text: &str) {
        let mut args = base_remember(id);
        args.text = text.to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
    }

    async fn body(srv: &ThorMcpServer, id: &str) -> String {
        let raw = srv.get(Parameters(GetArgs { id: id.to_string(), fired: None })).await;
        serde_json::from_str::<Item>(&raw).unwrap_or_else(|e| panic!("get must return JSON: {raw}: {e:?}")).text
    }

    #[tokio::test]
    async fn append_adds_to_the_end_without_retyping_the_body() {
        let srv = server();
        stored(&srv, "app-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "app-1".to_string(),
                append: Some("and nowhere else".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert_eq!(body(&srv, "app-1").await, "the changelog lives in CHANGELOG.md at the repo root and nowhere else");
    }

    #[tokio::test]
    async fn replace_patches_one_place_and_leaves_the_rest() {
        let srv = server();
        stored(&srv, "rep-1", "the changelog lives in CHANGELOG.md at the repo root").await;
        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-1".to_string(),
            replace_from: Some("the repo root".to_string()),
            replace_to: Some("docs/".to_string()),
            ..Default::default()
        }))
        .await;
        assert_eq!(body(&srv, "rep-1").await, "the changelog lives in CHANGELOG.md at docs/");
    }

    /// The defect this prevents, and it is the quiet one: a substring that is
    /// not in the body would replace nothing and still report success, so the
    /// caller walks away believing the correction landed.
    #[tokio::test]
    async fn replacing_something_that_is_not_there_is_refused_not_silently_ignored() {
        let srv = server();
        stored(&srv, "rep-2", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-2".to_string(),
                replace_from: Some("never written".to_string()),
                replace_to: Some("x".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("nothing to replace"), "the refusal must say why: {reply}");
        assert_eq!(
            body(&srv, "rep-2").await,
            "the changelog lives in CHANGELOG.md at the repo root",
            "a refused edit must change nothing"
        );
    }

    #[tokio::test]
    async fn two_edit_modes_at_once_are_refused() {
        let srv = server();
        stored(&srv, "rep-3", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-3".to_string(),
                text: Some("a whole new body that says something else entirely".to_string()),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
    }

    #[tokio::test]
    async fn replace_from_without_replace_to_is_refused() {
        let srv = server();
        stored(&srv, "rep-4", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-4".to_string(),
                replace_from: Some("CHANGELOG.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
    }

    /// The property that makes the small edits safe: they are a convenience
    /// for TYPING, never a way past the gate. An append whose result breaks a
    /// rule is refused exactly as if the whole body had been retyped.
    #[tokio::test]
    async fn a_small_edit_still_faces_the_whole_gate() {
        let srv = server();
        stored(&srv, "rep-5", "the changelog lives in CHANGELOG.md at the repo root").await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rep-5".to_string(),
                append: Some("x".repeat(400)),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "an over-long result must be refused: {reply}");
        assert_eq!(
            body(&srv, "rep-5").await,
            "the changelog lives in CHANGELOG.md at the repo root",
            "and nothing may have been written"
        );
    }

    // ------------------------------------------------------- write-time notes

    /// The invariant that makes appending safe, and the reason a warning is
    /// never prepended: `apply_captured` decides whether a drained write
    /// LANDED by looking at this string's leading "stored "/"revised ". Put a
    /// note in front of that and every warned write reads as not-applied, so
    /// the queue replays writes that already succeeded.
    #[tokio::test]
    async fn a_warning_is_appended_and_never_disturbs_the_success_prefix() {
        let srv = server();
        let mut args = base_remember("warned-item");
        // Six characters: past the length the gate refuses outright, still
        // short enough to be the smell `check_warnings` reports. This is the
        // measured example - a check on "INSERT" that matched seven times,
        // including inside "INSERT OR REPLACE". Named in the text (A4).
        args.text = "never write INSERT into a file".to_string();
        args.tags = vec![];
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["INSERT".to_string()];

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "the success prefix must survive: {reply}");
        assert!(reply.contains("note:"), "the warning must actually reach the caller: {reply}");
        assert!(!reply.contains("REFUSED"), "a warning must never read as a refusal: {reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "a warned write is still a write: it must have landed");
    }
    /// A clean item stays clean: its one note is THOR's trial receipt (every
    /// Rule/Orientation is tried), and nothing else - no warning,
    /// no trailing whitespace, nothing for a reader to wonder about.
    #[tokio::test]
    async fn a_clean_write_gets_no_note_beyond_its_trial_receipt() {
        let srv = server();
        let mut args = base_remember("clean-item");
        args.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let notes: Vec<&str> = reply.lines().filter(|l| l.contains("note:")).collect();
        assert_eq!(notes.len(), 1, "one note, the trial receipt: {reply}");
        assert!(notes[0].trim_start().starts_with("note: teeth: note - "), "{reply}");
        assert!(!reply.ends_with(' ') && !reply.ends_with('\n'), "{reply:?}");
    }
    /// G8.2 (note half): a rule with nothing in its text or anchors to build
    /// a tooth from is stored as a NOTE - the receipt says why, the stored
    /// item carries `teeth:note` and no check, and its severity is kept (a
    /// note still surfaces at its moment, ranked by it).
    #[tokio::test]
    async fn a_heavy_checkless_write_with_nothing_to_build_from_is_stored_as_a_note() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("heavy-checkless"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(
            reply.contains("teeth: note - nothing in the text or anchors to build a tooth from (no flag, quoted call, backtick span or path)"),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "heavy-checkless".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
        assert!(item.check.is_none());
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a note keeps its severity");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "heavy-checkless"), model::store::CurrentVerdict::Note);
    }
    /// R8.3, the "elsewhere" half (K20): a file check whose project has no
    /// registered working copy, written by a session that is not inside that
    /// project (here: no session at all), is stored as a NOTE with the check
    /// kept pending in its record - never refused, never hung untried.
    #[tokio::test]
    async fn a_file_check_with_no_registered_working_copy_is_stored_as_a_note_with_it_pending() {
        let srv = server_knowing(&["gamma"]);
        let mut args = base_remember("heavy-contains");
        // A contains check answers the teeth question itself: no "nothing can
        // catch this" reason beside it.
        args.tags = vec![];
        args.project = Some("gamma".to_string());
        args.text = "README.md must keep its TODO list".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("README.md".to_string());
        args.check_literal = Some("TODO".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(
            reply.contains(
                "teeth: note - this file check could not be tried here because 'gamma' has no registered working copy on \
                 this machine; THOR tries it again"
            ),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "heavy-contains".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_none(), "a pending check is never on the item");
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG), "{:?}", item.tags);
    }
    /// A revise that gives `moments` replaces the moments and keeps the targets, an empty list removes that kind, and the reply says
    /// which bindings went and which stayed.
    #[tokio::test]
    async fn a_revise_that_gives_moments_says_which_bindings_it_removed_and_kept() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rebind-1", "ship-it"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                moments: Some(vec!["commit".to_string()]),
                because: Some("the rule now fires at the commit moment instead of one command".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert!(reply.contains("bindings: kept [target Command ship-it, always], removed [none], added [moment commit]"), "{reply}");
        // An empty list removes every moment: the reply names what went and what stayed.
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                moments: Some(vec![]),
                because: Some("the rule goes back to the command it was bound to before".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("kept [target Command ship-it, always], removed [moment commit]"), "{reply}");
        // A revise that touches no binding says nothing about them.
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "rebind-1".to_string(),
                append: Some("and more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised ") && !reply.contains("bindings:"), "{reply}");
    }

    // ----------------------------------------- unreachable command anchors

    fn remembered_on_command(id: &str, anchor: &str) -> RememberArgs {
        let mut args = base_remember(id);
        args.text = "keep the reply short when this runs".to_string();
        args.severity = Some("house_style".to_string());
        args.tags = vec![];
        args.targets = vec![TargetArg { kind: "command".to_string(), value: anchor.to_string() }];
        args
    }

    fn anchor_note(reply: &str) -> Option<&str> {
        reply.lines().find(|l| l.contains("has never fired"))
    }

    /// R2: a global rule written at a command that is already
    /// full in a registered project is stored, never refused, and the reply
    /// names the project, the count and the three exits.
    #[tokio::test]
    async fn a_global_remember_on_a_place_full_in_a_project_says_so_and_still_stores() {
        let srv = server();
        let _alpha = registered_checkout(&srv, "alpha", &[]);
        for i in 0..model::item::MAX_ITEMS {
            let occupant = Item {
                id: format!("alpha-occ-{i}"),
                kind: Kind::Rule,
                text: format!("a distinct occupant number {i} about the fixture host"),
                bindings: vec![model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "ssh fixture-host".to_string() }],
                severity: None,
                project: Some("alpha".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the fixture host is gone".to_string()),
                check: None,
            };
            let body = model::store::canonical_body(&occupant).unwrap();
            srv.store
                .lock()
                .unwrap()
                .append_event("s", "l", "t", thor_core::event_store::EventKind::FactCreated, &occupant.id, None, &body)
                .unwrap();
        }
        let reply = srv
            .remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("new-global", "ssh fixture-host")))
            .await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        let note = reply.lines().find(|l| l.contains("GLOBAL item")).unwrap_or_else(|| panic!("no note: {reply}"));
        assert!(note.contains("project 'alpha' (4 occupant(s))"), "{note}");
        assert!(note.contains("fold") && note.contains("move") && note.contains("retract"), "{note}");

        // Room for it somewhere else: no note.
        let mut other = remembered_on_command("other-global", "ssh other-host");
        other.text = "the other host is a different machine, keep its reports apart".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
        assert!(reply.starts_with("stored ") && !reply.contains("GLOBAL item"), "{reply}");
    }

    #[tokio::test]
    async fn a_rule_bound_only_to_push_or_deploy_is_stored_with_a_note_about_helper_agents() {
        let srv = server();
        let mut args = base_remember("push-only");
        args.always = false;
        args.moments = vec!["push".to_string()];
        args.text = "check the remote and branch before a push lands".to_string();
        args.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        assert!(reply.contains("usually reached only inside helper agents"), "{reply}");
        assert!(reply.contains("pin it or bind it to the tool the session calls"), "{reply}");

        // Pinned, or also bound to a moment the session runs: no note.
        let mut pinned = base_remember("push-pinned");
        pinned.moments = vec!["push".to_string()];
        pinned.text = "a different matter about pushes, kept always in view".to_string();
        pinned.severity = Some("house_style".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
        assert!(reply.starts_with("stored ") && !reply.contains("helper agents"), "{reply}");
    }

    #[tokio::test]
    async fn a_bare_tool_name_anchor_is_stored_with_a_note_naming_the_whole_name() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("bare-1", "remember"))).await;
        assert!(reply.starts_with("stored "), "a note is never a refusal: {reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
        assert!(note.contains("bare tool name") && note.contains("mcp__thor__remember"), "{note}");
        assert!(note.contains("Nothing was refused"), "{note}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), 1, "the write landed");
    }

    #[tokio::test]
    async fn a_never_reached_non_program_anchor_is_stored_with_a_note() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prose-1", "geankerd feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("no note about the anchor: {reply}"));
        assert!(note.contains("never reached, not a program here"), "{note}");
        assert!(note.contains("if it is a command") && note.contains("owner's prompt contains it"), "the fix and what the anchor does match are named: {note}");
    }

    #[tokio::test]
    async fn anchors_that_can_be_reached_get_no_note() {
        let srv = server();
        for (i, anchor) in ["mcp__thor__remember", "Agent", "Get-Command"].iter().enumerate() {
            let mut args = remembered_on_command(&format!("fine-{i}"), anchor);
            args.text = format!("a different matter entirely, number {i}, about {anchor} calls");
            let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(reply.starts_with("stored "), "{reply}");
            assert!(anchor_note(&reply).is_none(), "{anchor} can be reached: {reply}");
        }
    }

    #[tokio::test]
    async fn an_anchor_that_fired_before_gets_no_note() {
        let srv = server();
        {
            let mut store = srv.store.lock().unwrap();
            serve::deliver::record_delivery_with_trigger(
                &mut store,
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "hook",
                "2026-09-28T00:00:00Z",
                &["somewhere".to_string()],
                Some("geankerd feit now"),
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("fired-1", "geankerd feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "a real call reached it: {reply}");
    }

    #[tokio::test]
    async fn an_anchor_the_owners_prompt_fired_before_gets_no_note() {
        let srv = server();
        {
            let mut store = srv.store.lock().unwrap();
            serve::deliver::record_delivery_with_trigger(
                &mut store,
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "0de7dc52-1b97-4b66-948f-61e4438043b2",
                "hook",
                "2026-09-28T00:00:00Z",
                &["somewhere".to_string()],
                Some("(prompt) geankerd feit"),
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("prompted-1", "Geankerd Feit"))).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "the owner's prompt fired it: {reply}");
    }

    #[tokio::test]
    async fn a_revise_is_told_only_about_the_anchors_it_adds() {
        let srv = server();
        let first = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("rev-1", "geankerd feit"))).await;
        assert!(anchor_note(&first).is_some(), "{first}");
        // A revise that leaves the anchors alone: no second note about the same anchor.
        let mut same = bare_revise("rev-1");
        same.text = Some("keep the reply very short when this runs".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(same)).await;
        assert!(reply.starts_with("revised "), "{reply}");
        assert!(anchor_note(&reply).is_none(), "the anchor was already there: {reply}");
        // A revise that adds a new dead one is told about that one.
        let mut added = bare_revise("rev-1");
        added.targets = Some(vec![
            TargetArg { kind: "command".to_string(), value: "geankerd feit".to_string() },
            TargetArg { kind: "command".to_string(), value: "shelve".to_string() },
        ]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(added)).await;
        assert!(reply.starts_with("revised "), "{reply}");
        let note = anchor_note(&reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(note.contains("'shelve'") && !note.contains("'geankerd feit'"), "{note}");
    }

    // --------------------------------------------------------- CHANGE 2 tests

    fn bare_revise(id: &str) -> ReviseArgs {
        ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: id.to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        }
    }

    #[tokio::test]
    async fn remember_refuses_a_caller_supplied_teeth_tag_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("forged-1");
        args.tags = vec![model::store::TEETH_PROVEN_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'"), "{reply}");
        assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    #[tokio::test]
    async fn revise_refuses_a_caller_supplied_teeth_tag_and_changes_nothing() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("forged-2"))).await;
        let mut args = bare_revise("forged-2");
        args.tags = Some(vec![model::store::TEETH_INFORMING_TAG.to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'"), "{reply}");
        assert!(reply.contains(model::store::TEETH_TAG_PREFIX), "{reply}");
    }

    /// An evaluation start record is THOR's own. A remember on an
    /// id beginning with 'evaluation-start-', or carrying its tag, is refused
    /// with the way on, and writes nothing.
    #[tokio::test]
    async fn remember_with_an_evaluation_start_id_is_refused_and_writes_nothing() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("evaluation-start-x"))).await;
        assert!(reply.contains("invalid 'id'"), "{reply}");
        assert!(reply.contains("Give your own item an id that does not begin with 'evaluation-start-'"), "{reply}");

        let mut args = base_remember("a-start-of-my-own");
        args.tags = vec![model::store::EVALUATION_START_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'") && reply.contains("Drop 'evaluation-start' from the tags"), "{reply}");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");
    }

    /// FIELD TEST 13, D1: a tool server older than the installed checker
    /// refuses to FILE an evaluation report (it would be on file and dead),
    /// before it writes, with the plain fix. Nothing else is touched.
    #[test]
    fn a_report_is_refused_when_the_installed_checker_reads_another_renderer_format() {
        let mut report = remembered_item(&base_remember("eval-demo-2026-10-08")).unwrap();
        report.kind = Kind::Report;
        report.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        let newer = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV + 1);
        let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(newer.clone())).unwrap_err();
        assert!(refused.starts_with("REFUSED: this tool server renders the evaluation machine section in format"), "{refused}");
        assert!(refused.contains("restart Claude") && refused.contains("Nothing was written"), "{refused}");
        let same = format!(
            "serve 2.5.0 (build 0123456789ab, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV
        );
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(same.clone())).is_ok());
        // ANOTHER BUILD, THE SAME FORMATS: a small fix install (another build id, another version
        // even) changes neither number, so a tool server started before it still files, and it counts.
        let other_build = format!(
            "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV
        );
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(other_build.clone())).is_ok());
        // A different FILING format refuses, with the same renderer.
        let other_filing = format!(
            "serve 2.6.13 (build ffffffffffff, renderer {}, filing {})\n",
            model::gate::MACHINE_RENDERER_REV,
            model::gate::FILING_FORMAT_REV + 1
        );
        let refused = refuse_a_filing_the_checker_would_not_count(&report, || Some(other_filing.clone())).unwrap_err();
        assert!(refused.contains("filing format") && refused.contains("would not count"), "{refused}");
        // An older checker that prints no filing number is judged on the renderer alone.
        let no_filing = format!("serve 2.5.0 (build 0123456789ab, renderer {})\n", model::gate::MACHINE_RENDERER_REV);
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || Some(no_filing.clone())).is_ok());
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || None).is_ok(), "no checker to ask: nothing refused");
        // A report that is not an evaluation filing never even asks.
        report.tags.clear();
        assert!(refuse_a_filing_the_checker_would_not_count(&report, || panic!("asked for a plain report")).is_ok());
    }

    /// R14.4: open points are written and closed by THOR itself. A
    /// remember carrying the tag `open-point` - or an `about:` or `blocker:`
    /// tag - is refused with the way on, and writes nothing; so is a revise
    /// that would put one on an existing item. A legacy open point already in
    /// the store can still be corrected and retracted.
    #[tokio::test]
    async fn remember_with_the_open_point_tag_is_refused() {
        let srv = server();
        for tag in ["open-point", "about:fx-heavy-02", "blocker:no-working-copy"] {
            let mut args = base_remember("open-fx-heavy-02");
            args.tags = vec![tag.to_string()];
            let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(
                reply.starts_with("REFUSED: open points are written and closed by THOR itself; settle the rule instead - the start note says how"),
                "{tag}: {reply}"
            );
            assert!(reply.contains("mcp__thor__revise with only the rule's id"), "the way on is one the agent can run: {reply}");
        }
        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert!(events.is_empty(), "a refused remember must write nothing at all, found: {events:?}");

        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
        let mut args = bare_revise("plain-item");
        args.tags = Some(vec!["open-point".to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("REFUSED: open points are written and closed by THOR itself"), "{reply}");
        let tags = model::store::show(&srv.store.lock().unwrap(), "plain-item").unwrap().tags;
        assert!(!tags.contains(&"open-point".to_string()), "nothing changed: {tags:?}");

        // A legacy point (what an agent filed before this build), written raw:
        // a revise that keeps the tag it already has is not adding one.
        {
            let mut store = srv.store.lock().unwrap();
            let legacy = Item {
                id: "open-legacy-1".to_string(),
                kind: Kind::Report,
                text: "fx-heavy-02 still needs a real call, later.".to_string(),
                bindings: vec![],
                severity: None,
                project: Some("demo".to_string()),
                tags: vec!["open-point".to_string()],
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            let body = model::store::canonical_body(&legacy).unwrap();
            store.append_event("s", "l", "mcp", thor_core::event_store::EventKind::FactCreated, &legacy.id, None, &body).unwrap();
        }
        let mut args = bare_revise("open-legacy-1");
        args.tags = Some(vec!["open-point".to_string(), "carried:1".to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised 'open-legacy-1'"), "{reply}");
        let reply = srv
            .retract(
                Meta::new(),
                RawArgs::default(),
                Parameters(RetractArgs { id: "open-legacy-1".to_string(), reason: "resolved: the rule has its verdict now".to_string() }),
            )
            .await;
        assert!(reply.starts_with("retracted open-legacy-1"), "a legacy point is still closed by a retraction: {reply}");
    }

    /// R14.6: THOR's own open point closes itself; a retract of it
    /// is refused and writes nothing - and so is a remember or a revise on
    /// its id.
    #[tokio::test]
    async fn retract_of_a_machine_point_is_refused() {
        let srv = server();
        let before = srv.store.lock().unwrap().get_all_events().unwrap().len();
        let retract = |id: &str| RetractArgs { id: id.to_string(), reason: "the project is registered now, closing it by hand".to_string() };
        for id in ["open-no-working-copy-fxp", "open-working-tree-differs-fxp-notes-md"] {
            let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(retract(id))).await;
            assert!(
                reply.starts_with("REFUSED: this open point is THOR's own; it closes itself when its subject settles"),
                "{id}: {reply}"
            );
        }
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("open-no-working-copy-fxp"))).await;
        assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("open-no-working-copy-fxp"))).await;
        assert!(reply.starts_with("REFUSED: this open point is THOR's own"), "{reply}");
        assert_eq!(srv.store.lock().unwrap().get_all_events().unwrap().len(), before, "nothing written");
    }

    /// FIELD TEST 2: a fold retracted a rule whose check still
    /// held and nothing said so - the guard was simply gone. The reply now
    /// warns and names the check that goes with it.
    #[tokio::test]
    async fn retracting_a_rule_whose_check_holds_warns_and_names_the_check() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "guarded-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let mut survivor = args.clone();
        survivor.id = "push-rules".to_string();
        survivor.text = "never force-push, the --force flag is refused".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        // N4: no survivor yet, so the check would be lost: refused, nothing retracted.
        let reason = "folded into 'push-rules': it carries the --force point now".to_string();
        let reply = srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason: reason.clone() }))
            .await;
        assert!(reply.contains("names no live item whose check covers it"), "{reply}");
        assert!(reply.contains("mcp__thor__revise(id:"), "the refusal prints the revise that carries the check over: {reply}");
        // With a live survivor that carries the same check, it goes through.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(survivor)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        let reply = srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: "guarded-1".to_string(), reason })).await;
        assert!(reply.starts_with("retracted guarded-1"), "{reply}");
        assert!(reply.contains("WARNING: its check held"), "{reply}");
        assert!(reply.contains("forbidden '--force'"), "the reply names the lost check: {reply}");
    }

    /// The same for a revise that would put the start tag on an existing item.
    #[tokio::test]
    async fn revise_onto_the_evaluation_start_tag_is_refused() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("plain-item"))).await;
        let mut args = bare_revise("plain-item");
        args.tags = Some(vec![model::store::EVALUATION_START_TAG.to_string()]);
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("invalid 'tags'") && reply.contains("only THOR writes it"), "{reply}");
        // And a revise of a start record itself, whatever it names.
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(bare_revise("evaluation-start-demo-7"))).await;
        assert!(reply.contains("invalid 'id'") && reply.contains("nothing else may change it"), "{reply}");
    }

    /// THE PRIMARY CLAIM: a fact whose check bites through THOR's own trial
    /// is stored WIRED, labelled by the trial, never the writer - and never
    /// proven, because every form was built from its own literal. Proof comes
    /// from the log (a real refusal under the check).
    #[tokio::test]
    async fn remember_with_a_reachable_forbidden_check_is_stored_wired_never_proven() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "proven-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: wired, not proven"), "{reply}");
        assert!(!reply.contains("teeth: proven guard"), "{reply}");
        assert!(reply.contains("git push --force (refused)") && reply.contains("git push (let through)"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "proven-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
        assert!(!item.tags.iter().any(|t| t == model::store::TEETH_PROVEN_TAG), "{:?}", item.tags);
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "proven-1"), model::store::CurrentVerdict::RuleWired);
    }
    /// A check that has bitten a real call on record is PROVEN at a write
    /// that keeps it - but only a refusal made AFTER the check was set counts
    /// (K6): the one predicate, `serve::attest::is_field_refusal`, never lets
    /// a refusal from before a check vouch for it. So a refusal recorded
    /// before the rule existed leaves `remember` wired, and the same refusal
    /// made under the stored check makes the next trial (a text change that
    /// keeps the check) proven.
    #[tokio::test]
    async fn remember_is_proven_when_the_log_already_holds_a_real_refusal_under_the_check() {
        let srv = server();
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "real-1",
                "toolu_real1",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "real-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("teeth: wired, not proven"), "a refusal from before the check vouches for nothing: {reply}");
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "real-1",
                "toolu_real2",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        // Read BEFORE any rewrite: the stored label still says wired, `get` says what the log holds now.
        let shown = srv.get(Parameters(GetArgs { id: "real-1".to_string(), fired: None })).await;
        assert!(shown.contains("teeth:proven-guard") && !shown.contains("teeth:wired-not-proven"), "{shown}");
        let mut args = bare_revise("real-1");
        args.text = Some("never force-push with --force, on any branch".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("teeth: proven guard") && reply.contains("git push --force origin main"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "real-1"), model::store::CurrentVerdict::RuleProven);
    }
    /// R8.5 (K19): an anchor that already carries the literal it forbids is a
    /// WHOLE-COMMAND BAN, tried as one - its own call refused, a mention and
    /// the shorter anchor let through - and stored wired on the rule track,
    /// with the cleaner anchor printed as advice. The retired
    /// `teeth:anchor-collapsed` label is never written.
    #[tokio::test]
    async fn remember_with_a_collapsed_anchor_is_stored_as_a_whole_command_ban() {
        let srv = server();
        let args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "collapsed-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push --force".to_string() }],
            always: false,
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: wired, not proven - a whole-command ban: refuses 'git push --force x'"), "{reply}");
        assert!(reply.contains("'echo git push --force'") && reply.contains("'git --version'") && reply.contains("'git push'"), "{reply}");
        assert!(
            reply.contains("Advice: bind to 'git push' with the literal '--force' - THOR tried exactly that and it bites"),
            "{reply}"
        );
        let get_reply = srv.get(Parameters(GetArgs { id: "collapsed-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_WIRED_TAG), "{:?}", item.tags);
        assert!(!item.tags.iter().any(|t| t == model::store::TEETH_ANCHOR_COLLAPSED_TAG), "{:?}", item.tags);
        assert!(item.check.is_some(), "a ban is on the rule track with its check");
    }
    /// A `Forbidden` check that reaches nothing (a path anchor only) does not
    /// bite: it is NOT stored, and with nothing in the text to
    /// build a tooth from the rule lands as a note that quotes the dropped
    /// check and why.
    #[tokio::test]
    async fn remember_with_an_unreachable_forbidden_check_drops_it_and_stores_a_note() {
        let srv = server_knowing(&["p"]);
        let mut args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "unreachable-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        args.project = Some("p".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "some/file.rs".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored "), "{reply}");
        assert!(reply.contains("teeth: note - your check (forbidden '--force') was not stored: nothing could be tried"), "{reply}");
        let item: Item = serde_json::from_str(&srv.get(Parameters(GetArgs { id: "unreachable-1".to_string(), fired: None })).await).unwrap();
        assert!(item.check.is_none());
        assert!(item.tags.iter().any(|t| t == model::store::TEETH_NOTE_TAG));
    }
    /// G8.10 (PR box, MCP half): a revise that changes only the TEXT of a
    /// wired rule changes what a trial tried, so it reruns the trial - the old
    /// label is never carried, the new record is written with the revise.
    #[tokio::test]
    async fn revise_that_changes_only_text_reruns_the_trial_and_never_carries_the_old_label() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "stable-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        })).await;
        assert!(reply.contains("teeth: wired, not proven"), "{reply}");
        let seq_before = model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len();

        let mut args = bare_revise("stable-1");
        args.text = Some("never force-push with --force, not even on a branch".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: wired, not proven"), "the text change was tried again: {reply}");
        assert!(!reply.contains("teeth unchanged"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "stable-1"), model::store::CurrentVerdict::RuleWired);
        assert_eq!(model::store::history(&srv.store.lock().unwrap(), "stable-1").unwrap().len(), seq_before + 1);
    }
    /// THE LABEL IS NOT THE WRITER'S: an explicit `tags: []` clear - the
    /// harness-level way to clear the whole list - clears every tag of the
    /// writer's, and THOR's own label survives, because a tags-only revise
    /// runs no trial and keeps the verdict it had (G8.8).
    #[tokio::test]
    async fn revise_clearing_tags_on_a_checked_item_still_keeps_the_existing_teeth_tag() {
        let srv = server();
        let mut args = RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: "stable-checked-1".to_string(),
            kind: "rule".to_string(),
            text: "never force-push with --force".to_string(),
            severity: Some("irreversible".to_string()),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push lands with no incident".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["--force".to_string()],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }],
            always: false,
        };
        args.tags = vec!["gotcha".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored "));
        let before_item: Item =
            serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
        assert_eq!(before_item.tags, vec!["gotcha".to_string(), model::store::TEETH_WIRED_TAG.to_string()], "fixture sanity");

        let mut args = bare_revise("stable-checked-1");
        args.tags = Some(vec![]); // an explicit clear, never a caller-supplied teeth tag
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("tags cleared"), "{reply}");
        assert!(reply.contains("teeth unchanged: the trial at log seq"), "{reply}");

        let after_item: Item =
            serde_json::from_str(&srv.get(Parameters(GetArgs { id: "stable-checked-1".to_string(), fired: None })).await).unwrap();
        assert_eq!(after_item.tags, vec![model::store::TEETH_WIRED_TAG.to_string()], "only the writer's tags are cleared");
        assert_eq!(
            model::store::current_verdict(&srv.store.lock().unwrap(), "stable-checked-1"),
            model::store::CurrentVerdict::RuleWired
        );
    }
    /// THE ADVICE THE FILING GATE GIVES MUST WORK. A rule stored
    /// before the trial existed has no verdict; the filing refusal tells the
    /// writer that a revise naming only its id runs THOR's trial on it as it
    /// stands. End to end: refused, bare revise (tried: wired), still refused
    /// (wired is carried by an open point or a real refusal), a real refusal
    /// under the check, filed.
    #[tokio::test]
    async fn a_bare_revise_of_an_undecided_heavy_rule_runs_the_trial_and_its_verdict_settles_filing() {
        // The session this server writes for: a filing needs one.
        // Not UUID-shaped, so no transcript is ever looked for.
        const EVALUATOR: &str = "lib-evaluator";
        let srv = server_knowing(&["test-project"])
            .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            let mut previous = model::store::show(&s, "seed-test-project").unwrap();
            previous.id = "eval-previous".to_string();
            previous.text = "the previous evaluation of test-project".to_string();
            previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
            serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_previous").unwrap();
        }
        // Written straight into the log, the way every rule stored before the
        // trial existed got there: no record, no label.
        seed_raw(
            &srv,
            &Item {
                id: "legacy-guard".to_string(),
                kind: Kind::Rule,
                text: "never force-push with --force".to_string(),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
                severity: Some(Severity::Irreversible),
                project: Some("test-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("a force-push lands with no incident".to_string()),
                check: Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
            },
        );
        srv.store
            .lock()
            .unwrap()
            .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "legacy-guard", None, "{}")
            .unwrap();
        let report = |id: &str| RememberArgs {
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            text: format!("evaluation {id} of test-project\nTHOR-CHANGE: none"),
            ..blank_report(id)
        };

        // A real refusal on record settles nothing: only a verdict.
        let transcripts = tempfile::tempdir().unwrap();
        {
            let mut s = srv.store.lock().unwrap();
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                FIXTURE_SESSION,
                "legacy-guard",
                "toolu_legacy1",
                "Bash",
                serde_json::json!({"command": "git push --force origin main"}),
                "git push --force origin main",
            );
        }
        // The evaluation starts, and hands the undecided rule to the agent.
        serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
        // A call Claude Code makes: its `_meta` names the tool call.
        let called = |id: &str| {
            let mut meta = Meta::new();
            meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
            meta
        };
        let refused = srv.remember(called("toolu_file1"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(refused.contains("REFUSED") && refused.contains("legacy-guard"), "{refused}");
        assert!(refused.contains("retest --id 'legacy-guard'"), "the way on is named: {refused}");
        assert!(refused.contains("mcp__thor__revise with only the rule's id"), "{refused}");

        let reply = srv.revise(called("toolu_revise1"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: proven"), "a bare revise of an undecided rule runs the trial, and the refusal proves it: {reply}");
        assert_eq!(
            model::store::current_verdict(&srv.store.lock().unwrap(), "legacy-guard"),
            model::store::CurrentVerdict::RuleProven
        );
        // A second bare revise runs nothing: the record still matches.
        let again = srv.revise(called("toolu_revise2"), RawArgs::default(), Parameters(bare_revise("legacy-guard"))).await;
        assert!(again.contains("teeth unchanged: the trial at log seq"), "{again}");
        // Those revises are this turn's own: checked when the turn ends.
        let waiting = srv.remember(called("toolu_file2"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(waiting.contains(model::store::TURN_NOT_ENDED), "{waiting}");
        // The turn ends: the Stop records both calls as attested.
        assert_eq!(serve::attest::fixture::attest_every_write(&mut srv.store.lock().unwrap(), EVALUATOR), 2);
        let filed = srv.remember(called("toolu_file3"), RawArgs::default(), Parameters(report("eval-new"))).await;
        assert!(filed.starts_with("stored "), "the trial's verdict settles it, so filing goes through: {filed}");
        assert!(filed.contains("teeth: 1 rule(s) on the frozen batch and A4 list, all settled."), "{filed}");
        // A side door files nothing, whatever is settled.
        let side = srv.remember(Meta::new(), RawArgs::default(), Parameters(report("eval-newer"))).await;
        assert!(side.contains("not coming through a THOR tool call") && side.contains("no toolUseId in the call's _meta"), "{side}");
    }
    /// a second evaluation of a project filed under the
    /// id of the first one's report. `remember` said "stored" but overwrote
    /// the earlier report and the evaluation stayed open. Now the filing is
    /// refused with nothing written and the free id named; under that id it
    /// files, closes the evaluation, and the earlier report is untouched.
    #[tokio::test]
    async fn a_filing_under_an_earlier_evaluations_report_id_is_refused_with_the_free_id() {
        const EVALUATOR: &str = "lib-second-evaluator";
        let srv = server_knowing(&["test-project"])
            .with_session(serve::teeth::SessionCtx { session_id: Some(EVALUATOR.to_string()), ..Default::default() });
        let transcripts = tempfile::tempdir().unwrap();
        let earlier_text;
        {
            let mut s = srv.store.lock().unwrap();
            let mut previous = model::store::show(&s, "seed-test-project").unwrap();
            previous.id = "eval-earlier-today".to_string();
            previous.text = "the first evaluation of test-project today".to_string();
            previous.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
            serve::attest::fixture::attested_filing(&mut s, transcripts.path(), "seed", &previous, "toolu_earlier").unwrap();
            earlier_text = model::store::show(&s, "eval-earlier-today").unwrap().text;
        }
        serve::attest::fixture::live_batch_start(&mut srv.store.lock().unwrap(), EVALUATOR, "test-project");
        let called = |id: &str| {
            let mut meta = Meta::new();
            meta.0.insert(serve::attest::META_TOOL_USE_ID.to_string(), serde_json::json!(id));
            meta
        };
        let report = |id: &str| RememberArgs {
            tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
            text: format!("the second evaluation, filed as {id}"),
            ..blank_report(id)
        };
        let events_before = srv.store.lock().unwrap().get_next_seq().unwrap();

        let refused = srv.remember(called("toolu_taken"), RawArgs::default(), Parameters(report("eval-earlier-today"))).await;
        let free = {
            let s = srv.store.lock().unwrap();
            let start = model::store::open_evaluation_start(&s, EVALUATOR, "test-project").expect("still open");
            model::store::free_evaluation_report_id(&s, "test-project", &serve::eval_session::started_on(&start.frozen))
        };
        assert!(refused.starts_with("REFUSED") && refused.contains("'eval-earlier-today' already holds an evaluation report"), "{refused}");
        assert!(refused.contains(&format!("'{free}'")) && refused.contains("nothing was written"), "the free id is named: {refused}");
        {
            let s = srv.store.lock().unwrap();
            assert_eq!(s.get_next_seq().unwrap(), events_before, "nothing was written");
            assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is untouched");
        }

        let filed = srv.remember(called("toolu_free"), RawArgs::default(), Parameters(report(&free))).await;
        assert!(filed.starts_with("stored "), "{filed}");
        let s = srv.store.lock().unwrap();
        assert_eq!(model::store::open_evaluation_start(&s, EVALUATOR, "test-project"), None, "filing under the free id closes it");
        assert_eq!(model::store::show(&s, "eval-earlier-today").unwrap().text, earlier_text, "the earlier report is still untouched");
    }
    /// Severity is part of what a trial tries (its fingerprint), so a revise
    /// that changes ONLY the severity runs the trial again - lowering it is no
    /// way around one, and raising it is tried like any change.
    #[tokio::test]
    async fn a_revise_that_only_changes_severity_runs_the_trial_again() {
        let srv = server();
        let mut args = base_remember("raised-1");
        args.severity = Some("house_style".to_string());
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored ") && stored.contains("teeth: note - "), "{stored}");
        let first = model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len();

        let mut raise = bare_revise("raised-1");
        raise.severity = Some("irreversible".to_string());
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(raise)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("teeth: note - "), "a severity change runs the trial: {reply}");
        assert!(!reply.contains("teeth unchanged"), "{reply}");
        assert_eq!(model::store::current_verdict(&srv.store.lock().unwrap(), "raised-1"), model::store::CurrentVerdict::Note);
        assert_eq!(model::store::history(&srv.store.lock().unwrap(), "raised-1").unwrap().len(), first + 1);
    }
    // ------------------------------------------------- remember/get round trip

    #[tokio::test]
    async fn remember_then_get_round_trips() {
        let srv = server();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("round-trip-1"))).await;
        assert!(reply.contains("stored 'round-trip-1'"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "round-trip-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap_or_else(|e| panic!("get must return valid JSON: {get_reply}: {e:?}"));
        assert_eq!(item.id, "round-trip-1");
        assert_eq!(item.kind, ItemKind::Rule);
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible));
    }

    /// FIELD DEFECT 4: the evaluation said "`get` shows where it
    /// fired", and `get` showed no place at all. With `fired: true` it shows
    /// the item's newest firings in THIS session - when, and the command or
    /// file it fired on - and never another session's; without it, the item
    /// alone, exactly as before.
    #[tokio::test]
    async fn get_with_fired_shows_where_the_item_fired_in_this_session() {
        let srv = server().with_session(serve::teeth::SessionCtx { session_id: Some(FIXTURE_SESSION.to_string()), ..Default::default() });
        {
            let mut s = srv.store.lock().unwrap();
            let item = Item {
                id: "fired-1".to_string(),
                kind: ItemKind::Rule,
                text: "Run the demo linter before `demo-release`.".to_string(),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "demo-release".to_string() }],
                severity: None,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the demo linter turns out to be optional".to_string()),
                check: None,
            };
            model::store::declare(&mut s, "s", "l", "t", &item).unwrap();
            let ids = ["fired-1".to_string()];
            serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:00:00Z", &ids, Some("demo-release --dry-run"));
            serve::deliver::record_delivery_with_trigger(&mut s, "other-session", "other-session", "hook", "2026-10-01T15:01:00Z", &ids, Some("demo-release elsewhere"));
            serve::deliver::record_delivery_with_trigger(&mut s, FIXTURE_SESSION, FIXTURE_SESSION, "hook", "2026-10-01T15:02:00Z", &ids, None);
        }
        let plain = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: None })).await;
        assert!(serde_json::from_str::<Item>(&plain).is_ok() && !plain.contains("WHERE IT FIRED"), "{plain}");
        let reply = srv.get(Parameters(GetArgs { id: "fired-1".to_string(), fired: Some(true) })).await;
        assert!(reply.contains(&format!("WHERE IT FIRED in this session ({FIXTURE_SESSION}): 2 time(s)")), "{reply}");
        let newest = reply.find("2026-10-01T15:02:00Z").expect("the newest firing");
        let older = reply.find("2026-10-01T15:00:00Z: 'demo-release --dry-run'").expect("the older one, with its command");
        assert!(newest < older, "newest first: {reply}");
        assert!(reply.contains(model::store::FIRED_WITHOUT_TRIGGER), "{reply}");
        assert!(!reply.contains("elsewhere"), "another session's firing is not this one's: {reply}");
    }

    #[tokio::test]
    async fn get_on_an_unknown_id_is_a_plain_error_not_a_blank_success() {
        let srv = server();
        let reply = srv.get(Parameters(GetArgs { id: "does-not-exist".to_string(), fired: None })).await;
        assert!(!reply.trim().is_empty(), "a missing id must produce an honest message, not a blank reply");
        assert!(reply.contains("does-not-exist"), "{reply}");
    }

    // ---------------------------------------------------------------- revise

    #[tokio::test]
    async fn revise_updates_text_and_keeps_untouched_fields() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("revise-1"))).await;

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "revise-1".to_string(),
            text: Some("never force-push to main, ever".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "revise-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "never force-push to main, ever");
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
        assert_eq!(item.bindings, vec![Binding::Always], "untouched bindings must be kept");
    }

    // ------------------------------------------------------------- check
    //
    // Why: `check_kind`/`check_path`/`check_literal` need a write surface of their own:
    // without one, every real construction site would hardcode `check: None`, and the
    // read side, gate validation and the serve-side write guard would exist for a
    // field nobody could ever set.
    // Each test below is named after the exact failure mode it pins shut.

    #[tokio::test]
    async fn remember_accepts_a_path_exists_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("CHANGELOG.md", "# Changelog\n")]);
        let mut args = base_remember("check-pathexists-1");
        args.text = "the changelog lives in CHANGELOG.md at the repo root".to_string();
        args.check_kind = Some("path_exists".to_string());
        args.check_path = Some("CHANGELOG.md".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "CHANGELOG.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-pathexists-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::PathExists { path: "CHANGELOG.md".to_string() }));
    }

    #[tokio::test]
    async fn remember_accepts_a_contains_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("LICENSE.md", "GPLv3 or later\n")]);
        let mut args = base_remember("check-contains-1");
        // A contains check answers the teeth question itself: no "nothing can
        // catch this" reason beside it.
        args.tags = vec![];
        args.text = "the license file must always mention GPLv3 somewhere in it".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("LICENSE.md".to_string());
        args.check_literal = Some("GPLv3".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "LICENSE.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-contains-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::Contains { path: "LICENSE.md".to_string(), literal: "GPLv3".to_string() }));
    }

    #[tokio::test]
    async fn remember_accepts_an_absent_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("config/app.toml", "name = \"app\"\n")]);
        let mut args = base_remember("check-absent-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "the main config file must never contain a hardcoded api_key= line".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("config/app.toml".to_string());
        args.check_literal = Some("api_key=".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "config/app.toml".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::Absent { path: "config/app.toml".to_string(), literal: "api_key=".to_string() })
        );
    }

    #[tokio::test]
    async fn remember_refuses_check_kind_without_check_path_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-1");
        args.text = "a rule that names a check kind but no path at all".to_string();
        args.check_kind = Some("path_exists".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_path"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_contains_without_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-2");
        args.text = "a rule that names contains but gives no literal to find".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_absent_without_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-3");
        args.text = "a rule that names absent but gives no literal to forbid".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_path_exists_with_a_check_literal_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-4");
        args.text = "a rule that names path_exists but also gives a literal".to_string();
        args.check_kind = Some("path_exists".to_string());
        args.check_path = Some("README.md".to_string());
        args.check_literal = Some("GPLv3".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name the conflicting field: {reply}");
        assert!(reply.contains("path_exists"), "{reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_check_path_with_no_check_kind_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-5");
        args.text = "a rule that names a check path but no check kind at all".to_string();
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_kind"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_an_unknown_check_kind_name_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-6");
        args.text = "a rule that misspells its own check kind".to_string();
        args.check_kind = Some("bogus".to_string());
        args.check_path = Some("README.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("bogus"), "expected the reason to name the bad value: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_three_check_fields_keeps_an_existing_check() {
        let srv = server();
        let mut args = base_remember("check-keep-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "omitting all three check fields must keep the existing check untouched"
        );
    }

    #[tokio::test]
    async fn revise_changing_only_text_does_not_lose_an_existing_check() {
        let srv = server();
        let mut args = base_remember("check-keep-2");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-2".to_string(),
            text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a text-only revise must not lose the existing check"
        );
    }

    #[tokio::test]
    async fn revise_with_an_empty_check_kind_on_an_item_with_no_check_stays_cleared() {
        // The one case clearing can succeed against the write gate's own
        // field-preservation rule (ground 9, model::gate::revise): when
        // there was never a check to preserve in the first place,
        // existing.check.is_some is false, so ground 9 never fires. See
        // this file's own note (in build_check's caller, `revise`) and the
        // task report for the populated-check case, which ground 9 refuses
        // unconditionally today - the same way it already refuses clearing
        // ANY other populated optional field (severity/project/tags/
        // expires/key/falsifier all show the identical shape in gate.rs).
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("check-clear-noop-1"))).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-noop-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-noop-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None);
    }

    #[tokio::test]
    async fn revise_clearing_check_kind_while_also_giving_check_path_is_refused_and_changes_nothing() {
        let srv = server();
        let mut args = base_remember("check-clear-refuse-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-refuse-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()),
            check_path: Some("OTHER.md".to_string()),
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("invalid check"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-refuse-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused clear attempt must change nothing"
        );
    }

    /// THE PROPERTY THIS PINS, UPDATED: this test
    /// does not pin the OPPOSITE - `model::gate::revise`'s ground 9
    /// preservation) refusing a deliberate clear of a populated `check`
    /// unconditionally, with no exception for "the caller meant to clear
    /// it". That was real, and empirically the same for severity/project/
    /// expires/key/falsifier too (see the six tests below this one) - but it
    /// contradicted the documented "empty string clears it" convention this
    /// crate's own INSTRUCTIONS and every one of these fields' `ReviseArgs`
    /// doc comments promise. The fix is `model::gate::ClearedFields`: ground
    /// 9 itself is untouched (still unconditional, still proven by
    /// `gate.rs`'s own `a_revise_that_drops_the_check_is_refused` test,
    /// unchanged) - this crate's `revise` handler now tells it, per field,
    /// which drops were asked for, so a deliberate clear succeeds while an
    /// unnamed one is still refused exactly as before (see `clearing_one_
    /// field_does_not_excuse_an_unnamed_field_from_also_vanishing` in
    /// `gate.rs` for that other half, proven at the gate layer).
    #[tokio::test]
    async fn revise_clearing_a_populated_check_succeeds() {
        let srv = server();
        let mut args = base_remember("check-clear-populated-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-populated-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()), // deliberate clear
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
    }

    // ------------------------------------------------- weakening a checked rule
    //
    // Why: through THIS real
    // tool surface, not `model::gate::revise_weakening` in isolation - the
    // gate-level tests in `model/src/gate.rs` already prove the classifier
    // itself; these prove the MCP layer actually wires `because` through to
    // it, and that a successful weakening reply names what happened rather
    // than reading exactly like any other "revised" reply.

    #[tokio::test]
    async fn revise_refuses_weakening_a_checked_rule_with_no_because() {
        let srv = server();
        let mut args = base_remember("weaken-no-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "weaken-no-because-1".to_string(),
                check_kind: Some("".to_string()), // clearing a real check with no `because`
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(
            reply.contains("this clears the check of a rule that can refuse a write"),
            "the refusal must name the weakening GROUND 28 saw: {reply}"
        );
        assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "weaken-no-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_some(), "a refused weakening must change nothing");
    }

    #[tokio::test]
    async fn revise_accepts_weakening_a_checked_rule_with_a_because_and_the_reply_names_it() {
        let srv = server();
        let mut args = base_remember("weaken-with-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "weaken-with-because-1".to_string(),
                check_kind: Some("".to_string()),
                because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("weakened: check cleared"), "the reply must name the weakening: {reply}");
        assert!(
            reply.contains("because: the roadmap file check is redundant now that CI verifies it"),
            "the reply must echo the reason back: {reply}"
        );
    }

    #[tokio::test]
    async fn history_shows_the_because_line_through_the_real_tool() {
        let srv = server();
        let mut args = base_remember("weaken-history-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "weaken-history-1".to_string(),
            check_kind: Some("".to_string()),
            because: Some("superseded by CI".to_string()),
            ..Default::default()
        }))
        .await;

        let log = srv.history(Parameters(HistoryArgs { id: "weaken-history-1".to_string(), ..Default::default() })).await;
        assert!(
            log.contains("(because: superseded by CI)"),
            "history must show why the check was cleared, right on the revision's own line: {log}"
        );
    }

    /// A lookup of a whole id shows that item whole and the items that only mention it short.
    #[test]
    fn a_lookup_of_a_whole_id_shows_that_item_whole_and_the_rest_short() {
        let hit = |id: &str, len: usize| (id.to_string(), format!("{id} (Report): "), "x".repeat(len));
        let hits = [hit("the-rule", 290), hit("long-report-1", 9_000), hit("long-report-2", 9_000), hit("short-note", 120)];
        let (plain, _) = lookup_lines_for(&hits, 18_500, false);
        assert!(plain.chars().count() > 15_000, "without an exact id the long reports fill the answer");
        let (lines, cut) = lookup_lines_for(&hits, 18_500, true);
        assert!(lines.starts_with(&format!("the-rule (Report): {}\n(the query is this item's own id", "x".repeat(290))), "{}", &lines[..120]);
        assert!(lines.chars().count() < 1_700, "{} characters", lines.chars().count());
        assert_eq!(cut, 2, "the two long reports are cut, the short note is whole");
        assert!(lines.contains("use get with id long-report-1") && lines.contains(&format!("short-note (Report): {}\n", "x".repeat(120))));
        // A huge item under its own id is still held to the limit.
        let (huge, _) = lookup_lines_for(&[hit("big", 60_000), hit("other", 5_000)], 18_500, true);
        assert!(huge.chars().count() <= 18_700, "{}", huge.chars().count());
    }

    /// One stretch of a long life: `since_seq` and `last` cut it, an empty stretch says what
    /// exists, and an answer over the limit keeps the newest lines and says what it left out.
    #[test]
    fn history_answers_one_stretch_and_never_more_than_its_limit() {
        let log: Vec<model::store::Revision> = (1..=600).map(|n| revision(n * 10, "item_revised", None)).collect();
        let args = |since_seq, last| HistoryArgs { id: "x".to_string(), all: true, since_seq, last };
        let stretch = history_answer(&log, &args(Some(5_950), None));
        assert_eq!(stretch.lines().count(), 6, "seq 5950 to 6000: {stretch}");
        assert!(stretch.starts_with("seq 5950 "), "{stretch}");
        let newest = history_answer(&log, &args(None, Some(3)));
        assert_eq!(newest.lines().count(), 3);
        assert!(newest.contains("seq 6000 ") && !newest.contains("seq 5970 "), "{newest}");
        assert!(history_answer(&log, &args(Some(9_999), None)).contains("no event of 'x' in that stretch (600 event(s) in all, seq 10 to 6000)"));
        let whole = history_answer(&log, &args(None, None));
        assert!(whole.chars().count() <= HISTORY_MAX_CHARS + 400, "{} characters", whole.chars().count());
        assert!(whole.starts_with('(') && whole.contains("older line(s) left out") && whole.contains("since_seq"), "{}", &whole[..200]);
        assert!(whole.trim_end().ends_with(history_line(&log[599]).trim_end()), "the newest line is kept");
    }

    fn revision(seq: i64, kind: &str, served_at: Option<&str>) -> model::store::Revision {
        model::store::Revision {
            seq,
            kind: kind.to_string(),
            rev_hash: "abcdef0123456789".to_string(),
            actor: "hook".to_string(),
            item: None,
            because: None,
            a4_old_stock: None,
            refused_call: None,
            served_at: served_at.map(String::from),
        }
    }

    #[test]
    fn history_summarises_a_run_of_item_served_and_keeps_every_other_event() {
        let log = vec![
            revision(1, "declare", None),
            revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
            revision(3, "item_served", Some("2026-10-03T10:00:00Z")),
            revision(4, "item_served", Some("2026-10-02T10:00:00Z")),
            revision(5, "gate_refused", None),
            revision(6, "item_served", Some("2026-10-05T10:00:00Z")),
            revision(7, "revise", None),
        ];
        let out = render_history(&log, false);
        assert!(out.contains("seq 2-4 item_served x3, 2026-10-01T10:00:00Z to 2026-10-03T10:00:00Z"), "{out}");
        assert!(out.contains("seq 6-6 item_served x1, at 2026-10-05T10:00:00Z"), "{out}");
        for kept in ["seq 1 declare", "seq 5 gate_refused", "seq 7 revise"] {
            assert!(out.contains(kept), "{kept} must stay in full: {out}");
        }
        assert!(!out.contains("seq 3 item_served"), "the run is one line: {out}");
        assert_eq!(out.lines().count(), 5, "{out}");
    }

    #[test]
    fn history_with_all_returns_every_item_served_line() {
        let log = vec![
            revision(1, "declare", None),
            revision(2, "item_served", Some("2026-10-01T10:00:00Z")),
            revision(3, "item_served", Some("2026-10-02T10:00:00Z")),
        ];
        let out = render_history(&log, true);
        assert_eq!(out.lines().count(), 3, "{out}");
        assert!(out.contains("seq 2 item_served") && out.contains("seq 3 item_served"), "{out}");
        assert!(!out.contains("summarised"), "{out}");
    }

    #[tokio::test]
    async fn history_through_the_real_tool_folds_served_events_unless_all_is_asked() {
        let srv = server();
        let args = base_remember("served-history-1");
        let args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        {
            let mut store = srv.store.lock().unwrap();
            for day in 1..=5 {
                let body = format!(r#"{{"served_at":"2026-10-0{day}T08:00:00Z"}}"#);
                store
                    .append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "served-history-1", None, &body)
                    .unwrap();
            }
        }
        let short = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), ..Default::default() })).await;
        assert!(short.contains("item_served x5, 2026-10-01T08:00:00Z to 2026-10-05T08:00:00Z"), "{short}");
        assert!(short.contains("seq 1 fact_created"), "{short}");
        let full = srv.history(Parameters(HistoryArgs { id: "served-history-1".to_string(), all: true, ..Default::default() })).await;
        assert_eq!(full.matches(" item_served by ").count(), 5, "{full}");
    }

    // --------------------------------------------------------- absent_all
    //
    // The SET form of Absent (check_kind "absent_all", paired with
    // check_literals instead of check_literal): one rule that forbids
    // SEVERAL literals together as ONE item, rather than one near-duplicate
    // item per literal - see `Check::AbsentAll`'s own doc comment and this
    // task's own report (the owner's typography rule forbidding six
    // punctuation characters is the concrete case this exists for). Each
    // test below is named after the exact defect it prevents, mirroring the
    // single-literal check section above.

    #[tokio::test]
    async fn remember_accepts_an_absent_all_check_and_it_round_trips() {
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-absent-all-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-absent-all-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "the stored item must carry the full literal set, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn remember_refuses_absent_all_with_no_check_literals_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-7");
        args.text = "a rule that names absent_all but gives no literals to forbid".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_giving_both_check_literal_and_check_literals_and_writes_nothing() {
        // One of the two refusal grounds this task adds at the argument-shape
        // layer (model::gate::build_check): a single literal and a set are
        // mutually exclusive ways to describe a check, never given together.
        let srv = server();
        let mut args = base_remember("check-refuse-8");
        args.text = "a rule that confuses the single and set literal forms".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literal = Some("TODO".to_string());
        args.check_literals = vec!["FIXME".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name both conflicting fields: {reply}");
        assert!(reply.contains("check_literals"), "expected the reason to name both conflicting fields: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_check_literals_on_contains_and_writes_nothing() {
        // The other refusal ground this task adds: a SET given to a
        // check_kind that only ever takes a single literal.
        let srv = server();
        let mut args = base_remember("check-refuse-9");
        args.text = "a rule that gives contains a whole set instead of one literal".to_string();
        args.check_kind = Some("contains".to_string());
        args.check_path = Some("LICENSE".to_string());
        args.check_literals = vec!["GPLv3".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literal"), "expected the reason to name check_literal: {reply}");
        assert!(reply.contains("contains"), "expected the reason to name the offending kind: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_four_check_fields_keeps_an_existing_absent_all_set_untouched() {
        // Why: `check_literals` is a `Vec`, not an
        // `Option` - if the "omit everything keeps the existing check"
        // condition in this crate's own `revise` forgot to also require
        // `args.check_literals.is_empty()`, an unrelated revise (changing
        // only, say, severity) would fall into the "replace the check
        // wholesale" branch instead, calling `build_check` with `check_kind:
        // None` and refusing the whole revise outright.
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-keep-absent-all-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-absent-all-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-absent-all-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "omitting all four check fields must keep the existing set untouched, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn revise_replaces_a_single_literal_check_with_an_absent_all_set() {
        // The "replace wholesale" branch, proven for the set form: swapping
        // a Check::Absent for a Check::AbsentAll is an ordinary correction,
        // not a drop (mirrors `a_revise_that_changes_the_check_form_is_
        // accepted` in gate.rs, one layer down).
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-upgrade-to-set-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
        args.check_kind = Some("absent".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literal = Some("\u{2014}".to_string());
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("widening the typography check from one dash to the whole forbidden set".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-upgrade-to-set-1".to_string(),
            text: Some("docs/STYLE.md never carries an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026)".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("absent_all".to_string()),
            check_path: Some("docs/STYLE.md".to_string()),
            check_literal: None,
            check_literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-upgrade-to-set-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::AbsentAll {
                path: "docs/STYLE.md".to_string(),
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            })
        );
    }

    // -------------------------------------------------------------- forbidden
    //
    // The path-less SET form (check_kind "forbidden", paired with
    // check_literals and NO check_path): a standing prohibition with
    // nothing to anchor to, unlike absent_all's own file-anchored set - see
    // `Check::Forbidden`'s own doc comment and this task's own report (the
    // owner's typography rule, applying everywhere rather than to one
    // directory as a currency-proof formality, is the concrete case this
    // exists for). Each test below is named after the exact defect it
    // prevents, mirroring the absent_all section above.

    #[tokio::test]
    async fn remember_accepts_a_forbidden_check_and_it_round_trips() {
        let srv = server();
        let mut args = base_remember("check-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(Check::Forbidden {
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "the stored item must carry the full literal set, and no check_path at all"
        );
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_with_no_check_literals_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-10");
        args.text = "a rule that names forbidden but gives no literals to forbid".to_string();
        args.check_kind = Some("forbidden".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the missing field: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_given_a_check_path_and_writes_nothing() {
        // THE GROUND UNIQUE TO THIS KIND: forbidden carries no path at all -
        // a check_path given alongside check_kind "forbidden" must be
        // refused by name, never silently accepted and dropped, and never
        // silently accepted and misread as an anchor it will never be.
        let srv = server();
        let mut args = base_remember("check-refuse-11");
        args.text = "a rule that gives forbidden a check_path it has no use for".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["TODO".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_path"), "expected the reason to name the offending field: {reply}");
        assert!(reply.contains("forbidden"), "expected the reason to name the offending kind: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn remember_refuses_forbidden_given_a_single_check_literal_instead_of_a_list_and_writes_nothing() {
        let srv = server();
        let mut args = base_remember("check-refuse-12");
        args.text = "a rule that gives forbidden one literal instead of a set".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literal = Some("TODO".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("check_literals"), "expected the reason to name the field to use instead: {reply}");
        assert!(srv.store.lock().unwrap().get_all_events().unwrap().is_empty(), "a refused remember must write nothing");
    }

    #[tokio::test]
    async fn revise_that_omits_all_four_check_fields_keeps_an_existing_forbidden_set_untouched() {
        // The Forbidden counterpart to `revise_that_omits_all_four_check_
        // fields_keeps_an_existing_absent_all_set_untouched` above: proves
        // the same "check_literals is a Vec, not an Option" omit convention
        // holds for the path-less form too.
        let srv = server();
        let mut args = base_remember("check-keep-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), en dash (U+2013) or ellipsis (U+2026), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("lowering severity to prove an unrelated field change still lands".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-keep-forbidden-1".to_string(),
            text: None,
            severity: Some("costly".to_string()), // change an unrelated field
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-keep-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Costly), "the field that WAS mentioned must change");
        assert_eq!(
            item.check,
            Some(Check::Forbidden {
                literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "\u{2026}".to_string()],
            }),
            "omitting all four check fields must keep the existing set untouched, not just one entry of it"
        );
    }

    #[tokio::test]
    async fn revise_replaces_an_absent_all_check_with_a_forbidden_one() {
        // The "replace wholesale" branch, proven across the one boundary
        // that is new here: FROM a check that carries a path TO one that
        // carries none at all - mirrors `revise_replaces_a_single_literal_
        // check_with_an_absent_all_set` above, and the same swap
        // `gate.rs`'s own `a_revise_that_swaps_a_path_carrying_check_for_a_
        // path_less_forbidden_one_is_accepted` proves one layer down; this
        // is the same property proven through the real MCP tool surface.
        let srv = server_knowing(&["docs-fixture"]);
        let _checkout = registered_checkout(&srv, "docs-fixture", &[("docs/STYLE.md", "# Style\n")]);
        let mut args = base_remember("check-downgrade-to-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "docs/STYLE.md never carries an em dash (U+2014)".to_string();
        args.check_kind = Some("absent_all".to_string());
        args.check_path = Some("docs/STYLE.md".to_string());
        args.check_literals = vec!["\u{2014}".to_string()];
        args.project = Some("docs-fixture".to_string());
        args.always = false;
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "docs/STYLE.md".to_string() }];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(stored.starts_with("stored") && stored.contains("teeth: wired, not proven"), "{stored}");

        let revise_args = ReviseArgs {
            because: Some("fixture: the rule no longer depends on one file, so it drops the path-carrying form".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-downgrade-to-forbidden-1".to_string(),
            text: Some("never write an em dash (U+2014), anywhere".to_string()),
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("forbidden".to_string()),
            check_path: None,
            check_literal: None,
            check_literals: vec!["\u{2014}".to_string()],
            check_exempt: vec![],
            moments: None,
            targets: Some(vec![]),
            always: Some(true),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-downgrade-to-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, Some(Check::Forbidden { literals: vec!["\u{2014}".to_string()] }));
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_forbidden_check_succeeds() {
        // The Forbidden counterpart to `revise_clearing_a_populated_check_
        // succeeds` (which uses PathExists): ground 9's field-preservation
        // check must not confuse a DELIBERATE clear with a silent drop for
        // the path-less form either.
        let srv = server();
        let mut args = base_remember("check-clear-populated-forbidden-1");
        // A check that refuses and a reason that nothing can catch the
        // mistake may not be introduced together: this rule
        // answers the teeth question with its check.
        args.tags = vec![];
        args.text = "never write an em dash (U+2014), anywhere".to_string();
        args.check_kind = Some("forbidden".to_string());
        args.check_literals = vec!["\u{2014}".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: Some("the em dash rule is now enforced by the shared style linter instead".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "check-clear-populated-forbidden-1".to_string(),
            text: None,
            severity: None,
            project: None,
            // Clearing the check of a heavy rule takes the reason that
            // nothing can catch its mistake, in the same call.
            tags: Some(base_remember("unused").tags),
            expires: None,
            key: None,
            falsifier: None,
            check_kind: Some("".to_string()), // deliberate clear
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "check-clear-populated-forbidden-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "a deliberate clear must actually clear the field");
    }

    // ---------------------------------------- clearing the other five fields
    //
    // JOB 1 then JOB 2. Before JOB 2's fix, each of
    // these five tests proved (empirically, through this same real
    // `ThorMcpServer::revise` path, not `gate::revise` in isolation) that a
    // deliberate clear was refused exactly like `check`'s above - the crate's
    // own INSTRUCTIONS constant, and every one of these fields' own
    // `ReviseArgs` doc comments, promise "omit keeps, empty string clears",
    // but ground 9 in `model/src/gate.rs` compared `existing`/`updated`
    // unconditionally, with no channel for "the caller asked for this" to
    // reach it. `model::gate::ClearedFields` is the fix (see `check`'s test
    // above for the full explanation) - each test below now proves the
    // documented convention actually holds, per field.

    #[tokio::test]
    async fn revise_clearing_a_populated_severity_succeeds() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-severity-1");
        // A second field, left alone by this revise, to prove clearing one
        // field never disturbs a sibling that was never named.
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            // clearing a heavy rule's severity is a weakening
            // even with no check, so it owes one sentence of why.
            because: Some("the fixture is only about the clear convention".to_string()),
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-severity-1".to_string(),
            text: None,
            severity: Some("".to_string()), // deliberate clear, per the documented convention
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, None, "a deliberate clear must actually clear the field");
        assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_project_succeeds() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-1");
        // A REAL project name on purpose, never "global"/"null"/"-" - those
        // spellings already normalise to None on both sides of the
        // comparison before ground 9 ever runs (see `model/tests/the_
        // global_tier_is_never_a_project.rs`'s `repairing_an_already_
        // stored_global_is_not_a_dropped_field`), which would prove that
        // pre-existing repair path, not the ClearedFields one this test
        // means to prove.
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-project-1".to_string(),
            text: None,
            severity: None,
            project: Some("".to_string()), // deliberate clear
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "a deliberate clear must actually clear the field");
    }

    /// Why: the documented way to clear a field being
    /// unreachable by the very agent the documentation is written for.
    /// Measured six times an empty string does not survive
    /// the MCP call layer - the value disappears and the request never
    /// arrives as valid JSON. A promise nobody can use is worse than no
    /// promise, so a whitespace-only value clears too. No legitimate case is
    /// lost: none of the clearable fields has any use for a value made of
    /// spaces.
    #[tokio::test]
    async fn a_whitespace_only_value_clears_a_field_just_like_an_empty_string() {
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-ws");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-project-ws".to_string(),
            text: None,
            severity: None,
            project: Some("   ".to_string()), // the reachable spelling of a clear
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "a whitespace-only value must clear, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-ws".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "the field must actually be cleared, not set to whitespace");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_expires_succeeds() {
        let srv = server_knowing(&["test-project"]);
        // Only a Report may carry expires (gate::declare ground 2) -
        // blank_report already sets expires: Some ("").
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-1"))).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-expires-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: Some("".to_string()), // deliberate clear
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, None, "a deliberate clear must actually clear the field");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_key_succeeds() {
        let srv = server();
        // A Rule on purpose, not a Lookup: a Lookup REQUIRES a key
        // (gate::declare ground 6), so clearing it there would still be
        // refused by declare(updated) regardless of ground 9, confounding
        // what this test means to isolate. Nothing refuses a non-Lookup
        // carrying a key - it is simply meaningless there, per
        // RememberArgs' own doc comment.
        let mut args = base_remember("clear-key-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-key-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: Some("".to_string()), // deliberate clear
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, None, "a deliberate clear must actually clear the field");
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_falsifier_succeeds() {
        let srv = server_knowing(&["test-project"]);
        // A Report on purpose, not a Rule/Orientation: those two REQUIRE a
        // falsifier (gate::declare ground 10), so clearing it there would
        // still be refused by declare(updated) regardless of ground 9,
        // confounding what this test means to isolate - a Report may carry
        // one, but is never required to.
        let mut args = blank_report("clear-falsifier-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-falsifier-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: Some("".to_string()), // deliberate clear
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.falsifier, None, "a deliberate clear must actually clear the field");
    }

    /// THE PROPERTY THE SIX TESTS ABOVE DO NOT COVER: none of them can, by
    /// construction, exercise an ACCIDENTAL drop - the raw MCP arguments
    /// already distinguish "omitted" from "explicit empty string" before an
    /// `Item` is ever built, so nothing reaches `revise` able to drop a
    /// field without also setting its `ClearedFields` flag. That other half
    /// (a field named cleared never excuses a DIFFERENT, unnamed field from
    /// also vanishing) is proved directly against `model::gate::revise` and
    /// `ClearedFields::baseline` in `gate.rs`'s own `cleared_fields` tests -
    /// see `clearing_one_field_does_not_excuse_an_unnamed_field_from_also_
    /// vanishing` there. This test instead pins the ordinary, most likely
    /// accidental-drop shape AT THIS CRATE'S OWN BOUNDARY: a bindings-drop
    /// (the one field left with no "empty clears it" convention at all - an
    /// empty binding list is always refused, on purpose, same as `tags` used
    /// to be before it got one - see the tags-clearing tests below) must
    /// still be refused exactly as before, proving a deliberate clear of one
    /// field never widens the door for a different, unnamed field.
    ///
    /// The fixture is an Orientation, not a Rule, for the same reason the
    /// sibling test above uses one: a Rule with zero bindings is refused by
    /// `gate::declare`'s own ground before ground 9 ever gets a turn.
    #[tokio::test]
    async fn clearing_severity_in_the_same_revise_that_drops_bindings_still_refuses_the_bindings_drop() {
        let srv = server();
        let mut args = base_remember("clear-severity-keep-bindings-refusal-1");
        args.kind = "orientation".to_string();
        // Same reason as the sibling test above: a light rule isolates ground 9.
        args.severity = Some("house_style".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-severity-keep-bindings-refusal-1".to_string(),
            text: None,
            severity: Some("".to_string()), // deliberate, legitimate clear
            project: None,
            tags: None,
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            // Never had a clear convention - still a silent drop (see the
            // sibling test above on why naming any one of the three empties
            // all three).
            moments: Some(vec![]),
            targets: Some(vec![]),
            always: Some(false),
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.contains("REFUSED"), "expected the bindings drop to still be refused, got: {reply}");
        assert!(reply.contains("binding"), "expected the reason to name the dropped field: {reply}");

        let get_reply =
            srv.get(Parameters(GetArgs { id: "clear-severity-keep-bindings-refusal-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::HouseStyle), "a refused revise must change nothing");
        assert!(!item.bindings.is_empty(), "a refused revise must change nothing, bindings included");
    }

    // -------------------------------------------------------------- tags
    //
    // Why: an item whose only tag is stale must be able to lose that tag through
    // `revise`. `tags: []` is refused unconditionally by ground 9 (see the two tests
    // above on why `tags` sits apart from `bindings`), even though
    // `Option<Vec<String>>` already tells "omitted" apart from "given, but empty"
    // without any help from the model crate. `tags_cleared` (in `revise` itself) is the
    // fix; each test below pins one leg of the resulting convention.

    #[tokio::test]
    async fn revise_that_omits_tags_keeps_the_current_tags() {
        let srv = server();
        let mut args = base_remember("keep-tags-1");
        // Ground 11 (`gate::shape_problems`) asks a Rule the "no-literal"
        // question whenever it is heavy (irreversible/costly severity) OR
        // its own text names something concrete, unless it carries a check
        // or already answered the question in its tags. House style plus
        // base_remember's plain default text ("never force-push to main",
        // which names nothing concrete on its own - see that fixture's own
        // comment) keeps BOTH halves of that OR false, so this fixture's
        // tags can be anything this test wants them to be, not specifically
        // the no-literal reason base_remember sets.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string(), "ci".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "keep-tags-1".to_string(),
            // Same edit `revise_updates_text_and_keeps_untouched_fields`
            // uses: plain prose, nothing that reads as a command, flag or
            // path - ground 11 (see `gate::shape_problems`) reruns on the
            // REVISED text too, and a literal-looking edit here would
            // refuse this call for an unrelated reason, not the one this
            // test is about.
            text: Some("never force-push to main, ever".to_string()),
            severity: None,
            project: None,
            tags: None, // omitted - must keep the current tags untouched
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "keep-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            teeth_free(&item.tags),
            vec!["safety".to_string(), "ci".to_string()],
            "an omitted tags field must keep the current tags"
        );
    }

    #[tokio::test]
    async fn revise_clearing_a_populated_tags_list_succeeds_and_the_reply_says_so() {
        let srv = server();
        let mut args = base_remember("clear-tags-1");
        // See the sibling test above on why this needs to be house_style,
        // not just a lighter tag: ground 11 keys on severity OR a literal
        // in the text, and this fixture's tags replace base_remember's own
        // no-literal answer.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string(), "ci".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "clear-tags-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: Some(vec![]), // deliberate clear, per the documented convention
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "expected a deliberate clear to succeed, got: {reply}");
        assert!(reply.contains("tags cleared"), "expected the reply to say tags were cleared, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.tags,
            vec![model::store::TEETH_NOTE_TAG.to_string()],
            "a deliberate clear clears every tag of the writer's; THOR's own label is not the writer's to clear"
        );
    }

    #[tokio::test]
    async fn revise_with_a_new_tags_list_replaces_the_whole_set() {
        let srv = server();
        let mut args = base_remember("replace-tags-1");
        // See the first tags test above on why this needs to be house_style.
        args.severity = Some("house_style".to_string());
        args.tags = vec!["safety".to_string()];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let revise_args = ReviseArgs {
            because: None,
            new_collection_named_by_owner: None,
            append: None,
            replace_from: None,
            replace_to: None,
            id: "replace-tags-1".to_string(),
            text: None,
            severity: None,
            project: None,
            tags: Some(vec!["reviewed".to_string(), "ci".to_string()]),
            expires: None,
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: None,
            targets: None,
            always: None,
            clear_severity: false,
            clear_project: false,
            clear_expires: false,
            clear_key: false,
            clear_falsifier: false,
            clear_check: false,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
        };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise_args)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        // A replace is not a clear, so the reply must not claim one.
        assert!(!reply.contains("tags cleared"), "a replace is not a clear: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "replace-tags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            teeth_free(&item.tags),
            vec!["reviewed".to_string(), "ci".to_string()],
            "a new list must replace the whole set, old tags included"
        );
    }

    // -------------------------------------------------------- clear_* flags
    //
    // Why: bitten twice through this real tool surface
    // Every clearing test above types the
    // field's own empty string, the one spelling `ReviseArgs`' doc comments
    // have ever documented - and an assistant's own tool-call layer drops
    // that empty-string argument before it ever reaches this server, so the
    // documented clear was never actually reachable from the very caller the
    // documentation is written for. Both sessions gave up, retracted the
    // rule they meant to correct, and stored a fresh one with no check -
    // silently losing its history instead of fixing it. `clear_severity`,
    // `clear_project`, `clear_expires`, `clear_key`, `clear_falsifier` and
    // `clear_check` (see `merge_clear_flag`'s own doc comment) are the fix: a
    // plain JSON boolean survives every tool-call layer this crate has
    // measured a string getting dropped by, folded into the exact same
    // `ClearedFields` handling the empty string has always used - never a
    // second mechanism. Each test below is named after the exact property it
    // pins, and fails when the fix it names is reverted.

    #[tokio::test]
    async fn clear_severity_flag_clears_a_populated_severity() {
        // The flag-spelled twin of `revise_clearing_a_populated_severity_
        // succeeds` above. Fails if `clear_severity` regresses to a no-op
        // (the merge dropped, or never wired into `severity_arg`): the reply
        // would still say "revised" (the call is otherwise valid) but
        // `item.severity` would still read back as `irreversible`.
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-severity-flag-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-severity-flag-1".to_string(),
                clear_severity: true,
                because: Some("the fixture is only about the clear flag".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, None, "clear_severity must actually clear the field");
        assert_eq!(item.project, Some("thor2".to_string()), "a field nobody asked to clear must survive untouched");
    }

    #[tokio::test]
    async fn clear_project_flag_clears_a_populated_project() {
        // The flag-spelled twin of `revise_clearing_a_populated_project_
        // succeeds` above. Fails the same way: a reverted `clear_project`
        // still replies "revised" but leaves `item.project` at "thor2".
        let srv = server_knowing(&["thor2"]);
        let mut args = base_remember("clear-project-flag-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-project-flag-1".to_string(),
                clear_project: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, None, "clear_project must actually clear the field");
    }

    #[tokio::test]
    async fn clear_expires_flag_clears_a_populated_expires() {
        // The flag-spelled twin of `revise_clearing_a_populated_expires_
        // succeeds` above; same Report fixture, for the same reason (only a
        // Report may carry expires at all).
        let srv = server_knowing(&["test-project"]);
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-flag-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-expires-flag-1".to_string(),
                clear_expires: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, None, "clear_expires must actually clear the field");
    }

    #[tokio::test]
    async fn clear_key_flag_clears_a_populated_key() {
        // The flag-spelled twin of `revise_clearing_a_populated_key_
        // succeeds` above; a Rule on purpose, not a Lookup, for the same
        // reason that sibling test gives (a Lookup REQUIRES a key, which
        // would confound this test with a different refusal).
        let srv = server();
        let mut args = base_remember("clear-key-flag-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-key-flag-1".to_string(),
                clear_key: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, None, "clear_key must actually clear the field");
    }

    #[tokio::test]
    async fn clear_falsifier_flag_clears_a_populated_falsifier() {
        // The flag-spelled twin of `revise_clearing_a_populated_falsifier_
        // succeeds` above; a Report on purpose, not a Rule/Orientation
        // (those two REQUIRE a falsifier, which would confound this test).
        let srv = server_knowing(&["test-project"]);
        let mut args = blank_report("clear-falsifier-flag-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-falsifier-flag-1".to_string(),
                clear_falsifier: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "expected the flag to clear it, got: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-flag-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.falsifier, None, "clear_falsifier must actually clear the field");
    }

    // `clear_check` has no standalone "clears the field" test of its own:
    // clearing a POPULATED check on a Rule/Orientation is always a
    // weakening (see `weakenings` in model::gate), so the two tests right
    // below - refused with no `because`, accepted and named with one - are
    // that test, and a third copy would prove nothing the second does not.

    #[tokio::test]
    async fn clear_check_flag_on_a_checked_rule_with_no_because_is_refused_by_ground_28() {
        // The flag-spelled twin of `revise_refuses_weakening_a_checked_
        // rule_with_no_because` above: GROUND 28 must fire identically
        // whichever spelling asked for the clear, because `clear_check` is
        // folded into `check_kind` (see the `revise` handler's own comment
        // on `check_kind_arg`) before `weakenings` ever runs - the two
        // spellings build the exact same `updated` item. Fails if
        // `clear_check` bypassed that fold instead of joining it: the reply
        // would start with "revised" instead of "REFUSED", proving a clear
        // could take the teeth off a proof-backed rule with no reason
        // recorded anywhere - the whole hole ground 28 exists to close.
        let srv = server();
        let mut args = base_remember("clear-check-flag-no-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-flag-no-because-1".to_string(),
                clear_check: true,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(
            reply.contains("this clears the check of a rule that can refuse a write"),
            "the refusal must name the weakening GROUND 28 saw: {reply}"
        );
        assert!(reply.to_lowercase().contains("because"), "the refusal must say to give `because`: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-no-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.check.is_some(), "a refused weakening must change nothing");
    }

    #[tokio::test]
    async fn clear_check_flag_on_a_checked_rule_with_a_because_is_accepted_and_named() {
        // The flag-spelled twin of `revise_accepts_weakening_a_checked_
        // rule_with_a_because_and_the_reply_names_it` above, and also this
        // flag's own "clears the field" proof (see the comment above these
        // two tests on why that is one test, not two).
        let srv = server();
        let mut args = base_remember("clear-check-flag-with-because-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-flag-with-because-1".to_string(),
                clear_check: true,
                because: Some("the roadmap file check is redundant now that CI verifies it".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(reply.contains("weakened: check cleared"), "the reply must name the weakening: {reply}");
        assert!(
            reply.contains("because: the roadmap file check is redundant now that CI verifies it"),
            "the reply must echo the reason back: {reply}"
        );

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-flag-with-because-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.check, None, "clear_check must actually clear the field");
    }

    #[tokio::test]
    async fn clear_severity_together_with_a_real_severity_is_refused_naming_the_conflict() {
        // Fails if `merge_clear_flag`'s own conflict check is reverted (or
        // its call site stops passing `args.clear_severity` through): the
        // flag and the value would stop contradicting each other, and this
        // reply would start with "revised" - silently picking a winner
        // instead of refusing the contradiction outright.
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("clear-severity-conflict-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-severity-conflict-1".to_string(),
                clear_severity: true,
                severity: Some("costly".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'severity'"), "{reply}");
        assert!(reply.contains("clear_severity"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-severity-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_project_together_with_a_real_project_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["thor2", "other-project"]);
        let mut args = base_remember("clear-project-conflict-1");
        args.project = Some("thor2".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-project-conflict-1".to_string(),
                clear_project: true,
                project: Some("other-project".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'project'"), "{reply}");
        assert!(reply.contains("clear_project"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-project-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.project, Some("thor2".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_expires_together_with_a_real_expires_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["test-project"]);
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(blank_report("clear-expires-conflict-1"))).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-expires-conflict-1".to_string(),
                clear_expires: true,
                expires: Some("2028-01-01".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'expires'"), "{reply}");
        assert!(reply.contains("clear_expires"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-expires-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.expires, Some("2027-01-01".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_key_together_with_a_real_key_is_refused_naming_the_conflict() {
        let srv = server();
        let mut args = base_remember("clear-key-conflict-1");
        args.key = Some("some-lookup-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-key-conflict-1".to_string(),
                clear_key: true,
                key: Some("another-key".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'key'"), "{reply}");
        assert!(reply.contains("clear_key"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-key-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.key, Some("some-lookup-key".to_string()), "a refused revise must change nothing");
    }

    #[tokio::test]
    async fn clear_falsifier_together_with_a_real_falsifier_is_refused_naming_the_conflict() {
        let srv = server_knowing(&["test-project"]);
        let mut args = blank_report("clear-falsifier-conflict-1");
        args.falsifier = Some("this incident happens again within a week".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-falsifier-conflict-1".to_string(),
                clear_falsifier: true,
                falsifier: Some("a different falsifier entirely".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'falsifier'"), "{reply}");
        assert!(reply.contains("clear_falsifier"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-falsifier-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.falsifier,
            Some("this incident happens again within a week".to_string()),
            "a refused revise must change nothing"
        );
    }

    #[tokio::test]
    async fn clear_check_together_with_a_real_check_kind_is_refused_naming_the_conflict() {
        // `clear_check`'s own conflict check, separate from the
        // check_path/check_literal/check_literals one below: asking to
        // clear the check while also naming a REAL check_kind to replace it
        // with is the same contradiction the other five flags refuse, just
        // spelled on the one field whose empty-string convention lives on
        // `check_kind` rather than on a field of its own.
        let srv = server();
        let mut args = base_remember("clear-check-conflict-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-conflict-1".to_string(),
                clear_check: true,
                check_kind: Some("forbidden".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("invalid 'check_kind'"), "{reply}");
        assert!(reply.contains("clear_check"), "the refusal must name the flag: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused revise must change nothing"
        );
    }

    #[tokio::test]
    async fn clear_check_together_with_a_check_path_is_refused_and_changes_nothing() {
        // The flag-spelled twin of `revise_clearing_check_kind_while_also_
        // giving_check_path_is_refused_and_changes_nothing` above: proves
        // `clear_check` is folded into `check_kind` BEFORE that same
        // check_path/check_literal/check_literals conflict branch runs,
        // rather than a second, separate check that might disagree with it.
        // Fails if `clear_check` skipped that fold: the reply would start
        // with "revised" and check_path would silently replace the check
        // instead of being refused alongside the clear. The reply is checked
        // against the CONFLICT branch's own wording, not merely "invalid
        // check" - `check_kind: None, check_path: Some(_)` alone is ALSO
        // refused, by a different ground with the same "invalid check"
        // prefix, which would let this test pass for the wrong reason if
        // `clear_check` silently stopped reaching this branch at all.
        let srv = server();
        let mut args = base_remember("clear-check-path-conflict-1");
        args = RememberArgs { id: args.id.clone(), ..roadmap_rule(&args.id) };
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "clear-check-path-conflict-1".to_string(),
                clear_check: true,
                check_path: Some("OTHER.md".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("clearing a check takes none of them"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "clear-check-path-conflict-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "a refused clear attempt must change nothing"
        );
    }

    #[tokio::test]
    async fn a_plain_revise_with_no_clear_flags_leaves_every_field_unchanged() {
        // THE PROPERTY THAT MAKES THE SIX FLAGS SAFE TO ADD: a revise that
        // never mentions any of them must behave EXACTLY as it did before
        // they existed - every `clear_*` bool defaults to `false`, and
        // `merge_clear_flag` must be a true no-op on `false`. Fails if any
        // default flipped to `true`, or if the merge changed a value it was
        // never asked to touch: the text edit below would still land
        // (proving the call itself works) but one of severity/project/key/
        // check would no longer match the fixture's own values.
        let srv = server_knowing(&["thor2"]);
        let mut args = roadmap_rule("plain-revise-no-flags-1");
        args.project = Some("thor2".to_string());
        args.key = Some("some-key".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "plain-revise-no-flags-1".to_string(),
                text: Some("the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(!reply.contains("weakened"), "an ordinary edit must not be read as a weakening: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "plain-revise-no-flags-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.text, "the roadmap lives in ROADMAP.md, updated every quarter; never write zz-roadmap-marker");
        assert_eq!(item.severity, Some(ItemSeverity::Irreversible), "untouched field must be kept");
        assert_eq!(item.project, Some("thor2".to_string()), "untouched field must be kept");
        assert_eq!(item.key, Some("some-key".to_string()), "untouched field must be kept");
        assert_eq!(
            item.check,
            Some(roadmap_check()),
            "untouched field must be kept"
        );
    }

    // ----------------------------------------------------------- pin/unpin

    #[tokio::test]
    async fn pin_adds_the_always_binding_and_it_shows_up() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("pin-1");
        args.always = false;
        // A project, because a source-file anchor on a GLOBAL item is refused
        // by ground 19: it would fire in every repository that has a file by
        // that name. Real callers name the project; so does this fixture.
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/pin_test.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reason = Some("fixture: this rule must hold in every conversation, not only at one file".to_string());
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-1".to_string(), because: reason })).await;
        assert!(reply.starts_with("pinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "pin-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(item.bindings.contains(&Binding::Always), "a pinned item must carry the Always binding: {item:?}");
        assert!(
            item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
            "pin must keep the item's other bindings, not replace them: {item:?}"
        );
    }

    // ----------------------------------- the pinned start block: the owner's rules

    /// A pin request for a project rule with no place binding.
    fn plain_pin(id: &str, text: &str, because: Option<&str>) -> RememberArgs {
        let mut args = base_remember(id);
        args.text = text.to_string();
        args.severity = None;
        args.tags = vec![];
        args.always = true;
        args.project = Some("some-project".to_string());
        args.targets = vec![];
        args.because = because.map(str::to_string);
        args
    }

    /// Fills the pinned block of 'some-project' until less than `room` bytes are left.
    fn fill_pinned_block(srv: &ThorMcpServer, room: usize) {
        let mut store = srv.store.lock().unwrap();
        let mut n = 0;
        loop {
            let used = model::store::standing_block_use(&store, &["some-project".to_string()], false, 1).first().map_or(0, |b| b.used);
            let used = used.max(model::item::standing_head_bytes());
            if model::item::STANDING_BLOCK_LIMIT_BYTES - used < room {
                return;
            }
            let item = model::item::Item {
                id: format!("fill-{n:03}"),
                kind: Kind::Rule,
                text: format!("filler {n:03} {}", "w".repeat(240)),
                bindings: vec![Binding::Always],
                severity: None,
                project: Some("some-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("the filler turns out to matter".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &item).unwrap();
            n += 1;
        }
    }

    /// A pin of a rule that names a place is refused, with nothing written, and says why.
    #[tokio::test]
    async fn a_pin_of_a_rule_bound_to_a_place_is_refused_and_says_why() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("place-1");
        args.always = false;
        args.because = None;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        for because in [Some("fixture: short".to_string())] {
            let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-1".to_string(), because })).await;
            assert!(reply.starts_with("REFUSED"), "{reply}");
            assert!(reply.contains("arrives when it is needed") && reply.contains("hold in every conversation"), "{reply}");
            assert!(reply.contains("`because`") && reply.contains("20 characters"), "the way out is named: {reply}");
            assert!(!still_pinned(&srv, "place-1"), "nothing was written");
        }
        // The same through remember and through revise.
        let mut pinned = base_remember("place-2");
        pinned.because = Some("fixture: short".to_string());
        pinned.project = Some("some-project".to_string());
        pinned.targets = vec![TargetArg { kind: "command".to_string(), value: "git push".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(pinned)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "place-2").is_err(), "nothing was stored");
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "place-1".to_string(), because: Some("fixture: short".to_string()), always: Some(true), targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/place_1.rs".to_string() }]), ..Default::default() }))
            .await;
        assert!(reply.starts_with("REFUSED") && reply.contains("arrives when it is needed"), "{reply}");
        // A pin with no place binding is not affected.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("plain-1", "Keep every answer short and plain.", Some("fixture: ok")))).await;
        assert!(reply.starts_with("stored"), "{reply}");
    }

    /// With `because` of 20 characters the place-bound pin is written, the reason is in the
    /// history, and doctor lists it. A pin that already stands is left alone.
    #[tokio::test]
    async fn a_place_bound_pin_with_a_reason_is_written_and_kept_in_the_history() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("place-3");
        args.always = false;
        args.because = None;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/place_3.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        let reason = "fixture: every session touches this file, so it must hold in every conversation";
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "place-3".to_string(), because: Some(reason.to_string()) })).await;
        assert!(reply.starts_with("pinned"), "{reply}");
        let store = srv.store.lock().unwrap();
        let item = model::store::show(&store, "place-3").unwrap();
        assert!(item.bindings.contains(&Binding::Always) && model::store::is_place_reason_pin(&item), "{item:?}");
        let history = model::store::history(&store, "place-3").unwrap();
        assert!(history.iter().any(|r| r.because.as_deref() == Some(reason)), "the reason is in the history");
        let (place, overflow) = model::store::pin_exceptions(&store);
        assert_eq!(place, vec![("place-3".to_string(), Some("some-project".to_string()))]);
        assert!(overflow.is_empty());
    }

    /// A pin that would not fit the full block is refused with the three steps in order.
    #[tokio::test]
    async fn a_pin_that_does_not_fit_the_full_block_is_refused_with_the_steps_in_order() {
        let (_dir, _db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some("fixture: no room")))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("session start block of project 'some-project'"), "{reply}");
        let (fold, down, owner) = (reply.find("(1) FOLD"), reply.find("(2) UNPIN OR RETRACT"), reply.find("(3) If none can go, ASK THE OWNER"));
        assert!(fold.is_some() && down > fold && owner > down, "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "too-many").is_err(), "nothing was stored");
        // A reason that is not the owner's quoted message does not lift it.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("too-many", &text, Some("there is plenty of room for this one, really")))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("the owner's"), "{reply}");
    }

    /// The owner's own go, checked by the hook, writes the pin as an overflow pin: out of the
    /// block, kept for the first prompt. A quote nobody witnessed, or a piece of his message, does not.
    #[tokio::test]
    async fn the_owners_checked_go_writes_an_overflow_pin_and_an_unchecked_quote_does_not() {
        let (dir, db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let message = "Ja, zet overflow-1 maar vast, dat geldt in elk gesprek.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner said yes: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        let witness = |because: &str| {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": "overflow-1", "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            )
        };

        // Unchecked: the hook never saw it.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("not one whole message of the last two the owner typed"), "an unwitnessed quote is only text: {reply}");
        // A piece of his message is not his message.
        let piece = "the owner said yes: \"Ja, zet overflow-1 maar vast\"";
        witness(piece);
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(piece)))).await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "overflow-1").is_err());

        // The whole message, witnessed.
        witness(&quote);
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("overflow-1", &text, Some(&quote)))).await;
        assert!(reply.starts_with("stored"), "{reply}");
        let store = srv.store.lock().unwrap();
        let item = model::store::show(&store, "overflow-1").unwrap();
        assert!(model::store::is_overflow_pin(&item) && item.bindings.contains(&Binding::Always), "{item:?}");
        // Not counted in the block's bytes, named as an overflow pin (the hook delivers it at the
        // first prompt: see the serve hook test).
        let use_of = model::store::standing_block_use(&store, &["some-project".to_string()], false, 100);
        let block = use_of.first().expect("the block");
        assert!(!block.largest.iter().any(|(id, _)| id == "overflow-1"), "not in the block: {block:?}");
        assert!(block.overflow.iter().any(|(id, _)| id == "overflow-1"), "{block:?}");
        let (_, overflow) = model::store::pin_exceptions(&store);
        assert_eq!(overflow.len(), 1);
    }

    /// THE START BLOCK IS THE OWNER'S: no pin without his own whole message, through any of the
    /// three tools; with it the pin is written (also when the block has room); an already pinned
    /// note can still be revised.
    #[tokio::test]
    async fn a_pin_needs_the_owners_own_message_and_a_pinned_note_can_still_be_revised() {
        let (dir, db, srv) = unpin_fixture();
        // Without his words, through remember, pin and revise: refused, nothing written.
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(plain_pin("own-1", "Keep every answer short.", None))).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's") && reply.contains("repeat the call"), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "own-1").is_err(), "nothing was stored");
        let mut unpinned = plain_pin("own-2", "Keep every answer plain.", None);
        unpinned.always = false;
        unpinned.targets = vec![TargetArg { kind: "path".to_string(), value: "src/own_2.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(unpinned)).await.starts_with("stored"));
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some("I think it should come along in every conversation".to_string()) })).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
        let revise = ReviseArgs { id: "own-2".to_string(), always: Some(true), ..Default::default() };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("start block is the owner's"), "{reply}");
        assert!(!still_pinned(&srv, "own-2"), "nothing was written");

        // With his whole message, witnessed by the hook: written.
        let message = "Ja, laat own-2 maar in elk gesprek meekomen.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner said: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "own-2", "because": quote }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "own-2".to_string(), because: Some(quote) })).await;
        assert!(reply.starts_with("pinned"), "{reply}");
        assert!(still_pinned(&srv, "own-2"));

        // An already pinned note keeps being maintained without asking him again.
        let revise = ReviseArgs { id: "own-2".to_string(), text: Some("Keep every answer plain and short.".to_string()), ..Default::default() };
        let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(revise)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(still_pinned(&srv, "own-2"));
    }

    /// A rule filed under a subject that has no folder says so in its reply.
    #[tokio::test]
    async fn a_note_filed_under_a_project_with_no_folder_says_so() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = plain_pin("sub-1", "The tiles come from the shop on the corner.", None);
        args.always = false;
        args.targets = vec![TargetArg { kind: "project".to_string(), value: "some-project".to_string() }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");
        assert!(reply.contains("'some-project' has 1 note but no folder of its own"), "{reply}");
        assert!(reply.contains("run the installer with --topic from inside it"), "{reply}");
    }

    /// A caller cannot write the exception tags itself: a copy of them is dropped.
    #[tokio::test]
    async fn the_exception_tags_cannot_be_written_by_the_caller() {
        let (_dir, _db, srv) = unpin_fixture();
        fill_pinned_block(&srv, 300);
        let text = format!("Hold the line on this: {}", "v".repeat(270));
        let mut args = plain_pin("forged-1", &text, Some("fixture: x"));
        args.tags = vec![model::store::OVERFLOW_PIN_TAG.to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("(3) If none can go"), "{reply}");
    }

    #[tokio::test]
    async fn unpin_removes_the_always_binding_but_keeps_the_rest() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("unpin-1");
        args.always = true;
        args.project = Some("some-project".to_string()); // see the note in the pin test
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/unpin_test.rs".to_string() }];
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));

        let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-1".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
        assert!(reply.starts_with("unpinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "unpin-1".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert!(!item.bindings.contains(&Binding::Always), "unpin must remove the Always binding: {item:?}");
        assert!(
            item.bindings.iter().any(|b| matches!(b, Binding::Target { .. })),
            "unpin must keep the item's other bindings: {item:?}"
        );
    }

    /// Why: unpinning an item whose ONLY binding is
    /// Always would leave it with none at all - a Rule/Orientation with no
    /// binding can never fire (see `model::gate::declare`, ground 1), so this
    /// must refuse loudly rather than silently create a rule nothing can ever
    /// trigger again.
    #[tokio::test]
    async fn unpin_that_would_empty_the_bindings_is_refused() {
        let srv = server();
        // base_remember is Always-bound only: no moments, no targets.
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("unpin-2"))).await.starts_with("stored"));

        let reply = srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: "unpin-2".to_string(), because: Some(STALE_BECAUSE.to_string()) })).await;
        assert!(reply.contains("REFUSED"), "expected a loud refusal, got: {reply}");
        assert!(reply.contains("no binding"), "expected the reason to name the empty-binding problem: {reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "unpin-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.bindings, vec![Binding::Always], "a refused unpin must change nothing");
    }

    #[tokio::test]
    async fn pinning_an_already_pinned_item_is_idempotent() {
        let srv = server();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pin-2"))).await.starts_with("stored")); // already always: true

        let reply = srv.pin(Meta::new(), RawArgs::default(), Parameters(PinArgs { id: "pin-2".to_string(), because: None })).await;
        assert!(reply.contains("already pinned"), "{reply}");

        let get_reply = srv.get(Parameters(GetArgs { id: "pin-2".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).unwrap();
        assert_eq!(item.bindings, vec![Binding::Always], "pinning twice must never duplicate the binding");

        let events = srv.store.lock().unwrap().get_all_events().unwrap();
        assert_eq!(events.len(), 1, "an idempotent pin must not append a redundant revision");
    }

    // --------------------------------------------------------------- lookup

    #[tokio::test]
    async fn lookup_finds_across_project_boundaries() {
        // Named after the defect it prevents: session start scopes to a
        // project on purpose, but lookup (surface 4) must not - an item
        // declared under a DIFFERENT project must still come back.
        let srv = server_knowing(&["project-a", "project-b"]);
        let mut a = RememberArgs {
            kind: "report".to_string(),
            expires: Some("2027-01-01".to_string()),
            falsifier: None,
            always: false,
            project: Some("project-a".to_string()),
            ..blank_report("cross-proj-a")
        };
        // Distinct text on purpose (past the near-duplicate refusal in
        // model::store::declare, which is keyed on kind + text and does not
        // itself look at project) - "filament" is what the lookup query
        // below matches on, and it appears in both without the two texts
        // being the same fact reworded.
        a.text = "shared filament tuning notes for PLA nozzle temperature".to_string();
        let mut b = RememberArgs { project: Some("project-b".to_string()), ..blank_report("cross-proj-b") };
        b.text = "shared filament tuning notes for ABS bed adhesion settings".to_string();
        b.expires = Some("2027-01-01".to_string());

        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(a)).await.starts_with("stored"));
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(b)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("filament".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("cross-proj-a"), "{reply}");
        assert!(reply.contains("cross-proj-b"), "expected an item from a different project too: {reply}");
    }

    /// The agent's tool and the CLI's `search` finish an answer through one function
    /// (`serve::lookup::finish`): evaluation reports are left out and counted, and come back on
    /// `kind: report`, on `include_evaluations`, and on an exact id.
    #[tokio::test]
    async fn both_doors_onto_lookup_leave_out_evaluation_reports_alike() {
        let srv = server_knowing(&["test-project"]);
        let mut weekly = blank_report("eval-shop-2026-12-01");
        weekly.text = "weekly review of the shop notes".to_string();
        let mut plain = blank_report("shop-notes");
        plain.text = "plain notes about the shop".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(plain)).await.starts_with("stored"));
        let filed = remembered_item(&weekly).unwrap();
        let mut filed = filed;
        filed.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        srv.store.lock().unwrap().append_created_unless_live("s", "l", "a", &filed.id, &model::store::canonical_body(&filed).unwrap()).unwrap();

        let ask = |kind: Option<&str>, include: Option<bool>, query: &str| LookupArgs {
            scope: None,
            query: Some(query.to_string()),
            key: None,
            kind: kind.map(str::to_string),
            include_evaluations: include,
        };
        let plain_reply = srv.lookup(Parameters(ask(None, None, "shop"))).await;
        assert!(!plain_reply.contains("eval-shop-2026-12-01"), "{plain_reply}");
        assert!(plain_reply.contains("(1 evaluation report(s) left out; pass kind: report or include_evaluations: true)"), "{plain_reply}");
        let flagged = srv.lookup(Parameters(ask(None, Some(true), "shop"))).await;
        assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
        let by_kind = srv.lookup(Parameters(ask(Some("report"), None, "shop"))).await;
        assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
        let by_id = srv.lookup(Parameters(ask(None, None, "eval-shop-2026-12-01"))).await;
        assert!(by_id.starts_with("eval-shop-2026-12-01"), "{by_id}");
        let empty = srv.lookup(Parameters(ask(None, None, "weekly review"))).await;
        assert!(empty.contains("no matches") && empty.contains("1 evaluation report(s) left out"), "{empty}");
    }

    #[tokio::test]
    async fn lookup_by_key_answers_only_the_exact_lookup() {
        let srv = server_knowing(&["release-checklist", "test-project"]);
        let mut lookup_item = blank_report("release-checklist-item");
        lookup_item.kind = "lookup".to_string();
        lookup_item.text = "the release checklist lives in RELEASE.md".to_string();
        lookup_item.key = Some("release-checklist".to_string());
        lookup_item.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(lookup_item)).await.starts_with("stored"));

        let hit = srv
            .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("release-checklist".to_string()), kind: None, include_evaluations: None }))
            .await;
        assert!(hit.contains("RELEASE.md"), "{hit}");

        let miss = srv
            .lookup(Parameters(LookupArgs { scope: None, query: None, key: Some("no-such-key".to_string()), kind: None, include_evaluations: None }))
            .await;
        assert!(miss.contains("no lookup found"), "{miss}");
    }

    /// CHANGED DELIBERATELY and the old promise is written out
    /// so the change is not silent: calling `lookup` with neither argument used
    /// to be a named error telling you to pass one. It now answers the question
    /// that error made unanswerable - which addresses exist.
    ///
    /// Why: the store held 2 `Lookup` items out of 3523 and
    /// neither had ever been served. `search` filters that kind out by design,
    /// so the only way in is an exact key - and nothing could ask which keys
    /// there are. A holder nobody can discover is a write-only holder, which is
    /// why lists ended up stored as loose facts instead, where an answer is
    /// capped and still looks complete.
    #[tokio::test]
    async fn lookup_with_neither_query_nor_key_returns_the_catalogue() {
        let srv = server_knowing(&["boeken", "test-project"]);
        let mut register = blank_report("reg-boeken");
        register.kind = "lookup".to_string();
        register.key = Some("boeken 2026-08".to_string());
        register.text = "2026-08-11 Dune\n2026-08-16 Piranesi".to_string();
        register.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

        let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
        assert!(reply.contains("boeken"), "the scope must be named: {reply}");
        assert!(reply.contains("2 rows"), "the row count must be exact: {reply}");
        assert!(reply.contains("2026-08-11"), "the span must show when it starts: {reply}");
    }

    /// The register's own key decides its scope, so opening a lane costs
    /// nothing but writing the register - there is no table to keep in step.
    #[tokio::test]
    async fn a_register_announces_its_own_scope() {
        let srv = server_knowing(&["uitgaven"]);
        let mut register = blank_report("reg-uitgaven-2026-08");
        register.kind = "lookup".to_string();
        register.key = Some("uitgaven 2026-08".to_string());
        register.text = "2026-08-16 tandarts 85 euro".to_string();
        register.expires = None;
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await.starts_with("stored"));

        let reply = srv.lookup(Parameters(LookupArgs { scope: None, query: None, key: None, kind: None, include_evaluations: None })).await;
        assert!(reply.contains("scope uitgaven"), "the first word of the key is the scope: {reply}");
    }

    /// THE COMPLAINT THIS ANSWERS, from the owner a collection
    /// must work like an index, not like one page with a thousand lines on it.
    ///
    /// So a collection GROWS by writing another ordinary item carrying the same
    /// scope - never by appending to a page that already exists - and opening
    /// the scope lists them, one line each. Two books, two items, two lines,
    /// with the second one not glued onto the first.
    #[tokio::test]
    async fn a_second_entry_in_a_scope_is_its_own_item_not_a_line_glued_onto_the_first() {
        let srv = server_knowing(&["boeken"]);
        for (id, text) in [
            ("boek-dune", "2026-08-11 Dune - Frank Herbert, uitgelezen"),
            ("boek-piranesi", "2026-08-16 Piranesi - Susanna Clarke, halverwege"),
        ] {
            let mut book = blank_report(id);
            book.project = Some("boeken".to_string());
            book.text = text.to_string();
            assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(book)).await.starts_with("stored"));
        }

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: Some("boeken".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("scope boeken: 3 item(s)"), "the true size comes first, seed included: {reply}");
        let listed: Vec<&str> = reply.lines().filter(|l| l.starts_with("  boek-")).collect();
        assert_eq!(listed.len(), 2, "one line per book, in date order: {reply}");
        assert!(listed[0].contains("Dune") && listed[1].contains("Piranesi"), "{reply}");
    }

    /// A scope narrows a search; it can never widen one. The unscoped answer
    /// holds both books, the scoped answer holds only the one filed there.
    #[tokio::test]
    async fn a_scope_narrows_a_query_to_that_scope_alone() {
        let srv = server_knowing(&["boeken", "eten"]);
        for (id, text, scope) in [
            ("boek-desem", "Desem - het complete handboek over gist", "boeken"),
            ("recept-desem", "Desembrood bakken: 20 uur rijzen op kamertemperatuur", "eten"),
        ] {
            let mut it = blank_report(id);
            it.project = Some(scope.to_string());
            it.text = text.to_string();
            assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(it)).await.starts_with("stored"));
        }

        let wide = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("desem".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(wide.contains("boek-desem") && wide.contains("recept-desem"), "{wide}");

        let narrow = srv
            .lookup(Parameters(LookupArgs {
                scope: Some("boeken".to_string()),
                query: Some("desem".to_string()),
                key: None,
                kind: None,
                include_evaluations: None,
            }))
            .await;
        assert!(narrow.contains("boek-desem"), "the hit filed here survives: {narrow}");
        assert!(!narrow.contains("recept-desem"), "the one filed elsewhere is gone: {narrow}");
    }

    /// THE FRICTION THIS REMOVES. Without the list attached, a fresh agent
    /// needs three calls to file one everyday fact: write, get refused, look up
    /// the scopes, write again. The refusal has to carry the choice, because
    /// the gate that produces it is handed an item and never the store.
    #[tokio::test]
    async fn a_write_with_no_scope_is_refused_with_the_existing_scopes_named() {
        let srv = server_knowing(&["eten"]);
        let mut filed = blank_report("recept-1");
        filed.project = Some("eten".to_string());
        filed.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(filed)).await.starts_with("stored"));

        let mut loose = blank_report("sportschema-1");
        loose.project = None;
        loose.text = "Push/pull/legs, drie keer per week.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(loose)).await;

        assert!(reply.contains("REFUSED"), "a write with no scope must not land: {reply}");
        assert!(reply.contains("scopes that already exist"), "the choice must come with the refusal: {reply}");
        assert!(reply.contains("eten"), "and it must name the real ones: {reply}");
        assert!(reply.contains("ask the owner"), "if none fits, asking beats inventing: {reply}");
    }

    /// Why: measured twice in two days: an agent filed the
    /// owner's personal profile under a collection nobody had ever named, and
    /// the next session proposed a second one beside it. Both were about his
    /// own life and belonged in the library; nothing asked, because nothing
    /// could.
    #[tokio::test]
    async fn opening_a_collection_nobody_named_is_refused_and_names_both_lanes() {
        let srv = server_knowing(&["eten"]);
        let mut invented = blank_report("voeding-1");
        invented.project = Some("voeding-fitness".to_string());
        invented.text = "140 g eiwit per dag, wei na de training.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(invented)).await;

        assert!(reply.contains("REFUSED"), "an invented collection must not land: {reply}");
        assert!(reply.contains("voeding-fitness"), "it must say which name it refused: {reply}");
        assert!(reply.contains("scopes that already exist"), "the work lane, to pick from: {reply}");
        assert!(reply.contains("shelves in the library"), "and the other lane, which is often the right one: {reply}");
        assert!(reply.contains("ASK HIM"), "asking beats inventing: {reply}");
        assert!(
            reply.contains("new_collection_named_by_owner"),
            "and the refusal has to say how to finish once he answers: {reply}"
        );
    }

    /// A register carries its collection in its own key, so an agent writing
    /// one is opening a collection whatever it looks like - that is exactly how
    /// the profile got in.
    ///
    /// an agent hit this exact refusal for a Lookup,
    /// could not tell what field it was even about (nothing said the KEY was
    /// the thing to change), and abandoned the write. The refusal must now
    /// say plainly that a Lookup's key IS the place it opens, alongside the
    /// key it refused.
    #[tokio::test]
    async fn a_register_on_an_unnamed_key_is_refused_too() {
        let srv = server_knowing(&["eten"]);
        let mut register = blank_report("profiel-1");
        register.kind = "lookup".to_string();
        register.key = Some("profiel".to_string());
        register.project = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(register)).await;
        assert!(reply.contains("REFUSED"), "a register opens a collection too: {reply}");
        assert!(reply.contains("profiel"), "{reply}");
        assert!(
            reply.contains("a Lookup's key IS the place it opens"),
            "a Lookup's refusal must say plainly that the key is what to change: {reply}"
        );
    }

    /// Why: measured in a sandbox on a freshly installed
    /// store: the Stop hook (`serve::setup_debt`) holds every turn until
    /// `model::store::OWNER_SETUP_ANSWERS_ID` exists as a live item, but a
    /// brand-new store names zero scopes - `server()` below, not
    /// `server_knowing`, is the point - so the one write setup is waiting on
    /// is exactly the write both the collection gate and gate ground 21
    /// would otherwise refuse. Proven through `remember` itself, the real
    /// tool path an agent actually calls, not only `model::gate::declare`.
    #[tokio::test]
    async fn the_owner_setup_answers_land_on_a_store_with_zero_scopes() {
        let srv = server();
        let mut args = blank_report(model::store::OWNER_SETUP_ANSWERS_ID);
        args.project = None;
        args.text = "reply length: short. language: Dutch. lanes: work only.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "the setup answer must land on a store with no scopes at all: {reply}");
    }

    /// THE NARROW SCOPE THIS EXEMPTION MUST KEEP, at the collection gate
    /// too: any other project-less Report is refused exactly as before, and
    /// never by way of an invented `new_collection_named_by_owner`.
    #[tokio::test]
    async fn any_other_id_with_no_project_is_still_refused_on_a_store_with_zero_scopes() {
        let srv = server();
        let mut args = blank_report("some-other-report");
        args.project = None;
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("REFUSED"), "only the setup answer id is exempt: {reply}");
        assert!(reply.contains(model::gate::NO_SCOPE_PROBLEM), "ground 21 must still be the one speaking: {reply}");
        assert!(
            !reply.contains("new_collection_named_by_owner"),
            "an empty store refuses through ground 21, never by inviting an invented collection: {reply}"
        );
    }

    /// Why: doctor named four items
    /// owed a judgement, all four retracted, and marking one moved the
    /// counter. A debt payable with the dead is not a debt.
    #[tokio::test]
    async fn a_verdict_on_a_retracted_item_is_refused_and_records_nothing() {
        let srv = server_knowing(&["eten"]);
        let mut doomed = blank_report("weg-ermee");
        doomed.project = Some("eten".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(doomed)).await.starts_with("stored"));
        assert!(srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
                id: "weg-ermee".to_string(),
                reason: "toch niet waar gebleken".to_string(),
            }))
            .await
            .starts_with("retracted"));

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-ermee".to_string(), noise: true, place: None })).await;
        assert!(reply.contains("not live"), "{reply}");
        assert!(reply.contains("Nothing was recorded"), "{reply}");
    }

    /// The agent door has to be able to CORRECT what it filed, or the only
    /// way to fix a typo is a second entry saying the same thing better -
    /// which is how a shelf stops being worth reading.
    #[tokio::test]
    async fn shelve_with_a_number_corrects_that_entry_instead_of_filing_a_second_one() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "eten".to_string(),
                title: "Spareribs met kersenhout".to_string(),
                body: "Twee uur op 120 graden.".to_string(),
                labels: vec!["bbq".to_string()],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(filed.starts_with("filed"), "{filed}");
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let fixed = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                title: "Spareribs met appelhout".to_string(),
                body: String::new(),
                labels: vec![],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(fixed.starts_with("revised"), "{fixed}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.entries("eten", None).unwrap().len(), 1, "one entry, not two");
        let now = lib.get(id).unwrap().unwrap();
        assert!(now.title.contains("appelhout"));
        assert!(now.body.contains("120 graden"), "a field you did not mention keeps its value");
        assert_eq!(lib.history(id).unwrap().len(), 1, "and the old version is kept");
    }

    /// THE PILE THIS REFUSES, measured the night it was written: a schema, an
    /// injury, the equipment, a measurement and a nutrition plan arrived as one
    /// entry, twice, from two different models. Prose in the tool description
    /// moved one of them and not the other.
    #[tokio::test]
    async fn a_long_body_with_no_answer_is_refused_and_says_to_split_it() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "fitness".to_string(),
                title: "Alles over mijn training".to_string(),
                body: "x".repeat(900),
                labels: vec![],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("SPLIT IT"), "the first way out is splitting: {reply}");
        assert!(reply.contains("one_thing_because"), "and the second is naming the one thing: {reply}");
    }

    /// Why: measured on the cheapest model: it read the
    /// escape hatch in the tool schema, filled it in on its FIRST call, and
    /// never saw the refusal - so the pile landed with a reason that listed
    /// four things while claiming to name one.
    #[tokio::test]
    async fn an_answer_given_before_the_question_was_asked_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "fitness".to_string(),
                title: "Bovenlichaamtraining na 8 maanden pauze".to_string(),
                body: "x".repeat(1013),
                labels: vec![],
                one_thing_because: Some(
                    "Dit is een trainingsplan met schema, gewichten, voeding en preventie".to_string(),
                ),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "the pile must stop at the question: {reply}");
    }

    /// A long entry that IS one thing goes in - the owner's own library holds a
    /// pizza dough recipe of 1478 characters, and refusing that to catch a pile
    /// would be the cure being worse.
    #[tokio::test]
    async fn a_long_body_that_names_the_one_thing_it_is_lands() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let args = || ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Pizzadeeg voor de Kamado".to_string(),
            body: "x".repeat(900),
            labels: vec![],
            one_thing_because: Some("dit is een recept voor pizzadeeg".to_string()),
            ..Default::default()
        };
        // The first call is refused even WITH the reason: answering a question
        // that was never asked is what let a five-part pile in.
        let first = srv.shelve(Parameters(args())).await;
        assert!(first.contains("REFUSED"), "the question comes first: {first}");
        let second = srv.shelve(Parameters(args())).await;
        assert!(second.starts_with("filed"), "and the same call after it lands: {second}");
    }

    /// A tick is not an answer. If four words is too much to write, the honest
    /// reading is that it was not one thing.
    #[tokio::test]
    async fn a_one_word_excuse_does_not_get_a_pile_past_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let args = || ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Van alles".to_string(),
            body: "x".repeat(900),
            labels: vec![],
            one_thing_because: Some("ja".to_string()),
            ..Default::default()
        };
        assert!(srv.shelve(Parameters(args())).await.contains("REFUSED"));
        let again = srv.shelve(Parameters(args())).await;
        assert!(again.contains("REFUSED"), "a tick is not an answer, however often it is sent: {again}");
    }

    /// The ordinary entry - and 74 of the owner's 84 are under 300 characters -
    /// is never asked anything.
    #[tokio::test]
    async fn a_normal_sized_entry_is_never_asked_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: None,
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                body: "Twee uur op 120 graden met kersenhout, dan 30 minuten in folie.".to_string(),
                labels: vec!["bbq".to_string()],
                one_thing_because: None,
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("filed"), "{reply}");
    }

    /// Why: creation lives not only behind the `library`
    /// command-line binary, so an agent that asked the owner what to call a
    /// new shelf and got an answer still had no way to act on it. The
    /// refusal itself has to name the field that finishes the job, or asking
    /// is a dead end.
    #[tokio::test]
    async fn filing_onto_an_unknown_shelf_is_refused_and_names_the_field_to_answer_with() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("eten"), "the shelves that exist: {reply}");
        assert!(reply.contains("ASK the owner"), "asking beats inventing: {reply}");
        assert!(
            reply.contains("new_shelf_named_by_owner"),
            "and it has to say how to finish once he answers: {reply}"
        );

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.shelves().unwrap().len(), 1, "nothing was created by the refused attempt");
    }

    /// The way through when nothing fits: the agent asked, the owner named
    /// it, and the name he gave comes back on the next call - which now
    /// actually creates the shelf, rather than refusing a second time.
    #[tokio::test]
    async fn a_shelf_the_owner_named_himself_is_created_and_the_entry_filed_in_one_call() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                new_shelf_named_by_owner: Some("sport".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.starts_with("filed"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        let shelves = lib.shelves().unwrap();
        assert!(shelves.iter().any(|s| s.name == "sport"), "{shelves:?}");
        assert_eq!(lib.entries("sport", None).unwrap().len(), 1, "and the entry landed on it");
    }

    /// The name has to be the one being filed, or the field is just a box
    /// that was ticked - the same enforcement `new_collection_named_by_owner`
    /// already gets on the code lane.
    #[tokio::test]
    async fn a_new_shelf_name_that_does_not_match_what_is_being_filed_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "sport".to_string(),
                title: "Push pull legs".to_string(),
                new_shelf_named_by_owner: Some("hardlopen".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("have to be the same word"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert_eq!(lib.shelves().unwrap().len(), 1, "no shelf was created on a mismatch");
    }

    /// The ceiling has to hold even when the owner himself named the shelf -
    /// the whole point is that something gets merged first, not that the
    /// field is a way around the limit.
    #[tokio::test]
    async fn a_new_shelf_past_the_ceiling_is_refused_even_when_the_owner_named_it() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        let seed = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        for i in 0..::library::MAX_SHELVES {
            seed.create_shelf(&format!("plank{i}"), "").unwrap();
        }

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "nog-een".to_string(),
                title: "iets".to_string(),
                new_shelf_named_by_owner: Some("nog-een".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("ceiling"), "{reply}");
        assert_eq!(seed.shelves().unwrap().len(), ::library::MAX_SHELVES, "still at the ceiling, not past it");
    }

    /// NOTHING IS EVER DELETED, now reachable from the agent's own door: a
    /// retired entry disappears from the shelf listing and from search, and
    /// `library` still returns it whole, by number, marked retired.
    #[tokio::test]
    async fn retiring_an_entry_through_shelve_hides_it_from_listing_and_search_but_not_from_get() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let keep = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Pizzadeeg voor de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(keep.starts_with("filed"), "{keep}");

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Mislukt experiment met bier in het deeg".to_string(),
                ..Default::default()
            }))
            .await;
        assert!(filed.starts_with("filed"), "{filed}");
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let retired = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                retire: true,
                retire_because: Some("smaakte nergens naar".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(retired.starts_with("retired"), "{retired}");

        let listing = srv
            .library(Parameters(LibraryArgs { shelf: Some("eten".to_string()), query: None, label: None, id: None }))
            .await;
        assert!(!listing.contains("Mislukt experiment"), "gone from the listing: {listing}");
        assert!(listing.contains("Pizzadeeg"), "the survivor stays: {listing}");

        let searched = srv
            .library(Parameters(LibraryArgs {
                shelf: None,
                query: Some("Mislukt experiment".to_string()),
                label: None,
                id: None,
            }))
            .await;
        assert!(!searched.contains("Mislukt experiment"), "gone from search too: {searched}");

        let whole =
            srv.library(Parameters(LibraryArgs { shelf: None, query: None, label: None, id: Some(id) })).await;
        assert!(whole.contains("Mislukt experiment"), "still readable whole by number: {whole}");
        assert!(whole.contains("retired"), "and marked as such: {whole}");
    }

    #[tokio::test]
    async fn retire_without_an_id_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                retire: true,
                retire_because: Some("omdat".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("needs an id"), "{reply}");
    }

    /// ONE THING PER CALL: retire may not smuggle a correction in beside it,
    /// or nobody could later tell whether the new wording was ever read
    /// before the entry left the shelf.
    #[tokio::test]
    async fn retire_together_with_a_body_change_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs {
                id: Some(id),
                shelf: "eten".to_string(),
                body: "een nieuwe tekst".to_string(),
                retire: true,
                retire_because: Some("omdat".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("one thing per call"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
    }

    /// The same requirement `retract` makes on the code lane, reused here:
    /// without a reason nobody can tell a decision from an accident later.
    #[tokio::test]
    async fn retire_without_a_reason_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
            .with_library(dir.path().join("library.db"));
        ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

        let filed = srv
            .shelve(Parameters(ShelveArgs {
                shelf: "eten".to_string(),
                title: "Spareribs op de Kamado".to_string(),
                ..Default::default()
            }))
            .await;
        let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

        let reply = srv
            .shelve(Parameters(ShelveArgs { id: Some(id), shelf: "eten".to_string(), retire: true, ..Default::default() }))
            .await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("reason"), "{reply}");

        let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
        assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
    }

    /// A verdict on something that is gone is not a verdict: the debt could
    /// be paid with the dead, which is what made the count worthless.
    #[tokio::test]
    async fn marking_a_retracted_item_is_refused_and_records_nothing() {
        let srv = server_knowing(&["eten"]);
        let mut args = blank_report("weg-hiermee");
        args.project = Some("eten".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await.starts_with("stored"));
        assert!(srv
            .retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs {
                id: "weg-hiermee".to_string(),
                reason: "wrong from the start".to_string(),
            }))
            .await
            .starts_with("retracted"));

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "weg-hiermee".to_string(), noise: true, place: None })).await;
        assert!(reply.contains("not live"), "{reply}");
        assert!(reply.contains("Nothing was recorded"), "{reply}");
    }

    /// The way through when nothing fits: the agent asked, the owner named it,
    /// and the name he gave comes back on the next call. Without this the
    /// refusal is a dead end - it tells the agent to ask and then has nothing
    /// for the answer.
    #[tokio::test]
    async fn a_collection_the_owner_named_himself_is_opened_on_the_next_call() {
        let srv = server_knowing(&["eten"]);
        let mut asked = blank_report("loop-1");
        asked.project = Some("hardlopen".to_string());
        asked.new_collection_named_by_owner = Some("hardlopen".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(asked)).await.starts_with("stored"));
    }

    /// The name has to be the one being written, or the field is just a box
    /// that was ticked - which is exactly the enforcement this workspace
    /// refuses to build.
    #[tokio::test]
    async fn a_name_that_does_not_match_what_is_being_written_is_still_refused() {
        let srv = server_knowing(&["eten"]);
        let mut sneaky = blank_report("loop-2");
        sneaky.project = Some("sport".to_string());
        sneaky.new_collection_named_by_owner = Some("hardlopen".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(sneaky)).await;
        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(reply.contains("have to be the same word"), "{reply}");
    }

    /// Filing into a collection that EXISTS is the whole point, and stays one
    /// call. A door that made every write ask would be friction, not a gate.
    #[tokio::test]
    async fn filing_into_a_collection_that_already_exists_still_lands_in_one_call() {
        let srv = server_knowing(&["eten"]);
        let mut fits = blank_report("recept-1");
        fits.project = Some("eten".to_string());
        fits.text = "Zoete aardappel uit de oven met bruine boter.".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fits)).await.starts_with("stored"));
    }

    /// ANOTHER SPELLING OF A COLLECTION THAT EXISTS IS NOT A NEW COLLECTION
    /// ('Acme tool tracking' and 'Acme-tool-tracking' both existed): the write
    /// is refused with the spelling to use and nothing is written; the exact
    /// spelling, and a spelling the owner named himself, still land.
    #[tokio::test]
    async fn another_spelling_of_an_existing_collection_is_refused_with_the_spelling_to_use() {
        let srv = server_knowing(&["Acme-tool-tracking"]);
        let other_spelling = |named_by_owner: Option<&str>| {
            let mut other = blank_report("acme-1");
            other.project = Some("Acme tool tracking".to_string());
            other.text = "The tracker prints one label per tool.".to_string();
            other.new_collection_named_by_owner = named_by_owner.map(str::to_string);
            other
        };
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other_spelling(None))).await;
        assert!(reply.starts_with("REFUSED"), "{reply}");
        assert!(reply.contains("another spelling of 'Acme-tool-tracking'") && reply.contains("project: 'Acme-tool-tracking'"), "{reply}");
        assert!(reply.contains("Nothing was written"), "{reply}");
        assert!(!srv.store.lock().unwrap().get_all_events().unwrap().iter().any(|e| e.entity_id == "acme-1"), "nothing was stored");

        let mut exact = blank_report("acme-2");
        exact.project = Some("Acme-tool-tracking".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(exact)).await.starts_with("stored"));

        let named = other_spelling(Some("Acme tool tracking"));
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(named)).await.starts_with("stored"), "the owner has the final word");
    }

    /// A spelling only THOR's own records use (an evaluation start) is not an
    /// existing project beside a spelling with real items: a write under it is
    /// refused with the real spelling. A project with ONLY THOR's own records
    /// and no other spelling still takes a write, as before.
    #[tokio::test]
    async fn a_spelling_only_thors_own_records_use_is_not_an_existing_project() {
        let srv = server_knowing(&["Acme tool tracking"]);
        let own = |id: &str, project: &str| {
            let item = model::item::Item {
                id: id.to_string(),
                kind: Kind::Report,
                text: "THOR's own record".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some(project.to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            let event = (id.to_string(), model::store::canonical_body(&item).unwrap());
            srv.store
                .lock()
                .unwrap()
                .append_event("s", "s", "eval-machine", thor_core::event_store::EventKind::FactCreated, &event.0, None, &event.1)
                .unwrap();
        };
        own("evaluation-start-acme-tool-tracking-7", "Acme-tool-tracking");
        let blocker = model::store::Blocker::WorkingTreeDiffers { path: "a.md".to_string() };
        own(&model::store::machine_point_id("Acme-tool-tracking", &blocker), "Acme-tool-tracking");
        own("evaluation-start-fresh-3", "Fresh");

        let mut other = blank_report("acme-3");
        other.project = Some("Acme-tool-tracking".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(other)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("another spelling of 'Acme tool tracking'"), "{reply}");

        let mut fresh = blank_report("fresh-1");
        fresh.project = Some("Fresh".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(fresh)).await.starts_with("stored"));
    }

    /// The one new name this door allows: the checkout's own project key, which
    /// the owner wrote himself when he gave the repository a memory. Refusing
    /// that would mean no new project could ever record its first fact.
    #[tokio::test]
    async fn the_checkouts_own_project_key_may_still_be_used_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".thor-project"), "verse-repo\n").unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

        let mut first = blank_report("eerste-feit");
        first.project = Some("verse-repo".to_string());
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(first)).await.starts_with("stored"));
    }

    /// Why: the hint must not send the owner
    /// to `install --project <name>`, back when the plain command indexed
    /// nothing without that flag. `install` now reads a checkout's code (and
    /// records it in the memory, see `ops::install::record_project_opened`)
    /// under its own resolved name whether or not `--project` is given, so
    /// the flag is no longer what opens the scope - the hint must say so.
    #[tokio::test]
    async fn the_unscoped_hint_points_at_plain_install_never_the_project_flag() {
        let dir = tempfile::tempdir().unwrap();
        // No.thor-project marker: the "checkout never opened" case the hint
        // exists for.
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());

        let mut item = blank_report("first-note");
        item.project = Some("brand-new-project".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(item)).await;

        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(!reply.contains("install --project"), "the retired --project advice must be gone: {reply}");
        assert!(
            reply.contains("run from inside this repository") && reply.contains("`install"),
            "the hint must point at running install from inside the checkout instead: {reply}"
        );
        assert!(reply.contains(" --db \""), "the printed command names the store to install into (F7): {reply}");
        assert!(
            reply.contains("This folder has no memory of its own yet")
                && reply.contains("makes every later write land under that name"),
            "the rest of what the hint teaches must survive untouched: {reply}"
        );
    }

    /// The list is attached to THAT refusal only. Every other refusal stays as
    /// short as it was - a menu stapled to an unrelated complaint is noise.
    #[tokio::test]
    async fn any_other_refusal_does_not_get_the_scope_list_stapled_to_it() {
        let srv = server();
        let mut too_long = blank_report("rule-too-long");
        too_long.kind = "rule".to_string();
        too_long.project = None;
        too_long.text = "x".repeat(400);
        too_long.always = true;
        too_long.falsifier = Some("this turns out to be wrong".to_string());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(too_long)).await;

        assert!(reply.contains("REFUSED"), "{reply}");
        assert!(!reply.contains("scopes that already exist"), "only the no-scope refusal carries the list: {reply}");
    }

    /// An empty scope says so and points back at the catalogue, rather than
    /// looking like a memory that holds nothing at all.
    #[tokio::test]
    async fn an_unknown_scope_names_itself_and_points_back_at_the_catalogue() {
        let srv = server();
        let reply = srv
            .lookup(Parameters(LookupArgs { scope: Some("bestaatniet".to_string()), query: None, key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("bestaatniet"), "{reply}");
        assert!(reply.contains("no arguments"), "the way back is named: {reply}");
    }

    /// Why: (GAP 1): before this server cached a loaded
    /// embedder (see `ThorMcpServer`'s own `embedder_cache` field and
    /// `serve::lookup::search_best_effort_cached`), every `lookup` call
    /// reloaded the ONNX model from disk from scratch, even on a long-lived
    /// server. This wires a (fresh, empty) vectors sidecar so `lookup` takes
    /// the SAME code path production does (`Some(path) =>
    /// search_best_effort_cached`/`search`, see the `lookup` tool's own
    /// match), then calls it twice and asserts the two answers agree - the
    /// regression guard this workspace's own convention prefers when a
    /// direct load-count is not practical to assert (see
    /// `serve/src/lookup.rs`'s `search_best_effort_cached_reuses_the_same_
    /// cache_slot_across_two_calls` for why a genuine "loaded exactly once"
    /// counter needs a real ONNX model this test suite deliberately does not
    /// ship, feature build or not).
    #[tokio::test]
    async fn two_consecutive_lookups_on_the_same_server_answer_identically() {
        let vectors_dir = tempfile::tempdir().unwrap();
        let vectors_path = vectors_dir.path().join("v.db");
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_vectors(vectors_path);
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("cache-regression-1"))).await;

        let first = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        let second = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("force-push".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert_eq!(first, second, "two consecutive lookups on the same server must answer identically");
        assert!(first.contains("cache-regression-1"), "{first}");
    }

    // ------------------------------------------------------ lookup: kind

    /// Why: three
    /// natural-language questions returned 8 to 9 long Reports out of every 10
    /// hits, with the short Rule that actually answered the question nowhere
    /// in the top ten - a caller had no way to say "rules and orientations
    /// only". `kind` is tolerant of an obvious plural, so this also proves
    /// "rules" (not just "rule") is accepted.
    #[tokio::test]
    async fn lookup_kind_returns_only_the_requested_kind() {
        let srv = server_knowing(&["test-project"]);
        let mut rule = base_remember("widget-rule");
        rule.text = "never ship a widget without a size chart".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));
        let mut report = blank_report("widget-report");
        report.text = "a long report about the widget rollout last quarter".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("widget".to_string()),
                key: None,
                kind: Some("rules".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("widget-rule"), "the rule must be found: {reply}");
        assert!(!reply.contains("widget-report"), "the report must be filtered out by the kind filter: {reply}");
    }

    /// `kind` narrows on top of `scope`, which narrows on top of the ranked
    /// `query` hits - all three must compose rather than only the last one
    /// given taking effect. THE FIXTURE ON PURPOSE puts the Rule in the SAME
    /// scope as the matching Report: `scope` alone would already exclude a
    /// same-scope Rule from a different lane, so proving composition (rather
    /// than just proving scope narrowing works) needs a same-scope, same-query
    /// hit of the wrong kind for `kind` to be the one thing that drops it.
    #[tokio::test]
    async fn lookup_kind_composes_with_scope_and_query() {
        let srv = server_knowing(&["boeken", "eten"]);
        let mut in_scope_report = blank_report("widget-in-boeken");
        in_scope_report.project = Some("boeken".to_string());
        in_scope_report.text = "widget assembly notes filed under boeken".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(in_scope_report)).await.starts_with("stored"));

        let mut other_scope_report = blank_report("widget-in-eten");
        other_scope_report.project = Some("eten".to_string());
        other_scope_report.text = "widget shaped cookie cutter notes filed under eten".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(other_scope_report)).await.starts_with("stored"));

        // Same scope as `in_scope_report` above, on purpose - see this test's
        // own doc comment for why that is the point.
        let mut rule = base_remember("widget-rule-in-boeken");
        rule.project = Some("boeken".to_string());
        rule.text = "never ship a widget without testing it first".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(rule)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: Some("boeken".to_string()),
                query: Some("widget".to_string()),
                key: None,
                kind: Some("report".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("widget-in-boeken"), "the matching report inside the scope must survive: {reply}");
        assert!(!reply.contains("widget-in-eten"), "a report outside the scope must be dropped by scope narrowing: {reply}");
        assert!(
            !reply.contains("widget-rule-in-boeken"),
            "the same-scope rule must be dropped by the kind filter, not by scope narrowing: {reply}"
        );
    }

    /// `Kind::Lookup` is the one kind `serve::lookup::search` always filters
    /// out - asking for it here must be refused, loudly, and point at `key`
    /// (the door that actually answers one), never silently answer "no
    /// matches" as if it had searched and simply found nothing.
    #[tokio::test]
    async fn lookup_kind_of_lookup_itself_is_refused_and_points_at_key() {
        let srv = server();
        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("anything".to_string()),
                key: None,
                kind: Some("lookup".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("kind 'lookup' is never searchable"), "{reply}");
        assert!(reply.contains("'key' argument"), "the refusal must point at the 'key' argument: {reply}");
    }

    /// An unknown `kind` value is a caller mistake, not an empty result - it
    /// must be refused, naming the four kinds that do work, and it must never
    /// fall back to running the search unfiltered.
    #[tokio::test]
    async fn lookup_kind_unknown_value_is_refused_and_names_the_four_that_work() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("findable-1");
        report.text = "this findable item must never be reached because the kind argument is invalid".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("findable".to_string()),
                key: None,
                kind: Some("bogus".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("unknown 'kind' value 'bogus'"), "{reply}");
        assert!(
            reply.contains("rule") && reply.contains("orientation") && reply.contains("report") && reply.contains("chunk"),
            "the four searchable kinds must all be named: {reply}"
        );
        assert!(
            !reply.contains("findable-1"),
            "an invalid kind must search nothing at all, not fall back to an unfiltered search: {reply}"
        );
    }

    /// A thin answer must say "nothing of THIS kind", not read as though the
    /// memory holds nothing at all - the same courtesy an empty scope already
    /// gets from `an_unknown_scope_names_itself_and_points_back_at_the_catalogue`.
    #[tokio::test]
    async fn lookup_no_matches_names_the_kind_that_was_asked_for() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("gizmo".to_string()),
                key: None,
                kind: Some("rule".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("no matches for 'gizmo'"), "{reply}");
        assert!(reply.contains("Rule"), "a thin answer must name the kind that was asked for: {reply}");
    }

    /// Why: a kind-filtered search that finds nothing
    /// reads exactly like an empty memory unless it also says how many hits
    /// of OTHER kinds the very same (unfiltered) ranking found - a bare "no
    /// matches" there is a lie by omission about what the ranking actually
    /// did.
    #[tokio::test]
    async fn lookup_kind_filtered_empty_reply_names_how_many_other_kind_hits_there_were() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs {
                scope: None,
                query: Some("gizmo".to_string()),
                key: None,
                kind: Some("rule".to_string()),
                include_evaluations: None,
            }))
            .await;
        assert!(reply.contains("1 hit(s) of other kind(s)"), "must name how many other-kind hits the ranking found: {reply}");
    }

    /// A literal text match must never carry the "this came from meaning
    /// search" note - that note exists only to explain an ANSWER BUILT
    /// PURELY FROM SEMANTIC EXTRAS, and attaching it to a real text match
    /// would cast doubt on a hit that needs none.
    #[tokio::test]
    async fn lookup_reply_never_carries_the_meaning_only_note_when_a_literal_hit_was_found() {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = "a gizmo has nothing to do with the other word".to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));

        let reply = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("gizmo".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(reply.contains("gizmo-1"), "{reply}");
        assert!(
            !reply.contains("no wording in the store literally matched"),
            "a literal hit must never carry the meaning-only note: {reply}"
        );
    }

    async fn lookup_reply_for(text: &str, query: &str) -> String {
        let srv = server_knowing(&["test-project"]);
        let mut report = blank_report("gizmo-1");
        report.text = text.to_string();
        assert!(srv.remember(Meta::new(), RawArgs::default(), Parameters(report)).await.starts_with("stored"));
        srv.lookup(Parameters(LookupArgs { scope: None, query: Some(query.to_string()), key: None, kind: None, include_evaluations: None }))
            .await
    }

    /// No literal answer: the reply tells the assistant to look in the files too.
    #[tokio::test]
    async fn lookup_without_a_literal_answer_says_to_look_in_the_projects_files() {
        let hint = serve::lookup::LOOK_IN_FILES_HINT;
        // (a) no matches at all
        let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "zzzqqq").await;
        assert!(reply.contains("no matches for 'zzzqqq'"), "{reply}");
        assert!(reply.contains(hint), "{reply}");
        // (c) word stems only
        let reply = lookup_reply_for("Checking happens before the release", "checkings release").await;
        assert!(reply.contains("word stems"), "{reply}");
        assert!(reply.contains(hint), "{reply}");
        assert!(reply.len() < LOOKUP_MAX_CHARS, "the reply keeps its size limit");
        // literal hit: no line
        let reply = lookup_reply_for("a gizmo has nothing to do with the other word", "gizmo").await;
        assert!(reply.contains("gizmo-1"), "{reply}");
        assert!(!reply.contains(hint), "a literal hit must not carry the line: {reply}");
    }

    /// The hint rides on the meaning-only note too, and stays inside the size
    /// limit even when the hits fill the budget.
    #[test]
    fn the_look_in_files_line_fits_in_the_notes_room() {
        assert!(serve::lookup::LOOK_IN_FILES_HINT.len() * 3 < LOOKUP_NOTES_ROOM);
    }

    /// The tool description tells the assistant once that no clear hit is not an answer.
    #[test]
    fn the_lookup_description_says_no_clear_hit_is_not_an_answer() {
        let tools = ThorMcpServer::tool_router().list_all();
        let tool = tools.iter().find(|t| t.name.as_ref() == "lookup").expect("lookup");
        let description = tool.description.as_deref().unwrap_or("");
        assert!(
            description.contains("A lookup with no clear hit is not an answer: check the project's own files, and say 'not found' rather than guess."),
            "{description}"
        );
    }

    fn blank_report(id: &str) -> RememberArgs {
        RememberArgs {
            because: None,
            new_collection_named_by_owner: None,
            legitimate_calls: vec![],
            may_change: vec![],
            accept_refusing: vec![],
            id: id.to_string(),
            kind: "report".to_string(),
            text: "placeholder".to_string(),
            severity: None,
            // A scope by default, for the same reason model's own gate fixture
            // carries one: ground 21 refuses archive material that names no
            // scope, so without this every test here would be exercising that
            // ground instead of the one it is named after. The tests that mean
            // to have no scope clear it explicitly.
            project: Some("test-project".to_string()),
            tags: vec![],
            expires: Some("2027-01-01".to_string()),
            key: None,
            falsifier: None,
            check_kind: None,
            check_path: None,
            check_literal: None,
            check_literals: vec![],
            check_exempt: vec![],
            moments: vec![],
            targets: vec![],
            always: false,
        }
    }

    // ----------------------------------------------------------------- mark

        #[tokio::test]
    async fn mark_is_queryable_immediately_after_the_write() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound, i.e. pinned): a
        // pinned item now refuses `mark` outright (see the pinned-mark tests
        // below), so this needs a trigger-bound item to exercise what this
        // test is actually about.
        let mut args = base_remember("mark-1");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "mark-1");
        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "mark-1".to_string(), noise: false, place: None })).await;
        assert!(reply.contains("marked useful: mark-1"), "{reply}");

        let store = srv.store.lock().unwrap();
        assert!(serve::usefulness::ever_marked_useful(&store).contains("mark-1"));
    }

    // ------------------------------------------------- mark on a pinned item

    /// A PINNED NOTE IS RE-READ, NEVER CALLED NOISE. `serve::decay::
    /// DecayContext::is_stale` ignores every noise mark on an `Always`-bound
    /// item, and a noise mark would be a way to say "unpin this" without the
    /// owner. The refusal names the two honest exits (revise the text, tell the
    /// owner) and says not to unpin it oneself; nothing is written.
    #[tokio::test]
    async fn a_noise_mark_on_a_pinned_item_is_refused_and_writes_nothing() {
        let srv = server();
        // base_remember is Always-bound by default (see the pin/unpin tests above).
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-1"))).await;
        fired_once(&srv, "pinned-mark-1");

        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-1".to_string(), noise: true, place: None }))
            .await;
        assert!(reply.starts_with("pinned:"), "{reply}");
        assert!(reply.contains("pinned-mark-1"), "{reply}");
        assert!(reply.contains("mcp__thor__revise"), "must point at correcting the text: {reply}");
        assert!(reply.contains("tell the owner") && reply.contains("do not unpin it yourself"), "must not suggest an unpin: {reply}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("pinned-mark-1").unwrap();
        assert!(
            events.iter().all(|e| e.kind != thor_core::event_store::EventKind::ItemMarkedNoise),
            "a pinned item must receive no noise event at all: {events:?}"
        );
    }

    /// THE RE-READ ANSWER: a useful mark on a pinned note says it is still right
    /// and still needed at every start. It is recorded, and the note stays pinned.
    #[tokio::test]
    async fn a_useful_mark_on_a_pinned_item_is_recorded_and_leaves_it_pinned() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-3"))).await;
        fired_once(&srv, "pinned-mark-3");

        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-3".to_string(), noise: false, place: None }))
            .await;
        assert!(reply.contains("marked useful: pinned-mark-3"), "{reply}");
        assert!(reply.contains("stays pinned"), "{reply}");
        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("pinned-mark-3").unwrap();
        assert!(events.iter().any(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful), "{events:?}");
        let item = model::store::show(&store, "pinned-mark-3").unwrap();
        assert!(item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)), "a mark never unpins");
    }

    /// THE OTHER HALF: a trigger-bound item is unaffected by the refusal
    /// above - `mark` still writes exactly as it always has.
    #[tokio::test]
    async fn marking_a_trigger_bound_item_still_writes() {
        let srv = server();
        let mut args = base_remember("trigger-mark-1");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "trigger-mark-1");

        let reply = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "trigger-mark-1".to_string(), noise: false, place: None })).await;
        assert!(reply.contains("marked useful: trigger-mark-1"), "{reply}");
    }

    /// THE REPEAT MAP MUST STAY UNTOUCHED by the pinned branch specifically:
    /// a second noise call reaches the SAME pinned refusal again, never
    /// "already judged this session" - proving the first call never wrote into
    /// `mark_history`.
    #[tokio::test]
    async fn refusing_noise_on_a_pinned_item_twice_never_reads_as_a_repeat() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("pinned-mark-2"))).await;
        fired_once(&srv, "pinned-mark-2");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
        assert!(first.starts_with("pinned:"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "pinned-mark-2".to_string(), noise: true, place: None })).await;
        assert!(second.starts_with("pinned:"), "the repeat map must not have recorded the first call: {second}");
        assert!(!second.contains("already judged"), "{second}");
    }

    // ------------------------------------------------------ noise per place

    fn fired_here_at(srv: &ThorMcpServer, id: &str, trigger: &str) {
        let mut store = srv.store.lock().unwrap();
        serve::deliver::record_delivery_with_trigger(
            &mut store,
            NO_SESSION,
            "l",
            "hook",
            "2026-11-20T00:00:00Z",
            &[id.to_string()],
            Some(trigger),
        );
    }

    /// The mark takes the place from where the item last fired in the marking
    /// session, says so, and two such marks silence it at that place only.
    #[tokio::test]
    async fn a_noise_mark_takes_the_place_the_item_last_fired_at_in_this_session() {
        let db = tempfile::tempdir().unwrap();
        let db_path = db.path().join("t.db");
        {
            // Seeded through the owner's own path: filing into a collection
            // nobody has named is refused at the agent door on purpose.
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        let mut args = base_remember("placed-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![
            TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() },
            TargetArg { kind: "path".to_string(), value: "src/quiet.rs".to_string() },
        ];
        let stored = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(!stored.to_lowercase().contains("refus"), "{stored}");
        fired_here_at(&srv, "placed-1", "src/noisy.rs");

        let first = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
            .await;
        assert!(first.contains("marked noise: placed-1 at path:src/noisy.rs"), "{first}");
        assert!(first.contains("one more noise mark for path:src/noisy.rs silences it there"), "{first}");

        // A second SESSION (fresh server, same store) marks it at the same place.
        let second_session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        let second = second_session
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placed-1".to_string(), noise: true, place: None }))
            .await;
        assert!(second.contains("no longer shown for path:src/noisy.rs"), "{second}");

        let store = EventStore::new(&db_path).unwrap();
        let decay = serve::decay::DecayContext::load(&store);
        let item = model::store::show(&store, "placed-1").unwrap();
        let touching = |path: &str| {
            let mut input = serve::input::ServeInput::default();
            input.add_file(path);
            input
        };
        assert!(decay.is_stale_at(&item, &touching("src/noisy.rs")), "silenced at the place it was marked at");
        assert!(!decay.is_stale_at(&item, &touching("src/quiet.rs")), "still served at its other place");
        assert!(!decay.is_stale(&item));
    }

    /// An item that fired nowhere this session records no place: the mark counts
    /// for everywhere, exactly as before, and the reply says how to name one.
    #[tokio::test]
    async fn a_noise_mark_with_no_place_to_name_counts_for_everywhere() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("placeless-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "placeless-1"); // fired in session "s", not this one
        let reply = srv
            .mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "placeless-1".to_string(), noise: true, place: None }))
            .await;
        assert!(reply.contains("marked noise: placeless-1 (no place of its own"), "{reply}");
        assert!(reply.contains("place:"), "{reply}");
    }

    /// A place the marker names must be one of the item's own; a stranger is refused.
    #[tokio::test]
    async fn a_named_place_must_be_one_of_the_items_own() {
        let srv = server_knowing(&["some-project"]);
        let mut args = base_remember("named-1");
        args.always = false;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "named-1");
        let refused = srv
            .mark(
                Meta::new(),
                RawArgs::default(),
                Parameters(MarkArgs { id: "named-1".to_string(), noise: true, place: Some("src/elsewhere.rs".to_string()) }),
            )
            .await;
        assert!(refused.contains("not one of the places") && refused.contains("path:src/noisy.rs"), "{refused}");
        let ok = srv
            .mark(
                Meta::new(),
                RawArgs::default(),
                Parameters(MarkArgs { id: "named-1".to_string(), noise: false, place: Some("src\\noisy.rs".to_string()) }),
            )
            .await;
        assert!(ok.contains("marked useful: named-1 at path:src/noisy.rs"), "{ok}");
    }

    /// The noise side, end to end through the tool: two judgements take an
    /// item off the injection surfaces while leaving it in lookup. This is the
    /// only signal that retires anything - see `serve::decay` for the day a
    /// serving count was measured to be the wrong one.
    ///
    /// TWO SEPARATE SERVER INSTANCES ON PURPOSE, sharing one on-disk store -
    /// standing in for two different Claude Code sessions, which is the real
    /// shape a decaying item's history takes (`serve::decay`'s own doc
    /// comment: the owner's 182 real noise judgements accumulated across many
    /// sessions, not one). Reusing the SAME instance for both marks would
    /// test the wrong thing now: one session giving the identical verdict
    /// twice is exactly the accident `mark`'s own per-process dedup exists to
    /// catch (see `a_repeated_identical_verdict_this_session_writes_nothing_
    /// and_says_so` above), and would no longer write a second event at all.
    #[tokio::test]
    async fn two_noise_judgements_retire_an_item_but_leave_it_findable() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("decay.db");
        {
            // Seeded through the owner's own path, same as `server_knowing`:
            // filing into a collection nobody has named is refused at the
            // agent door on purpose, so the fixture opens it directly.
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
        // A TARGET-bound rule on purpose: an Always-bound one is exempt from
        // decay by design (a pin is the owner's own standing choice), so
        // using the pinned fixture here would assert against the exemption
        // rather than against the noise signal.
        let mut args = base_remember("noisy-1");
        args.always = false;
        args.project = Some("some-project".to_string()); // see the note in the pin test
        args.targets = vec![TargetArg { kind: "path".to_string(), value: "src/noisy.rs".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "noisy-1");
        for _ in 0..serve::decay::NOISE_MARKS_BEFORE_STALE {
            // A fresh server per verdict: a different SESSION judging the
            // same item once, never the same session asked twice.
            let session = ThorMcpServer::new(EventStore::new(&db_path).unwrap());
            let reply = session.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "noisy-1".to_string(), noise: true, place: None })).await;
            assert!(reply.contains("marked noise"), "{reply}");
        }
        {
            let store = EventStore::new(&db_path).unwrap();
            let decay = serve::decay::DecayContext::load(&store);
            let item = model::store::show(&store, "noisy-1").unwrap();
            assert!(
                decay.is_stale(&item),
                "two judgements from different sessions must retire it from the injection surfaces"
            );
        }
        let found = srv
            .lookup(Parameters(LookupArgs { scope: None, query: Some("noisy-1".to_string()), key: None, kind: None, include_evaluations: None }))
            .await;
        assert!(found.contains("noisy-1"), "and it must stay findable via lookup: {found}");
    }

    /// Why: Measured: a verdict replayed from a stale
    /// debt list repeated an identical noise verdict already given earlier in
    /// the same session, and the item was retired by an accident of
    /// bookkeeping - two noise marks with no mark of usefulness between them
    /// retire an item from every injection surface, and the first one had
    /// already fired. The store cannot see this itself: every write through
    /// this in-process server carries no session hint, so the session id "mcp", so only
    /// the process asking a second time can know it already asked once.
    #[tokio::test]
    async fn a_repeated_identical_verdict_this_session_writes_nothing_and_says_so() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        let mut args = base_remember("repeat-noise");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "repeat-noise");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");
        // No `_meta` here, so the writer's own check already knows this call is a side door.
        assert!(first.contains("will NOT count") && first.contains("no toolUseId") && first.contains("mark tool yourself"), "{first}");
        assert!(!first.contains("is the one that counts"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "repeat-noise".to_string(), noise: true, place: None })).await;
        assert!(second.contains("already judged noise this session"), "{second}");
        assert!(second.contains("event seq"), "the earlier verdict's own seq must be named: {second}");
        assert!(second.contains("not counted again"), "{second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("repeat-noise").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 1, "the repeat must not have written a second noise event");
    }

    /// A revise that changes what a rule says sets this session's earlier
    /// verdict on it aside: the revise reply says so, and the verdict can be
    /// given again.
    #[tokio::test]
    async fn a_revise_after_a_mark_says_the_verdict_is_set_aside_and_a_new_mark_is_accepted() {
        let srv = server();
        let mut args = base_remember("revised-after-mark");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "revised-after-mark-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "revised-after-mark");
        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
        assert!(first.contains("marked useful"), "{first}");

        let revised = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
                id: "revised-after-mark".to_string(),
                append: Some(" and a little more".to_string()),
                ..Default::default()
            }))
            .await;
        assert!(revised.starts_with("revised"), "{revised}");
        assert!(revised.contains("set aside") && revised.contains("give it again with mark"), "{revised}");

        let again = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "revised-after-mark".to_string(), noise: false, place: None })).await;
        assert!(again.contains("marked useful") && again.contains("SET ASIDE"), "{again}");
        assert!(!again.contains("not counted again"), "{again}");
    }

    /// The reply to a verdict only promises what is true: a side door is told
    /// it will not count; a call seen or not yet on disk is told the end-of-turn
    /// check still has to confirm it.
    #[test]
    fn the_mark_reply_promises_only_what_the_writers_own_check_shows() {
        let att = |inflight: &str, why: Option<&str>| model::store::Att {
            tool_use_id: None,
            args_sha256: String::new(),
            session_hint: None,
            inflight: Some(inflight.to_string()),
            side_door: why.map(str::to_string),
            unpin: None,
        };
        let door = verdict_standing(&att(model::store::INFLIGHT_SIDE_DOOR, Some("two different calls under one id")));
        assert!(door.contains("will NOT count") && door.contains("two different calls under one id"), "{door}");
        assert!(door.contains("THOR mark tool yourself"), "{door}");
        for inflight in [model::store::INFLIGHT_SEEN, model::store::INFLIGHT_UNSEEN] {
            let open = verdict_standing(&att(inflight, None));
            assert!(open.contains("end-of-turn check still has to confirm") && !open.contains("NOT"), "{open}");
        }
    }

    /// A verdict the Stop set aside counts for nothing, so giving it again is
    /// not a repeat: it is written again and the reply says why.
    #[tokio::test]
    async fn a_verdict_that_was_set_aside_can_be_given_again_and_the_reply_says_why() {
        let srv = server();
        let mut args = base_remember("set-aside-noise");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "set-aside-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "set-aside-noise");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");
        let seq: i64 = first.rsplit("event seq ").next().unwrap().trim_end_matches(')').parse().unwrap();

        {
            let mut store = srv.store.lock().unwrap();
            // A fixture event written raw: a test holds no THOR actor token.
            let body = serde_json::json!({
                "event_seq": seq,
                "attested": false,
                "session": "mcp",
                "agent_id": null,
                "why": "not an attested THOR call: two different calls under one id",
            })
            .to_string();
            store
                .append_event(
                    "mcp",
                    "mcp",
                    model::store::ATTESTER_ACTOR,
                    thor_core::event_store::EventKind::GateStoodAside,
                    "set-aside-noise",
                    None,
                    &body,
                )
                .unwrap();
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(second.contains("marked noise"), "a set-aside verdict is givable again: {second}");
        assert!(second.contains("SET ASIDE") && second.contains("two different calls under one id"), "{second}");
        assert!(!second.contains("not counted again"), "{second}");

        let third = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "set-aside-noise".to_string(), noise: true, place: None })).await;
        assert!(third.contains("not counted again"), "the fresh verdict is a normal one again: {third}");
    }

    /// Why: (Printer-stuff eval 1):
    /// six items judged earlier in a long session fired 40+ more times,
    /// doctor listed them as owed again, the second `mark` was refused, and
    /// the project's debt stayed at 10 with no way to pay it down in that
    /// same session. `serve::usefulness::JUDGEMENT_DEBT_AFTER` (40) sessions
    /// served the item since the earlier verdict's own event seq (once per
    /// session) is enough to write the verdict again, with a reply
    /// that says why.
    #[tokio::test]
    async fn a_repeated_identical_verdict_is_written_again_once_it_fired_enough_more_times() {
        let srv = server();
        let mut args = base_remember("owed-again");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "owed-again-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "owed-again");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");

        {
            let mut store = srv.store.lock().unwrap();
            for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
                serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["owed-again".to_string()]);
            }
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "owed-again".to_string(), noise: true, place: None })).await;
        assert!(
            second.starts_with("judged noise again: it fired"),
            "must open with the owed-again note, before the normal reply text: {second}"
        );
        assert!(
            second.contains(&format!("it fired in {} more sessions since this session's earlier verdict", serve::usefulness::JUDGEMENT_DEBT_AFTER)),
            "{second}"
        );
        assert!(second.contains("event seq"), "must name the earlier verdict's own seq: {second}");
        assert!(second.contains("marked noise"), "the normal reply text must still follow: {second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("owed-again").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 2, "owed again means written again: a second noise event must land");
    }

    /// THE BOUNDARY: one firing short of `JUDGEMENT_DEBT_AFTER` still refuses
    /// exactly as before - "40 more times" has to mean AT LEAST 40, not
    /// merely more than zero.
    #[tokio::test]
    async fn a_repeated_identical_verdict_one_short_of_the_threshold_still_refuses() {
        let srv = server();
        let mut args = base_remember("not-owed-again");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "not-owed-again-command".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "not-owed-again");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
        assert!(first.contains("marked noise"), "{first}");

        {
            let mut store = srv.store.lock().unwrap();
            for i in 0..(serve::usefulness::JUDGEMENT_DEBT_AFTER - 1) {
                serve::deliver::record_delivery(&mut store, &format!("s{i}"), "l", "hook", "2026-09-17T00:00:00Z", &["not-owed-again".to_string()]);
            }
        }

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "not-owed-again".to_string(), noise: true, place: None })).await;
        assert!(second.contains("already judged noise this session"), "{second}");
        assert!(second.contains("not counted again"), "{second}");
        assert!(!second.starts_with("judged noise again"), "one short of the threshold is not owed again: {second}");

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("not-owed-again").unwrap();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!(noise_events, 1, "one short of the threshold must not write a second noise event");
    }

    /// The other half: a DIFFERENT verdict this session is written exactly as
    /// it always was, and the reply names the one it supersedes so a reader
    /// is never left wondering which of two judgements this session actually
    /// made stands in history.
    #[tokio::test]
    async fn a_different_verdict_this_session_is_written_and_names_the_earlier_one() {
        let srv = server();
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        let mut args = base_remember("change-of-mind");
        args.always = false;
        args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
        srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        fired_once(&srv, "change-of-mind");

        let first = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: false, place: None })).await;
        assert!(first.contains("marked useful"), "{first}");

        let second = srv.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "change-of-mind".to_string(), noise: true, place: None })).await;
        assert!(second.contains("marked noise"), "a different verdict must still be written: {second}");
        assert!(second.contains("this session's earlier useful"), "{second}");
        assert!(second.contains("event seq"), "{second}");
        assert!(
            second.contains("the later verdict is the one that stands"),
            "{second}"
        );

        let store = srv.store.lock().unwrap();
        let events = store.get_events_by_entity("change-of-mind").unwrap();
        let useful_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedUseful).count();
        let noise_events =
            events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::ItemMarkedNoise).count();
        assert_eq!((useful_events, noise_events), (1, 1), "both verdicts must be in history, neither swallowed");
    }

    /// The map is per PROCESS, never persisted and never shared - a fresh
    /// `ThorMcpServer` (standing in for a fresh Claude Code session, which is
    /// what a real process boundary here actually is) has no memory of a
    /// verdict a different instance wrote, even for the identical id, and
    /// writes again exactly as a genuinely first judgement would.
    #[tokio::test]
    async fn a_fresh_server_instance_has_no_memory_of_another_ones_verdicts() {
        // NOT `base_remember`'s own default (Always-bound): see the pinned-
        // mark tests below for why a pinned item no longer belongs in a
        // fixture that means to exercise a real write.
        fn trigger_bound(id: &str) -> RememberArgs {
            let mut args = base_remember(id);
            args.always = false;
            args.targets = vec![TargetArg { kind: "command".to_string(), value: "force-push".to_string() }];
            args
        }

        let srv1 = server();
        srv1.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
        fired_once(&srv1, "fresh-process-1");
        let on_first = srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(on_first.contains("marked useful"), "{on_first}");
        let repeat_same_instance =
            srv1.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(repeat_same_instance.contains("already judged"), "{repeat_same_instance}");

        let srv2 = server();
        srv2.remember(Meta::new(), RawArgs::default(), Parameters(trigger_bound("fresh-process-1"))).await;
        fired_once(&srv2, "fresh-process-1");
        let on_fresh_instance =
            srv2.mark(Meta::new(), RawArgs::default(), Parameters(MarkArgs { id: "fresh-process-1".to_string(), noise: false, place: None })).await;
        assert!(
            on_fresh_instance.contains("marked useful"),
            "a fresh process must write again, not remember another instance's verdict: {on_fresh_instance}"
        );
        assert!(!on_fresh_instance.contains("already judged"), "{on_fresh_instance}");
    }

    // --------------------------------------------------------------- status

    #[tokio::test]
    async fn status_counts_every_kind_including_zero() {
        let srv = server();
        srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("status-1"))).await;
        let reply = srv.status().await;
        assert!(reply.contains("Rule: 1"), "{reply}");
        assert!(reply.contains("Report: 0"), "a kind with nothing declared must still show 0: {reply}");
        assert!(reply.contains("fireable total (Rule + Orientation): 1"), "{reply}");
        assert!(reply.contains("declared, never fired: 1"), "{reply}");
    }

    /// Why: a pasted `status` reply carried no build
    /// number at all, so a bug report could not say which THOR was running
    /// except by build log or git tag. Fails if the version line is
    /// reverted: the reply would then start directly with the first kind's
    /// count line instead of naming a build at all.
    #[tokio::test]
    async fn status_reply_starts_with_the_thor_version_line() {
        let srv = server();
        let reply = srv.status().await;
        assert!(
            reply.starts_with(&format!("THOR {}\n", env!("CARGO_PKG_VERSION"))),
            "expected the version line first, got: {reply}"
        );
    }

    // ------------------------------------------------------- input validation

    #[tokio::test]
    async fn an_unknown_kind_is_refused_by_name_not_a_panic() {
        let srv = server();
        let mut args = base_remember("bad-kind-1");
        args.kind = "bogus".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("bogus"), "{reply}");
        assert!(reply.contains("rule"), "expects the valid list to be named: {reply}");
    }

    // ---- Replica capture and replay -------------------------------------
    //
    // The half of the round trip that lives in this crate: a write arriving
    // at a replica is captured instead of applied, and the authority replays
    // that capture into its own log. The HTTP hop between the two halves is
    // proven separately in ops::transport.

    fn replica(inbox: &std::path::Path) -> ThorMcpServer {
        ThorMcpServer::new(EventStore::in_memory().unwrap()).with_capture_inbox(inbox.to_path_buf())
    }

    /// Why: a replica appending a remembered fact to its
    /// own log. Its chain would stop being a prefix of the authority's, and
    /// the very next shipment would be refused as a fork - with no way back
    /// except rebuilding the replica from scratch.
    #[tokio::test]
    async fn a_write_at_a_replica_is_queued_and_never_touches_its_own_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let srv = replica(&path);

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(base_remember("from-the-road"))).await;
        assert!(reply.starts_with("queued for the main machine"), "{reply}");

        let stored = srv.get(Parameters(GetArgs { id: "from-the-road".to_string(), fired: None })).await;
        assert!(
            !stored.contains("\"id\""),
            "the replica must NOT hold the item - it was queued, not written: {stored}"
        );

        let queued = inbox::read_all(&path).unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].tool, "remember");
        assert_eq!(queued[0].args["id"], "from-the-road");
    }

    /// The round trip that matters: what the replica captured becomes a real
    /// item at the authority, identical to one written there directly.
    #[tokio::test]
    async fn a_captured_write_replays_into_the_authority_as_a_normal_item() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        replica(&path).remember(Meta::new(), RawArgs::default(), Parameters(base_remember("captured-then-real"))).await;

        let authority = server();
        let op = &inbox::read_all(&path).unwrap()[0];
        match authority.apply_captured(op).await {
            CapturedOutcome::Applied(text) => assert!(text.contains("stored 'captured-then-real'"), "{text}"),
            CapturedOutcome::NotApplied(text) => panic!("a valid capture must apply: {text}"),
        }

        let get_reply = authority.get(Parameters(GetArgs { id: "captured-then-real".to_string(), fired: None })).await;
        let item: Item = serde_json::from_str(&get_reply).expect(&get_reply);
        assert_eq!(item.id, "captured-then-real");
        assert_eq!(item.kind, ItemKind::Rule);
    }

    /// Why: the gate being skipped on the way in through
    /// the back door. (F13) a replica judges every ground it can
    /// on the spot - so the rule with no falsifier is refused right there and
    /// never queued - and a capture that still arrives with a problem (from
    /// an older replica) is refused at the drain with its reason kept.
    #[tokio::test]
    async fn a_capture_the_gate_refuses_is_reported_with_its_reason_not_swallowed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let mut bad = base_remember("no-falsifier-here");
        bad.falsifier = None;
        let on_the_spot = replica(&path).remember(Meta::new(), RawArgs::default(), Parameters(bad)).await;
        assert!(on_the_spot.starts_with("REFUSED") && on_the_spot.contains("falsifier"), "{on_the_spot}");
        assert!(!path.exists(), "a write refused on the spot is never queued");

        let mut bad = base_remember("no-falsifier-here");
        bad.falsifier = None;
        let op = InboxOp::new("remember", serde_json::to_value(&bad).unwrap());
        let authority = server();
        match authority.apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("the gate must refuse a rule with no falsifier: {t}"),
            CapturedOutcome::NotApplied(text) => {
                assert!(text.to_lowercase().contains("falsifier"), "the refusal must name what was wrong: {text}");
            }
        }
    }
    /// A capture from a newer replica must not be silently dropped, and must
    /// not look like it applied either.
    #[tokio::test]
    async fn a_tool_this_build_does_not_know_is_reported_not_ignored() {
        let op = InboxOp::new("teleport", serde_json::json!({ "id": "x" }));
        match server().apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("an unknown tool must never count as applied: {t}"),
            CapturedOutcome::NotApplied(text) => assert!(text.contains("teleport"), "{text}"),
        }
    }

    // ---- The neighbourhood toll, through the door the agent uses ---------
    //
    // `model::store` has nine tests for the toll itself. What none of those
    // can reach is the WIRING: a root resolved at startup, carried on the
    // server, handed to `declare_in` on every remember. That chain is
    // exactly where this project has been bitten before - a mechanism that
    // works perfectly while nothing calls it - so it gets its own test at
    // the surface an agent actually touches.

    fn anchored_args(id: &str) -> RememberArgs {
        let mut a = base_remember(id);
        a.kind = "orientation".to_string();
        a.severity = None;
        a.always = false;
        a.targets = vec![TargetArg { kind: "path".to_string(), value: "noted.md".to_string() }];
        a.text = format!("something worth knowing about {id}");
        a
    }

    /// Why: the toll existing in the model crate and
    /// never once firing for the agent, because the root never made it from
    /// the process to the write. Silent, and indistinguishable from a store
    /// that simply has no rot in it. The stale fact is written straight into
    /// the log (the trial refuses a false check at the write).
    #[tokio::test]
    async fn the_toll_reaches_the_agents_own_remember() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("noted.md"), "rewritten, and it says nothing of the sort\n").unwrap();
        let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_root(dir.path().to_path_buf());
        seed_raw(&srv, &stale_neighbour("goes-stale"));

        // Now anything else on that same target is refused, by name.
        let refusal = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
        assert!(refusal.starts_with("REFUSED"), "the toll must fire through this door: {refusal}");
        assert!(refusal.contains("goes-stale"), "and name what to settle: {refusal}");

        let missing = srv.get(Parameters(GetArgs { id: "the-next-one".to_string(), fired: None })).await;
        assert!(!missing.contains("\"id\""), "nothing may be written when the toll refuses: {missing}");
    }

    /// A fact on noted.md whose own proof comes out false in a root where
    /// noted.md was rewritten.
    fn stale_neighbour(id: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Orientation,
            text: format!("something worth knowing about {id}: it says 'the old name'"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "noted.md".to_string() }],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a force-push to main lands clean, nobody reverts it".to_string()),
            check: Some(Check::Contains { path: "noted.md".to_string(), literal: "the old name".to_string() }),
        }
    }
    /// The same call from a server that was never told where the code is
    /// must go straight through. Every session outside a checkout depends on
    /// that, and a toll firing there would make this memory unwritable from
    /// anywhere but one directory. The stale neighbour is written straight
    /// into the log: a check that is false is never written
    /// through remember at all.
    #[tokio::test]
    async fn a_server_with_no_root_never_tolls_the_agent() {
        let srv = server();
        seed_raw(&srv, &stale_neighbour("goes-stale"));
        let second = srv.remember(Meta::new(), RawArgs::default(), Parameters(anchored_args("the-next-one"))).await;
        assert!(second.starts_with("stored "), "with no root there is nothing to check: {second}");
    }
    /// Why: a connector that comes up healthy, logs
    /// nothing, and answers every real request with 403 because its Host
    /// allow-list defaults to loopback. Deployed to a NAS and
    /// found only by calling it from another machine - which is exactly the
    /// class of failure this project keeps saying it will not ship.
    #[test]
    fn a_remote_bind_without_an_allowed_host_refuses_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        thor_core::event_store::EventStore::new(&db).unwrap();
        let err = run_http(&db, "0.0.0.0:5557", None, Some(dir.path().join("inbox.jsonl")), vec![])
            .expect_err("a bind beyond loopback with no allowed host must not start");
        let msg = err.to_string();
        assert!(msg.contains("403"), "the message must name what would go wrong: {msg}");
        assert!(msg.contains("--allowed-host"), "and how to fix it: {msg}");
    }

    #[test]
    fn loopback_binds_are_recognised_and_anything_else_is_remote() {
        for local in ["127.0.0.1:5557", "localhost:5557", "[::1]:5557", "127.0.0.1"] {
            assert!(is_loopback_bind(local), "{local} is local");
        }
        for remote in ["0.0.0.0:5557", "10.0.0.50:5557", "nas:5557"] {
            assert!(!is_loopback_bind(remote), "{remote} reaches beyond this machine");
        }
    }

    /// Why: pointing the drain at a replica by mistake.
    /// Replaying there would re-queue every capture into the file it came
    /// from, forever, while reporting progress.
    #[tokio::test]
    async fn replaying_into_a_replica_is_refused_rather_than_re_queued() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inbox.jsonl");
        let srv = replica(&path);
        let op = InboxOp::new("remember", serde_json::json!({ "id": "x", "kind": "rule", "text": "t" }));
        match srv.apply_captured(&op).await {
            CapturedOutcome::Applied(t) => panic!("a replica must not replay: {t}"),
            CapturedOutcome::NotApplied(text) => assert!(text.contains("divert mode"), "{text}"),
        }
        assert!(!path.exists(), "the refused replay must not have queued anything");
    }

    // ----------------------------------------------------- tool annotations

    /// Why: on the public directory's
    /// scoring of this server: every one of the sixteen tools scored "No
    /// annotations are provided, so the description carries the full
    /// transparency burden" - none had a title, readOnlyHint, destructiveHint,
    /// idempotentHint or openWorldHint at all. Clients use readOnlyHint in
    /// particular to treat a read-only tool more lightly, so this reads
    /// through `ToolRouter::list_all` - the exact call `#[tool_handler]`'s
    /// generated `list_tools` makes (`tools: #router.list_all()`, see
    /// rmcp-macros' `tool_handler.rs`) - never a text scrape of this file, so
    /// a tool whose `#[tool(...)]` attribute forgets `annotations(...)` fails
    /// HERE, on the same path a real `tools/list` answers from.
    ///
    /// Table-driven on purpose: a seventeenth tool added without a row here
    /// fails on the length check below before its missing annotations could
    /// even be read, and a row naming a tool the router does not have fails
    /// just as loudly the other way.
    #[test]
    fn every_tool_carries_its_five_annotation_hints_and_a_title() {
        // name, read_only_hint, destructive_hint, idempotent_hint, open_world_hint
        const EXPECTED: &[(&str, bool, bool, bool, bool)] = &[
            ("get", true, false, true, false),
            ("history", true, false, true, false),
            ("lookup", true, false, true, false),
            ("status", true, false, true, false),
            ("search_code", true, false, true, false),
            ("where_used", true, false, true, false),
            ("outline", true, false, true, false),
            ("library", true, false, true, false),
            ("remember", false, false, false, false),
            ("revise", false, false, false, false),
            ("retract", false, true, true, false),
            ("resolve", false, true, true, false),
            ("pin", false, false, true, false),
            ("unpin", false, false, true, false),
            ("mark", false, false, false, false),
            ("shelve", false, false, false, false),
        ];

        let tools = ThorMcpServer::tool_router().list_all();
        assert_eq!(
            tools.len(),
            EXPECTED.len(),
            "the router lists {} tools but this table expects {} - a tool added or removed without \
             updating this table is exactly the drift this test exists to catch",
            tools.len(),
            EXPECTED.len()
        );

        for &(name, read_only, destructive, idempotent, open_world) in EXPECTED {
            let tool = tools
                .iter()
                .find(|t| t.name.as_ref() == name)
                .unwrap_or_else(|| panic!("'{name}' is in this table but the router does not list it"));
            let annotations = tool.annotations.as_ref().unwrap_or_else(|| {
                panic!("'{name}' has no annotations at all - every tool needs a title and all five hints")
            });
            assert!(
                matches!(annotations.title.as_deref(), Some(t) if !t.trim().is_empty()),
                "'{name}' must carry a non-empty human title"
            );
            assert_eq!(annotations.read_only_hint, Some(read_only), "'{name}' readOnlyHint");
            assert_eq!(annotations.destructive_hint, Some(destructive), "'{name}' destructiveHint");
            assert_eq!(annotations.idempotent_hint, Some(idempotent), "'{name}' idempotentHint");
            assert_eq!(annotations.open_world_hint, Some(open_world), "'{name}' openWorldHint");
        }
    }

    // ------------------------------------------------------- server identity

    /// Why: `ServerInfo::new` alone falls back to rmcp's
    /// own `Implementation::from_build_env`, which names the SDK build
    /// (verified against rmcp 1.8.0's own source), never a way to tell which
    /// THOR build answered. Fails if `get_info`'s `.with_server_info(...)`
    /// call is reverted: the name would read back "rmcp" (from
    /// `CARGO_CRATE_NAME`) and the version rmcp's own crate version, neither
    /// of which is "thor" or this crate's own `CARGO_PKG_VERSION`.
    #[test]
    fn server_info_names_thor_and_this_crates_own_version() {
        let srv = server();
        let info = srv.get_info();
        assert_eq!(info.server_info.name, "thor");
        assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
    }

    // ------------------------------------- the real-call note at the write gate

    /// A Bash call of the record of real calls (`serve::corpus`), `days_ago`
    /// days back, in a folder of the fixture.
    fn real_bash_call(id: &str, command: &str, days_ago: i64, cwd: &std::path::Path) -> serve::corpus::CallRow {
        serve::corpus::CallRow {
            k: "c".into(),
            id: id.into(),
            t: serve::time::now_unix() - days_ago * 86_400,
            s: "sess0001".into(),
            a: false,
            tool: "Bash".into(),
            cwd: cwd.to_string_lossy().to_string(),
            p: None,
            d: None,
            input: serde_json::json!({"command": command}),
            r: vec![],
            oth: false,
            ok: Some(true),
            h: true,
            cut: false,
            b: String::new(),
        }
    }

    fn a_forbid_acme_wipe_rule(id: &str) -> RememberArgs {
        RememberArgs {
            id: id.to_string(),
            kind: "rule".to_string(),
            text: "Never run acme-tool with --wipe: it erases the demo volume.".to_string(),
            severity: Some("costly".to_string()),
            tags: vec![],
            falsifier: Some("an acme-tool wipe of the demo volume turns out to be harmless".to_string()),
            check_kind: Some("forbidden".to_string()),
            check_literals: vec!["--wipe".to_string()],
            check_exempt: vec![],
            targets: vec![TargetArg { kind: "command".to_string(), value: "acme-tool".to_string() }],
            always: false,
            ..base_remember(id)
        }
    }

    /// The owner's standard: a rule is tried against what really
    /// happened. At write time the reply says how many real calls of the last
    /// 30 days the new rule would have refused, with up to three, and never
    /// refuses for it.
    #[tokio::test]
    async fn a_remember_of_a_rule_that_can_refuse_says_how_many_real_calls_it_would_have_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let srv = ThorMcpServer::new(EventStore::new(&db).unwrap());
        let rows = [
            real_bash_call("toolu_1", "acme-tool --wipe cache", 3, dir.path()),
            real_bash_call("toolu_2", "acme-tool --wipe all", 2, dir.path()),
            real_bash_call("toolu_3", "acme-tool list", 2, dir.path()),
            real_bash_call("toolu_4", "ls", 1, dir.path()),
        ];
        let text: String = rows.iter().map(|r| format!("{}\n", serde_json::to_string(r).unwrap())).collect();
        std::fs::write(serve::corpus::calls_path(&db), text).unwrap();

        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
        assert!(reply.starts_with("stored "), "informing never refuses: {reply}");
        assert!(
            reply.contains("note: real calls: this rule would refuse 2 of 4 real calls in the last 30 days (2 of them ran fine when they were made)"),
            "{reply}"
        );
        assert_eq!(reply.matches("\n    e.g. ").count(), 2, "{reply}");
        assert!(reply.contains("acme-tool --wipe cache") && reply.contains("acme-tool --wipe all"), "{reply}");

        // A fact that is not a rule with a check says nothing of the kind.
        let plain = srv.remember(Meta::new(), RawArgs::default(), Parameters(remembered_on_command("plain-note", "acme-tool"))).await;
        assert!(plain.starts_with("stored ") && !plain.contains("real calls:"), "{plain}");
    }

    #[tokio::test]
    async fn a_store_with_no_record_of_real_calls_gets_no_note_and_is_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        let srv = ThorMcpServer::new(EventStore::new(&dir.path().join("thor.db")).unwrap());
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(a_forbid_acme_wipe_rule("acme-wipe-ban"))).await;
        assert!(reply.starts_with("stored ") && !reply.contains("real calls:"), "{reply}");
    }

    // ------------------------------------------------ the owner's rule for unpinning

    const STALE_BECAUSE: &str = "proven out of date: the thing it describes was removed and nothing replaces it";

    /// A file-backed server (so a hook record can be read back), the memory
    /// knowing 'some-project', its root a throwaway folder.
    fn unpin_fixture() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("t.db");
        {
            let mut store = EventStore::new(&db_path).unwrap();
            let seed = model::item::Item {
                id: "seed-some-project".to_string(),
                kind: Kind::Report,
                text: "the owner named the collection 'some-project'".to_string(),
                bindings: Vec::new(),
                severity: None,
                project: Some("some-project".to_string()),
                tags: Vec::new(),
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "owner", &seed).unwrap();
        }
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_root(dir.path().to_path_buf());
        (dir, db_path, srv)
    }

    #[tokio::test]
    async fn remember_of_a_report_with_a_decision_still_writes_and_replies_with_the_proposal() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = blank_report("mobile-vikings-notes");
        args.project = Some("some-project".to_string());
        args.text = "Mobile Vikings sends one invoice a month. From now on the invoice is paid by hand.".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored 'mobile-vikings-notes'"), "{reply}");
        assert!(reply.contains("[THOR] This Report holds 1 sentence(s)"), "{reply}");
        assert!(reply.contains("From now on the invoice is paid by hand."), "{reply}");
        assert!(reply.contains("project:\"some-project\""), "{reply}");
        assert!(model::store::show(&srv.store.lock().unwrap(), "mobile-vikings-notes").is_ok());
    }

    #[tokio::test]
    async fn remember_of_a_rule_gets_no_proposal() {
        let (_dir, _db, srv) = unpin_fixture();
        let mut args = base_remember("pay-by-hand");
        args.text = "From now on never force-push to main".to_string();
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored 'pay-by-hand'"), "{reply}");
        assert!(!reply.contains("[THOR] This Report"), "{reply}");
    }

    /// A serving dated `at`, so the writes after it are dated the same.
    fn dated_serving(srv: &ThorMcpServer, at: &str) {
        let body = format!("{{\"served_at\":\"{at}\"}}");
        srv.store.lock().unwrap().append_event("s", "l", "hook", thor_core::event_store::EventKind::ItemServed, "some-other-note", None, &body).unwrap();
    }

    /// A pinned note with a target binding left over, written on `date`.
    async fn pinned_note(srv: &ThorMcpServer, id: &str, date: &str) {
        dated_serving(srv, date);
        let mut args = base_remember(id);
        // Two notes of one memory must not read as copies of each other.
        args.text = match id {
            "gate-new" => "Quote the invoice number in every payment reminder you draft.".to_string(),
            "gate-old" => "Printer firmware updates wait until the weekend, never mid-job.".to_string(),
            "gate-old2" => "Tomato seedlings go outside only after the last frost.".to_string(),
            "ask-a" => "Release notes list the user-visible changes, newest first.".to_string(),
            "ask-b" => "Backups of the photo library run over the wired network only.".to_string(),
            "fold-a" => "Sunday dinners start at six, with the long table set for eight.".to_string(),
            "fold-b" => "The ferry to the island leaves at nine and returns before dusk.".to_string(),
            "fold-c" => "Winter tyres go on in November and come off again at Easter.".to_string(),
            "fold-bb" => "The mountain hut books out three months ahead in summer.".to_string(),
            "mistake" => "Compost goes behind the shed, never next to the vegetable beds.".to_string(),
            "keep-pin" => "Receipts for the accountant are scanned on the first of each month.".to_string(),
            _ => "never force-push to main".to_string(),
        };
        args.severity = None;
        args.tags = vec![];
        args.always = true;
        args.project = Some("some-project".to_string());
        args.targets = vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.starts_with("stored"), "{reply}");
    }

    /// A pinned note created and then REVISED just now: in use by the rule's third test
    /// (a creation alone is no maintenance).
    async fn pinned_note_revised_now(srv: &ThorMcpServer, id: &str) {
        pinned_note(srv, id, &serve::time::now_iso8601()).await;
        let reply = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), append: Some("Mind it.".to_string()), ..Default::default() }))
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
    }

    async fn try_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
        srv.unpin(Meta::new(), RawArgs::default(), Parameters(UnpinArgs { id: id.to_string(), because: because.map(str::to_string) })).await
    }

    fn still_pinned(srv: &ThorMcpServer, id: &str) -> bool {
        model::store::show(&srv.store.lock().unwrap(), id).unwrap().bindings.contains(&Binding::Always)
    }

    #[tokio::test]
    async fn an_unpin_without_a_reason_is_refused_and_writes_nothing() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-none", "2026-01-01T00:00:00Z").await;
        for because in [None, Some("too short")] {
            let reply = try_unpin(&srv, "up-none", because).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs `because`") && reply.contains("20"), "{reply}");
        }
        assert!(still_pinned(&srv, "up-none"));
    }

    /// (c) revised in the last 30 days: someone just maintained it.
    #[tokio::test]
    async fn an_unpin_of_a_note_revised_in_the_last_thirty_days_is_refused() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "up-new").await;
        let reply = try_unpin(&srv, "up-new", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
        assert!(reply.contains("standing choice") && reply.contains("mcp__thor__revise") && reply.contains("whole message"), "{reply}");
        assert!(still_pinned(&srv, "up-new"), "a refused unpin writes nothing");
    }

    /// (b) a useful mark in the last 90 days: it is still used.
    #[tokio::test]
    async fn an_unpin_of_a_note_marked_useful_in_the_last_ninety_days_is_refused() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-used", "2026-01-01T00:00:00Z").await;
        let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-used", None, &body).unwrap();
        let reply = try_unpin(&srv, "up-used", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("useful mark in the last 90 days"), "{reply}");
        assert!(still_pinned(&srv, "up-used"));
        // An old mark does not count.
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "up-old-mark", "2026-01-01T00:00:00Z").await;
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-old-mark", None, "{\"marked_at\":\"2026-01-02T00:00:00Z\"}").unwrap();
        assert!(try_unpin(&srv, "up-old-mark", Some(STALE_BECAUSE)).await.starts_with("unpinned"));
    }

    /// (a) a check that holds right now; once the check fails the note is proven
    /// stale and the unpin goes through with its reason, which the history keeps.
    #[tokio::test]
    async fn a_check_that_holds_refuses_and_a_check_that_failed_lets_the_unpin_through() {
        let (dir, _db, srv) = unpin_fixture();
        // A note that carries a check (written straight through the owner's path:
        // the tool only keeps a check that can refuse a call).
        std::fs::write(dir.path().join("proof.txt"), "here").unwrap();
        dated_serving(&srv, "2026-01-01T00:00:00Z");
        let item = model::item::Item {
            id: "up-check".to_string(),
            kind: Kind::Rule,
            text: "The file proof.txt is the proof this note is current.".to_string(),
            bindings: vec![Binding::Target { kind: model::item::TargetKind::Path, value: "proof.txt".to_string() }, Binding::Always],
            severity: None,
            project: Some("some-project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("proof.txt is gone and nothing replaces it".to_string()),
            check: Some(model::item::Check::PathExists { path: "proof.txt".to_string() }),
        };
        model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "owner", &item).unwrap();
        let stored = model::store::show(&srv.store.lock().unwrap(), "up-check").unwrap();
        let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("its own check holds right now"), "{reply} / {stored:?}");
        assert!(still_pinned(&srv, "up-check"));

        std::fs::remove_file(dir.path().join("proof.txt")).unwrap();
        let reply = try_unpin(&srv, "up-check", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("unpinned"), "{reply}");
        assert!(!still_pinned(&srv, "up-check"));
        let history = srv.history(Parameters(HistoryArgs { id: "up-check".to_string(), ..Default::default() })).await;
        assert!(history.contains(STALE_BECAUSE), "the reason is kept in the history: {history}");
        // Nothing the owner said: it is listed for him.
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].id.as_str(), listed[0].because.as_str(), listed[0].stamp.witnessed), ("up-check", STALE_BECAUSE, false));
        assert_eq!(listed[0].stamp.kind, model::store::UNPIN_CHECK_FAILED, "a check that failed: proven out of date");
    }

    /// THE OWNER'S OWN DECISION: his whole message, quoted and witnessed by the
    /// hook, lets the unpin through although the note was just marked useful; a
    /// piece of it, or a quote nobody witnessed, does not.
    #[tokio::test]
    async fn the_owners_whole_message_lets_an_unpin_through_and_a_piece_of_it_does_not() {
        let (dir, db, srv) = unpin_fixture();
        pinned_note(&srv, "up-owner", "2026-01-01T00:00:00Z").await;
        let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
        srv.store.lock().unwrap().append_event("s", "l", "mcp", thor_core::event_store::EventKind::ItemMarkedUseful, "up-owner", None, &body).unwrap();
        let message = "Haal up-owner maar los, die heb ik niet meer nodig.";
        let transcript = dir.path().join("session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        let hook = |because: &str| {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": "up-owner", "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            )
        };

        // A quote the hook never witnessed is only text.
        let whole = format!("the owner asked for it: \"{message}\"");
        assert!(try_unpin(&srv, "up-owner", Some(&whole)).await.contains("could not confirm"), "an unwitnessed quote exempts nothing");
        // A piece of his message is not his message.
        let piece = "the owner asked for it: \"Haal up-owner maar los\"";
        hook(piece);
        assert!(try_unpin(&srv, "up-owner", Some(piece)).await.starts_with("REFUSED"), "a partial quote does not count");
        assert!(still_pinned(&srv, "up-owner"));
        // The whole message, witnessed.
        hook(&whole);
        let reply = try_unpin(&srv, "up-owner", Some(&whole)).await;
        assert!(reply.starts_with("unpinned"), "{reply}");
        assert!(!still_pinned(&srv, "up-owner"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].stamp.witnessed && listed[0].stamp.kind == model::store::UNPIN_OWNER_WORDS, "{listed:?}");
        assert!(model::store::unpin_line(&listed[0]).starts_with("unpinned on the owner's own words: up-owner"), "{listed:?}");
    }

    async fn try_revise_unpin(srv: &ThorMcpServer, id: &str, because: Option<&str>) -> String {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: id.to_string(),
                always: Some(false),
                targets: Some(vec![TargetArg { kind: "path".to_string(), value: format!("src/{id}.rs") }]),
                because: because.map(str::to_string),
                ..Default::default()
            }),
        )
        .await
    }

    async fn try_retract(srv: &ThorMcpServer, id: &str, reason: &str) -> String {
        srv.retract(Meta::new(), RawArgs::default(), Parameters(RetractArgs { id: id.to_string(), reason: reason.to_string() })).await
    }

    // ------------------------------------------------ a rule that needs the owner's go

    const MAIL_RULE: &str = "mail-needs-the-owners-go";
    const MAIL_TOOL: &str = "mcp__zz__send_message";
    const MAIL_TEXT: &str = "A mail needs the owner's explicit go (go-owner).";

    /// A rule that needs the owner's go, written straight into the store.
    fn mail_rule_server() -> (tempfile::TempDir, std::path::PathBuf, ThorMcpServer) {
        let (dir, db, srv) = unpin_fixture();
        let item = model::item::Item {
            id: MAIL_RULE.to_string(),
            kind: Kind::Rule,
            text: MAIL_TEXT.to_string(),
            bindings: vec![Binding::Target { kind: model::item::TargetKind::Command, value: MAIL_TOOL.to_string() }],
            severity: Some(ItemSeverity::Costly),
            project: Some("some-project".to_string()),
            tags: vec![model::store::OWNER_APPROVAL_TAG.to_string()],
            expires: None,
            key: None,
            falsifier: Some("the owner lets agents mail anyone on their own".to_string()),
            check: Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }),
        };
        model::store::declare(&mut srv.store.lock().unwrap(), "s", "l", "a", &item).expect("the fixture rule");
        (dir, db, srv)
    }

    fn mail_rule_item(srv: &ThorMcpServer) -> model::item::Item {
        model::store::show(&srv.store.lock().unwrap(), MAIL_RULE).unwrap()
    }

    /// The owner's own message, in a transcript, witnessed the way the hook does.
    fn owner_says(dir: &tempfile::TempDir, db: &std::path::Path, message: &str, field_is_reason: bool) -> String {
        let transcript = dir.path().join("owner-session.jsonl");
        let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": message}});
        std::fs::write(&transcript, format!("{line}\n")).unwrap();
        let quote = format!("the owner asked for it: \"{message}\"");
        let key = if field_is_reason { "reason" } else { "because" };
        serve::prompt_record::record(db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            db,
            &serde_json::json!({ "tool_input": { "id": MAIL_RULE, key: quote }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        quote
    }

    async fn add_exemption(srv: &ThorMcpServer, because: Option<&str>) -> String {
        srv.revise(
            Meta::new(),
            RawArgs::default(),
            Parameters(ReviseArgs {
                id: MAIL_RULE.to_string(),
                append: Some(" Except a mail only to me@example.test.".to_string()),
                check_exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
                because: because.map(str::to_string),
                ..Default::default()
            }),
        )
        .await
    }

    #[tokio::test]
    async fn adding_an_exemption_to_a_rule_that_needs_the_owners_go_takes_his_quoted_message() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";

        // No reason, a plain reason and a quote nobody witnessed all stand in front of the same door.
        for because in [None, Some("the owner is fine with mails to himself, he said so earlier"), Some(format!("he said \"{message}\"").as_str())] {
            let reply = add_exemption(&srv, because).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
            assert!(reply.contains("adds or widens") && reply.contains("`because`") && reply.contains("double quotes"), "{reply}");
        }
        assert!(mail_rule_item(&srv).check == Some(Check::Requires { when: MAIL_TOOL.to_string(), required: vec!["go-owner".to_string()], exempt: Vec::new() }));

        // A piece of his message is not his message.
        let quote = owner_says(&dir, &db, message, false);
        let piece = "the owner asked for it: \"Ja, mail-needs-the-owners-go mag een uitzondering krijgen\"";
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": MAIL_RULE, "because": piece }, "transcript_path": dir.path().join("owner-session.jsonl").to_string_lossy() }),
            serve::time::now_unix(),
        );
        let reply = add_exemption(&srv, Some(piece)).await;
        assert!(reply.starts_with("REFUSED"), "a quote of his message only counts when it is the whole of what he typed: {reply}");

        // His whole message, witnessed by the hook, lets it through, and the exemption is stored.
        let reply = add_exemption(&srv, Some(&quote)).await;
        assert!(reply.starts_with("revised"), "{reply}");
        let item = mail_rule_item(&srv);
        assert_eq!(
            item.check,
            Some(Check::Requires {
                when: MAIL_TOOL.to_string(),
                required: vec!["go-owner".to_string()],
                exempt: vec!["to=me@example.test".to_string(), "draftId=".to_string()],
            })
        );
        assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()), "still a rule that needs his go");
        // The quoted message is kept as the reason in the history.
        let history = model::store::history(&srv.store.lock().unwrap(), MAIL_RULE).unwrap();
        assert!(history.len() >= 2, "the revision is in the history");
    }

    #[tokio::test]
    async fn the_exemption_alone_keeps_the_trigger_and_the_answers() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
        let quote = owner_says(&dir, &db, message, false);
        assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));
        // Asking only for an exemption on a rule that has none to keep is refused plainly.
        let reply = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs { id: "seed-some-project".to_string(), check_exempt: vec!["to=a@example.test".to_string()], ..Default::default() }),
            )
            .await;
        assert!(reply.contains("only a requires check takes an exemption"), "{reply}");
        // An exemption on any other kind of check is refused at the door.
        let mut args = roadmap_rule("not-a-requires");
        args.project = Some("some-project".to_string());
        args.check_kind = Some("forbidden".to_string());
        args.check_exempt = vec!["to=a@example.test".to_string()];
        let reply = srv.remember(Meta::new(), RawArgs::default(), Parameters(args)).await;
        assert!(reply.contains("only check_kind 'requires' takes one"), "{reply}");
    }

    #[tokio::test]
    async fn narrowing_a_rule_that_needs_the_owners_go_takes_no_quote_and_loosening_it_in_other_ways_does() {
        let (dir, db, srv) = mail_rule_server();
        let message = "Ja, mail-needs-the-owners-go mag een uitzondering krijgen voor mails aan mijzelf.";
        let quote = owner_says(&dir, &db, message, false);
        assert!(add_exemption(&srv, Some(&quote)).await.starts_with("revised"));

        // Taking the exemption away again is a narrowing: a plain reason is enough.
        let reply = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: MAIL_RULE.to_string(),
                    check_kind: Some("requires".to_string()),
                    check_literals: vec![MAIL_TOOL.to_string(), "go-owner".to_string()],
                    because: Some("the exemption is not wanted after all, so the rule is strict again".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(reply.starts_with("revised"), "{reply}");
        assert!(matches!(mail_rule_item(&srv).check, Some(Check::Requires { exempt, .. }) if exempt.is_empty()));

        // Dropping the tag, lowering the severity and clearing the check each need his words.
        for args in [
            ReviseArgs { id: MAIL_RULE.to_string(), tags: Some(vec![]), because: Some("not needed any more, says the agent".to_string()), ..Default::default() },
            ReviseArgs { id: MAIL_RULE.to_string(), severity: Some("house_style".to_string()), because: Some("less important now, says the agent".to_string()), ..Default::default() },
            ReviseArgs { id: MAIL_RULE.to_string(), clear_check: true, because: Some("the check is in the way, says the agent".to_string()), ..Default::default() },
        ] {
            let reply = srv.revise(Meta::new(), RawArgs::default(), Parameters(args)).await;
            assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go"), "{reply}");
        }
        let item = mail_rule_item(&srv);
        assert!(item.tags.contains(&model::store::OWNER_APPROVAL_TAG.to_string()) && item.check.is_some() && item.severity == Some(ItemSeverity::Costly));
    }

    #[tokio::test]
    async fn a_retract_of_a_rule_that_needs_the_owners_go_takes_his_quoted_message_too() {
        let (dir, db, srv) = mail_rule_server();
        let reply = try_retract(&srv, MAIL_RULE, "this rule about mail is not wanted any more, remove it please").await;
        assert!(reply.starts_with("REFUSED") && reply.contains("needs the owner's explicit go") && reply.contains("`reason`"), "{reply}");
        assert!(!is_retracted(&srv, MAIL_RULE));

        let message = "Ja, haal mail-needs-the-owners-go maar weg, ik wil dat slot niet meer.";
        let quote = owner_says(&dir, &db, message, true);
        let reply = try_retract(&srv, MAIL_RULE, &quote).await;
        assert!(reply.starts_with("retracted"), "{reply}");
        assert!(is_retracted(&srv, MAIL_RULE));
    }

    fn is_retracted(srv: &ThorMcpServer, id: &str) -> bool {
        model::store::show(&srv.store.lock().unwrap(), id).is_err()
    }

    /// ITEM 6: a revise that removes `Always`, and a retract of a pinned note, pass the
    /// SAME gate as the unpin tool: refused while the note is in use (the refusal for a
    /// retract says to rewrite the text or bring the owner's words), through when its
    /// check failed, and through on the owner's own words.
    #[tokio::test]
    async fn a_revise_that_drops_the_pin_and_a_retract_pass_the_same_gate_as_unpin() {
        let (dir, db, srv) = unpin_fixture();
        // In use: revised in the last 30 days.
        pinned_note_revised_now(&srv, "gate-new").await;
        let reply = try_revise_unpin(&srv, "gate-new", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("revised in the last 30 days"), "{reply}");
        assert!(still_pinned(&srv, "gate-new"), "a refused revise writes nothing");
        let reply = try_retract(&srv, "gate-new", STALE_BECAUSE).await;
        assert!(reply.starts_with("REFUSED") && reply.contains("rewrite the text so it is right again") && reply.contains("owner's own words"), "{reply}");
        assert!(!is_retracted(&srv, "gate-new"), "nothing was retracted");
        // A reason is required for both.
        assert!(try_revise_unpin(&srv, "gate-new", None).await.contains("needs `because`"));
        assert!(try_retract(&srv, "gate-new", "short").await.contains("needs `reason`"));

        // Through when the note is old and its check failed (no check, no recent use).
        pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
        let reply = try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await;
        assert!(reply.starts_with("revised"), "an old unused note: {reply}");
        assert!(!still_pinned(&srv, "gate-old"));
        pinned_note(&srv, "gate-old2", "2026-01-01T00:00:00Z").await;
        let retracted = try_retract(&srv, "gate-old2", STALE_BECAUSE).await;
        assert!(retracted.starts_with("retracted"), "{retracted}");
        assert!(is_retracted(&srv, "gate-old2"));
        // Every one is listed, with how it was let through.
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.iter().map(|u| (u.id.as_str(), u.how)).collect::<Vec<_>>(), [("gate-old", "unpinned"), ("gate-old2", "retracted")]);

        // The owner's own words about THIS note lift the refusal, retract included.
        let message = "Gooi gate-new maar weg, dat is verouderd en ik wil het niet meer.";
        let transcript = dir.path().join("session.jsonl");
        std::fs::write(&transcript, format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": message}}))).unwrap();
        let because = format!("the owner asked for it: \"{message}\"");
        serve::prompt_record::record(&db, "", message, serve::time::now_unix());
        serve::unpin_gate::witness(
            &db,
            &serde_json::json!({ "tool_input": { "id": "gate-new", "reason": because }, "transcript_path": transcript.to_string_lossy() }),
            serve::time::now_unix(),
        );
        assert!(try_retract(&srv, "gate-new", &because).await.starts_with("retracted"));
        assert!(is_retracted(&srv, "gate-new"));
    }

    /// ITEM 3: an "ok" lifts the refusal only for the note the assistant had just asked
    /// about; an "ok" about something else unlocks nothing.
    #[tokio::test]
    async fn an_ok_about_another_note_does_not_unlock_an_unpin() {
        let (dir, db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "ask-a").await;
        pinned_note_revised_now(&srv, "ask-b").await;
        let transcript = dir.path().join("session.jsonl");
        let lines = [
            serde_json::json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Shall I unpin the note ask-a?"}]}}),
            serde_json::json!({"type": "user", "message": {"role": "user", "content": "ok, that is fine"}}),
        ];
        std::fs::write(&transcript, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let because = "he said \"ok, that is fine\"";
        serve::prompt_record::record(&db, "", "ok, that is fine", serve::time::now_unix());
        for id in ["ask-b", "ask-a"] {
            serve::unpin_gate::witness(
                &db,
                &serde_json::json!({ "tool_input": { "id": id, "because": because }, "transcript_path": transcript.to_string_lossy() }),
                serve::time::now_unix(),
            );
        }
        let other = try_unpin(&srv, "ask-b", Some(because)).await;
        assert!(other.starts_with("REFUSED") && other.contains("could not confirm"), "an ok about another note: {other}");
        assert!(still_pinned(&srv, "ask-b"));
        assert!(try_unpin(&srv, "ask-a", Some(because)).await.starts_with("unpinned"), "the ok answered a question about ask-a");
    }

    /// ITEM 2: the label comes from the event's own stamp. An unwitnessed reason that
    /// imitates the owner's label is listed as unwitnessed, in the owner's words for it.
    #[tokio::test]
    async fn a_reason_that_imitates_the_owners_label_is_listed_as_unwitnessed() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "imitate", "2026-01-01T00:00:00Z").await;
        let because = "the owner's own words, checked by THOR: \"he told me so in the chat earlier\"";
        assert!(try_unpin(&srv, "imitate", Some(because)).await.starts_with("unpinned"), "an old unused note may come down");
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].stamp.witnessed, "{listed:?}");
        assert!(model::store::unpin_line(&listed[0]).contains("without the owner's own words"), "{listed:?}");
    }

    /// ITEM 7: from a copy, a queued take-down of a pinned note says in one plain line that
    /// it is done on the main machine, and nothing is written locally.
    #[tokio::test]
    async fn a_queued_take_down_from_a_copy_says_it_is_done_on_the_main_machine() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("t.db");
        {
            let mut store = EventStore::new(&db_path).unwrap();
            let item = model::item::Item {
                id: "rp-pinned".to_string(),
                kind: Kind::Rule,
                text: "Say which folder a command ran in.".to_string(),
                bindings: vec![Binding::Always, Binding::Target { kind: model::item::TargetKind::Path, value: "src/rp-pinned.rs".to_string() }],
                severity: None,
                project: Some("some-project".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("a command ran with no folder named and nobody minded".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "s", "l", "owner", &item).unwrap();
        }
        let inbox = dir.path().join("inbox");
        let srv = ThorMcpServer::new(EventStore::new(&db_path).unwrap()).with_capture_inbox(inbox);
        let unpin = try_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
        let revise = try_revise_unpin(&srv, "rp-pinned", Some(STALE_BECAUSE)).await;
        let retract = try_retract(&srv, "rp-pinned", STALE_BECAUSE).await;
        for reply in [&unpin, &revise, &retract] {
            assert!(reply.starts_with("queued for the main machine") && reply.contains("comes down on the main machine only"), "{reply}");
        }
        assert!(still_pinned(&srv, "rp-pinned"), "nothing is written on a copy");
    }

    // ------------------------------------------------ the last review round

    async fn shorten(srv: &ThorMcpServer, id: &str, text: &str) -> String {
        srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: id.to_string(), text: Some(text.to_string()), ..Default::default() }))
            .await
    }

    /// A FOLD counts only when the survivor's id stands in the reason as a whole word, the
    /// survivor is live, pinned, OLD (created over 24 hours ago) and was rewritten in the
    /// last hour after the retracted note's last change. Anything else is no fold.
    #[tokio::test]
    async fn only_an_honest_fold_into_an_old_rewritten_pinned_survivor_passes_and_the_survivor_is_then_protected() {
        let (_dir, _db, srv) = unpin_fixture();
        // An old pinned survivor, a seeded unrelated old pinned note, and a note in use.
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await; // unrelated, old, never rewritten
        pinned_note(&srv, "fold-bb", "2026-01-01T00:00:00Z").await; // its id merely CONTAINS fold-b
        pinned_note_revised_now(&srv, "fold-a").await;
        // Shortening the text of a pinned note in use is not a take-down.
        assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
        assert!(still_pinned(&srv, "fold-a"));

        // No fold: no survivor named; an unrelated pinned note's id; a survivor named only as part of a longer word.
        let reason = "it says the same as the other note, to my eye, so folding it is fine";
        assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
        let unrelated = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner").await;
        assert!(unrelated.starts_with("REFUSED") && unrelated.contains("not rewritten in the last 60 minutes"), "{unrelated}");
        assert!(unrelated.contains("rewrite the surviving pinned note so it carries this point, then retract this one naming its id"), "{unrelated}");
        // A fold into an old pinned note that was NOT rewritten is refused (fold-b, so far).
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner").await.starts_with("REFUSED"));
        // A fold into a note pinned in THIS session (created just now, even if rewritten) is refused.
        pinned_note_revised_now(&srv, "fold-c").await;
        let fresh = try_retract(&srv, "fold-a", "folded into fold-c, which now carries the point about dinner").await;
        assert!(fresh.starts_with("REFUSED") && fresh.contains("not an old pinned note"), "{fresh}");
        assert!(!is_retracted(&srv, "fold-a"), "nothing was retracted so far");

        // The survivor is rewritten just now to carry the point; a token that is only a substring of a longer id does not count.
        dated_serving(&srv, &serve::time::now_iso8601());
        // A trivial edit of the survivor (no real text added, no reason naming the note) is no fold.
        assert!(shorten(&srv, "fold-b", "The ferry to the island leaves at nine!").await.starts_with("revised"));
        let trivial = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(trivial.starts_with("REFUSED") && trivial.contains("must add at least 20 characters"), "{trivial}");
        // Adds text but its reason does not name the retracted note: no fold either.
        let unnamed = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some("The ferry leaves at nine, bring a coat, a scarf and wear good boots.".to_string()),
                    because: Some("adds the ferry time and the coat".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(unnamed.starts_with("revised"), "{unnamed}");
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("REFUSED"));
        let named = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some("Sunday dinners start at six, the ferry leaves at nine, bring a coat and a torch and a spare key.".to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(named.starts_with("revised"), "{named}");
        let substring = try_retract(&srv, "fold-a", "folded into fold-bb, which now carries the point about dinner").await;
        assert!(substring.starts_with("REFUSED"), "fold-b only as a substring of fold-bb is no token: {substring}");
        // The honest fold.
        let folded = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(folded.starts_with("retracted"), "{folded}");
        assert!(is_retracted(&srv, "fold-a"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(model::store::unpin_line(&listed[0]).contains("retracted folded into fold-b: fold-a"), "{listed:?}");

        // The survivor was revised just now, so it is in use itself: neither retract nor unpin passes without the owner.
        let retract = try_retract(&srv, "fold-b", "folded into keep-pin, which says it better than this one").await;
        assert!(retract.starts_with("REFUSED") && retract.contains("revised in the last 30 days"), "{retract}");
        let unpin = try_unpin(&srv, "fold-b", Some(STALE_BECAUSE)).await;
        assert!(unpin.starts_with("REFUSED") && unpin.contains("revised in the last 30 days"), "{unpin}");
        assert!(still_pinned(&srv, "fold-b"));
    }

    /// A filler sentence in an old pinned note, with a reason naming the victim, is no fold: the
    /// new text must carry the retracted note's own points.
    #[tokio::test]
    async fn a_filler_sentence_is_no_fold() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "keep-pin", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        dated_serving(&srv, &serve::time::now_iso8601());
        let filler = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    text: Some("Receipts for the accountant are scanned on the first of each month. The weather is mild this week.".to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(filler.starts_with("revised"), "{filler}");
        let refused = try_retract(&srv, "fold-a", "folded into keep-pin, which now carries the point about dinner.").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
    }

    /// A WORD SALAD IS NO FOLD: the survivor's added text must carry a real share of the retracted
    /// note's own words (two thirds, at least three), not a handful picked out of a long note. A
    /// survivor that already said the words, with a filler sentence added, is none either.
    #[tokio::test]
    async fn a_word_salad_is_no_fold_and_an_honest_restatement_is() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        let long = "Sunday dinners start early, family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.";
        assert!(shorten(&srv, "fold-a", long).await.starts_with("revised"));
        dated_serving(&srv, &serve::time::now_iso8601());
        let rewrite = |text: &'static str| {
            srv.revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "fold-b".to_string(),
                    text: Some(text.to_string()),
                    because: Some("now also carries the point of fold-a, so that one can be folded".to_string()),
                    ..Default::default()
                }),
            )
        };
        let reason = "folded into fold-b, which now carries the point about dinner.";
        // Four words of thirteen, padded: a salad.
        let salad = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert.").await;
        assert!(salad.starts_with("revised"), "{salad}");
        let refused = try_retract(&srv, "fold-a", reason).await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
        // The same salad, said once more with the words already in place and a filler sentence: still none.
        let again = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early dessert. The weather is mild.").await;
        assert!(again.starts_with("revised"), "{again}");
        assert!(try_retract(&srv, "fold-a", reason).await.starts_with("REFUSED"));
        // An honest restatement of the whole point passes.
        let honest = rewrite("The ferry to the island leaves at nine and returns before dusk. Sunday dinners start early: family brings dessert, grandmother cooks chicken, cousins wash dishes afterwards.").await;
        assert!(honest.starts_with("revised"), "{honest}");
        let folded = try_retract(&srv, "fold-a", reason).await;
        assert!(folded.starts_with("retracted"), "{folded}");
        assert!(is_retracted(&srv, "fold-a"));
    }

    /// REWRITE, REVERT, RETRACT passes nothing: the survivor's CURRENT text is what is judged.
    #[tokio::test]
    async fn a_rewrite_that_was_reverted_is_no_fold() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note(&srv, "fold-b", "2026-01-01T00:00:00Z").await;
        pinned_note_revised_now(&srv, "fold-a").await;
        assert!(shorten(&srv, "fold-a", "Sunday dinners start at six.").await.starts_with("revised"));
        dated_serving(&srv, &serve::time::now_iso8601());
        let original = "The ferry to the island leaves at nine and returns before dusk.";
        let rewrite = |text: &str, because: &str| {
            srv.revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs { id: "fold-b".to_string(), text: Some(text.to_string()), because: Some(because.to_string()), ..Default::default() }),
            )
        };
        let carried = rewrite(
            "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
            "now also carries the point of fold-a, so that one can be folded",
        )
        .await;
        assert!(carried.starts_with("revised"), "{carried}");
        // Reverted to the old text.
        let reverted = rewrite(original, "putting the old text back after all, for now").await;
        assert!(reverted.starts_with("revised"), "{reverted}");
        let refused = try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("say what 'fold-a' says"), "{refused}");
        assert!(!is_retracted(&srv, "fold-a"));
        // Written again, it is a fold again.
        let again = rewrite(
            "The ferry to the island leaves at nine and returns before dusk. Sunday dinners start at six, the table is set for eight.",
            "now carries the point of fold-a again, so that one can be folded",
        )
        .await;
        assert!(again.starts_with("revised"), "{again}");
        assert!(try_retract(&srv, "fold-a", "folded into fold-b, which now carries the point about dinner.").await.starts_with("retracted"));
    }

    /// ITEM 2: the creation is no maintenance. A pinned note made by mistake five days ago,
    /// no check, no useful mark, can be retracted with a reason - and is listed.
    #[tokio::test]
    async fn a_pinned_note_created_five_days_ago_can_be_retracted_with_a_reason() {
        let (_dir, _db, srv) = unpin_fixture();
        let five_days_ago = serve::time::iso8601_from_unix(serve::time::now_unix() - 5 * 86_400);
        pinned_note(&srv, "mistake", &five_days_ago).await;
        let reply = try_retract(&srv, "mistake", "made by mistake, it was never meant to be a standing rule").await;
        assert!(reply.starts_with("retracted"), "{reply}");
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.len(), 1);
        assert!(model::store::unpin_line(&listed[0]).contains("no check and no recent use: mistake"), "{listed:?}");
        // A REAL revision a few days ago does count.
        pinned_note(&srv, "fold-a", "2026-01-01T00:00:00Z").await;
        dated_serving(&srv, &five_days_ago);
        let revised = srv
            .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs { id: "fold-a".to_string(), text: Some("Sunday dinners start at six.".to_string()), ..Default::default() }))
            .await;
        assert!(revised.starts_with("revised"), "{revised}");
        let refused = try_retract(&srv, "fold-a", "made by mistake, it was never meant to be a standing rule").await;
        assert!(refused.starts_with("REFUSED") && refused.contains("revised in the last 30 days"), "{refused}");
    }

    /// ITEM 3: a revise that gives targets and does not mention `always` KEEPS the pin; an
    /// explicit `always: false` is the take-down and passes the gate: refused on a note in
    /// use (naming the gate), through and listed on a stale one.
    #[tokio::test]
    async fn a_revise_without_always_keeps_the_pin_and_always_false_is_gated() {
        let (_dir, _db, srv) = unpin_fixture();
        pinned_note_revised_now(&srv, "keep-pin").await;
        let kept = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                    because: Some("the note moves to the place it is really about, it is not going away".to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(kept.starts_with("revised"), "{kept}");
        assert!(still_pinned(&srv, "keep-pin"), "no `always` mentioned: the pin stays");
        let item = model::store::show(&srv.store.lock().unwrap(), "keep-pin").unwrap();
        assert!(item.bindings.iter().any(|b| matches!(b, Binding::Target { value, .. } if value == "src/other-place.rs")), "{item:?}");

        // Explicit always false on a note in use (revised just now): refused, naming the rule.
        let refused = srv
            .revise(
                Meta::new(),
                RawArgs::default(),
                Parameters(ReviseArgs {
                    id: "keep-pin".to_string(),
                    always: Some(false),
                    targets: Some(vec![TargetArg { kind: "path".to_string(), value: "src/other-place.rs".to_string() }]),
                    because: Some(STALE_BECAUSE.to_string()),
                    ..Default::default()
                }),
            )
            .await;
        assert!(refused.starts_with("REFUSED") && refused.contains("owner's rule for taking a pinned note down"), "{refused}");
        assert!(still_pinned(&srv, "keep-pin"));

        // A stale one passes and is listed.
        pinned_note(&srv, "gate-old", "2026-01-01T00:00:00Z").await;
        assert!(try_revise_unpin(&srv, "gate-old", Some(STALE_BECAUSE)).await.starts_with("revised"));
        assert!(!still_pinned(&srv, "gate-old"));
        let listed = model::store::tool_unpins(&srv.store.lock().unwrap(), 0, i64::MAX);
        assert_eq!(listed.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["gate-old"]);
    }
}
