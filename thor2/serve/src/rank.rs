//! Selection and ranking: everything a `Rule`/`Orientation` binding matches,
//! ordered worst-first. Used by every channel (hook/check/why) through
//! `select` - the one selection function the workspace design note requires.
//!
//! Ranking order (CONTRACT.md, this crate's own brief):
//! 1. severity: irreversible > costly > house_style > no severity at all.
//! 2. a derived overlap key: how many distinctive words of the ACTUAL input
//!    (never the item's own declared tags) the item's text also contains.
//! 3. never sentence length - see `ranking_never_falls_back_to_sentence_length`
//!    in the ranking tests, which pins that. The final tiebreaker
//!    is the item's own id, which is arbitrary but never a length-shaped bias.

use crate::input::ServeInput;
use crate::live::LiveItem;
use crate::shell::Segment;
use model::item::{Binding, Item, Kind, Severity, TargetKind};
use regex::Regex;
use std::sync::OnceLock;

/// One item plus everything the render step needs to know about why it is here.
#[derive(Debug, Clone)]
pub struct RankedItem {
    pub id: String,
    pub item: Item,
    /// Set when the fact applies ONLY through a script the call runs (a host or
    /// a tool name the script file holds, never the command line): the script
    /// and what it names, as `run.ps1 names 127.0.0.1:27182`. `None` for a fact
    /// the call itself reaches.
    pub via: Option<String>,
}

/// Moved to `model::item` so the write gate can rank a candidate against its
/// rivals without `model` depending on `serve`. Re-exported here because the
/// ranking is still this module's business and every doc comment names it so.
pub use model::item::severity_rank;

/// A distinctive term: letters/digits plus the punctuation an identifier or a
/// path realistically carries, at least 4 characters. Same shape as the
/// sibling Python arm's `_TERM` (slices/python/gate.py) - the idea that a rule
/// naming what is actually happening beats a generic one is not new here,
/// only ported into the item model.
fn term_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[a-z0-9][a-z0-9._/-]{3,}").unwrap())
}

fn terms(text: &str) -> std::collections::HashSet<String> {
    term_regex().find_iter(&text.to_lowercase()).map(|m| m.as_str().to_string()).collect()
}

/// How many distinctive terms of the INPUT's own context (the real command,
/// path or draft text - never a field the item declared about itself) also
/// appear in the item's text. Derived fresh every call, so an item cannot
/// game its own rank by declaring keywords; only what is actually happening
/// counts.
pub fn closeness(item_text: &str, context: &str) -> usize {
    let ctx_terms = terms(context);
    if ctx_terms.is_empty() {
        return 0;
    }
    let item_terms = terms(item_text);
    ctx_terms.intersection(&item_terms).count()
}

/// Same target: moved to `model::normalize` so the write gate can ask the
/// same question without `model` having to depend on `serve`. Re-exported
/// here under its original name, because every caller and half the doc
/// comments in this workspace name it `rank::target_matches`.
pub use model::normalize::target_matches;

/// `Always` never matches here - on purpose. The five injection surfaces
/// (CONTRACT.md's "vijf oppervlakken die elkaars plaatsen nooit afnemen")
/// never share a candidate pool: `Always` is exactly and only surface 1's
/// (session start, see `crate::session_start`), so it is refused here even
/// though the type still allows an item to declare it - the same
/// belt-and-braces the `Kind::can_fire` gate already applies to `Report`/
/// `Chunk`/`Lookup`. An item bound to BOTH `Always` and a real `Moment`/
/// `Target` still reaches the moment/prompt surfaces through that other
/// binding; only the `Always` binding itself is inert here.
///
/// `item_project` is the CANDIDATE's own scope (never the session's - that
/// comparison already happened in `select`'s own `project::applies_to`
/// filter before this function is ever called), and `input.root` is the
/// session's own project root, when one was resolved. Both exist only to
/// feed `absent_guard::scoped_target_matches`'s own root-aware Path/Dir
/// comparison - see that function's own doc comment for why a bare
/// `target_matches` let a project-scoped, repo-relative anchor reach a file
/// far outside the project.
fn binding_matches(binding: &Binding, input: &ServeInput, item_project: Option<&str>, commands: &[Vec<Segment>]) -> bool {
    binding_matches_directly(binding, input, item_project, commands) || route_of(binding, input).is_some()
}

/// The script (and the literal it names) through which `binding` is reached
/// when the call itself does not reach it: a Host binding equal to a host the
/// script holds, or a Command binding naming an MCP tool whose last part
/// (8+ characters, with an underscore) the script holds as a word. `None`
/// whenever the input carries no routes, which is every input but the hook's.
pub fn route_of<'a>(binding: &Binding, input: &'a ServeInput) -> Option<(&'a crate::script_routes::RouteTargets, String)> {
    if input.routes.is_empty() {
        return None;
    }
    match binding {
        Binding::Target { kind: TargetKind::Host, value } => input.routes.iter().find_map(|route| {
            route.hosts.iter().find(|h| target_matches(TargetKind::Host, value, TargetKind::Host, h)).map(|h| (route, h.clone()))
        }),
        Binding::Target { kind: TargetKind::Command, value } => {
            let suffix = crate::script_routes::tool_suffix(value)?;
            input.routes.iter().find(|route| crate::script_routes::words_reach_tool(&route.words, value)).map(|route| (route, suffix))
        }
        _ => None,
    }
}

/// [`binding_matches`] without the routes: what the call itself reaches.
fn binding_matches_directly(binding: &Binding, input: &ServeInput, item_project: Option<&str>, commands: &[Vec<Segment>]) -> bool {
    match binding {
        Binding::Always => false,
        Binding::Moment(action) => input.moments.contains(action),
        // A Command binding is the one kind whose two sides are not the same
        // sort of string: the rule declares a command ("gh repo edit"), the
        // input carries a whole invocation ("gh repo edit x --visibility
        // public"). `target_matches` compares those as paths - equality or a
        // segment suffix - so a real, argument-bearing command essentially
        // never matched, and every fact anchored to a command would be silent
        // at the exact moment it was written for.
        //
        // This is the guard arm's definition, not a second one -
        // `absent_guard::command_anchor_names`,
        // an anchor reaching ANY segment of the command (`serve::shell`), read
        // in the sh dialect. `commands` holds each Command target already cut
        // into its segments (`command_segments`), once per call, not once per
        // candidate.
        // A tool anchor with a field condition (`SendMessage to=<helper>`) also
        // needs that field to name a helper this session started.
        Binding::Target { kind: TargetKind::Command, value } => {
            commands.iter().any(|segments| crate::shell::reaches_any(value, segments))
                && crate::shell::helper_condition(value).is_none_or(|(_, field)| input.recipient.names_a_helper(field))
        }
        // Path/Dir (and every other kind: Symbol/Host/Route/Project, where
        // `scoped_target_matches` itself falls straight through to the plain
        // `target_matches` below, unchanged) go through the ONE root-aware
        // comparison - never `target_matches` directly any more, so a
        // project-scoped anchor can no longer reach a file the project's own
        // root does not contain.
        Binding::Target { kind, value } => input
            .targets
            .iter()
            .any(|(k, v)| crate::absent_guard::scoped_target_matches(item_project, *kind, value, *k, v, input.root.as_deref())),
    }
}

/// The place label of one binding (`model::marked::place_label`), the same text
/// whether it is written into a verdict or compared at serve time. `Always`
/// is no place: a pinned item is served everywhere and never silenced.
pub fn binding_place(binding: &Binding) -> Option<String> {
    match binding {
        Binding::Always => None,
        Binding::Moment(action) => Some(model::marked::place_label("moment", &format!("{action:?}"))),
        Binding::Target { kind, value } => Some(model::marked::place_label(&format!("{kind:?}"), value)),
    }
}

/// The places of `item` that `input` reaches: the label of every binding that
/// matches it, in the item's own order. Empty when the input reaches the item
/// through none of them (a prompt, a pinned item at session start).
pub fn matched_places(item: &Item, input: &ServeInput) -> Vec<String> {
    let commands = command_segments(input);
    let mut out: Vec<String> = Vec::new();
    for binding in &item.bindings {
        if binding_matches(binding, input, item.project.as_deref(), &commands) {
            if let Some(label) = binding_place(binding) {
                if !out.contains(&label) {
                    out.push(label);
                }
            }
        }
    }
    out
}

/// The places of `item` that a recorded trigger (the command, tool name or file
/// a serving was recorded with) reaches: what a noise or useful mark is about
/// when it names no place of its own. The trigger does not say whether it was a
/// command or a file, so it is offered as both.
pub fn places_of_trigger(item: &Item, trigger: &str) -> Vec<String> {
    let mut input = ServeInput::default();
    input.add_command(trigger);
    input.add_file(trigger);
    // The recorded trigger of a tool call is its bare name: it stands for a call to a helper.
    input.assume_helper();
    // A serving that reached the item through a script's content was recorded
    // as `<command> (via <script>, names <literal>)`: read the route back.
    if let Some(route) = route_in_trigger(trigger) {
        input.routes.push(route);
    }
    matched_places(item, &input)
}

/// The marker a route serving's trigger carries (`record_route_trigger`).
const VIA_MARK: &str = " (via ";

/// How much of a command a recorded trigger keeps; the route that follows it must still fit the
/// length limit a recorded trigger is held to.
const TRIGGER_COMMAND_CHARS: usize = 240;

/// The trigger a fact reached through a script is recorded with: the command
/// as typed, then which script and what it names.
pub fn route_trigger(command: &str, via: &str) -> String {
    // The command is cut first so the route, which comes last, always survives
    // the length limit a recorded trigger is held to.
    let command: String = if command.chars().count() > TRIGGER_COMMAND_CHARS {
        format!("{}...", command.chars().take(TRIGGER_COMMAND_CHARS).collect::<String>())
    } else {
        command.to_string()
    };
    let command = command.as_str();
    match via.split_once(" names ") {
        Some((script, literal)) => format!("{command}{VIA_MARK}{script}, names {literal})"),
        None => format!("{command}{VIA_MARK}{via})"),
    }
}

/// The route a trigger written by [`route_trigger`] names: the literal is
/// offered as a host and as a tool-name word, and each only matches a binding
/// of its own kind.
fn route_in_trigger(trigger: &str) -> Option<crate::script_routes::RouteTargets> {
    let (_, tail) = trigger.rsplit_once(VIA_MARK)?;
    let tail = tail.strip_suffix(')')?;
    let (script, literal) = tail.split_once(", names ")?;
    Some(crate::script_routes::RouteTargets {
        script: script.to_string(),
        hosts: vec![literal.to_string()],
        words: vec![literal.to_lowercase()],
    })
}

/// The place label for a place a marker NAMED: one of `item`'s own places, given
/// either whole (`path:src/lib.rs`) or by its value alone (`src/lib.rs`, slashes
/// and, on Windows, case as you like). A place the item is not bound to is refused with the
/// list of the ones it has, because a verdict about a place no serving can ever
/// reach would silence nothing and say nothing.
pub fn resolve_place(item: &Item, named: &str) -> Result<String, String> {
    let wanted = model::marked::place_value(named);
    let wanted = wanted.as_str();
    let labels: Vec<String> = item.bindings.iter().filter_map(binding_place).collect();
    if let Some(found) = labels.iter().find(|l| l.as_str() == wanted || l.split_once(':').is_some_and(|(_, v)| v == wanted)) {
        return Ok(found.clone());
    }
    let have = if labels.is_empty() { "none (it is bound to no place: leave `place` out)".to_string() } else { labels.join(", ") };
    Err(format!(
        "'{named}' is not one of the places '{}' is bound to. Its places: {have}. Nothing was recorded. Pass one of them as `place`, or leave `place` out to use the place it last fired in this session",
        item.id
    ))
}

/// THE READ-ONLY RULE. A call that only looks (`cat`, `grep`, `ls`,
/// `git diff`... - `read_only::is_read_only_call`) cannot break what a fact
/// about CHANGING a file is about, so a fact reached on such a call only
/// through a file or directory anchor is served when its text names the reader
/// that is running (`grep`, `git diff`: a fact about reading with that tool,
/// like a grep trap in a log file) and is otherwise left out. A fact reached
/// through any other binding (a command anchor, a moment, a host) is served
/// as before, and so is every fact on a call that writes or that cannot be
/// read in full.
fn skipped_on_a_read_only_call(candidate: &LiveItem, input: &ServeInput, commands: &[Vec<Segment>]) -> bool {
    if !input.shell_call || commands.is_empty() || !commands.iter().all(|segments| crate::read_only::is_read_only_call(segments)) {
        return false;
    }
    let reached_otherwise = candidate.item.bindings.iter().any(|b| {
        !matches!(b, Binding::Target { kind: TargetKind::Path | TargetKind::Dir, .. })
            && binding_matches(b, input, candidate.item.project.as_deref(), commands)
    });
    if reached_otherwise {
        return false;
    }
    let names_the_reader = commands
        .iter()
        .flat_map(|segments| crate::read_only::readers_of(segments))
        .any(|reader| crate::read_only::text_names(&candidate.item.text, &reader));
    !names_the_reader
}

/// The whole call as the `requires` check reads it, for a call that carries its
/// own text (`ServeInput::call_content`, set by the moment-of-action hook only):
/// the shell segments of its command, or the one pseudo-segment of a tool call
/// whose unit is every value of its input. Empty for any other input.
fn call_segments_for_triggers(input: &ServeInput, commands: &[Vec<Segment>]) -> Vec<Segment> {
    let Some(content) = input.call_content.as_deref() else { return Vec::new() };
    match input.command.as_deref() {
        Some(tool) if !input.shell_call => vec![crate::shell::tool_segment(tool, content)],
        _ => commands.iter().flatten().cloned().collect(),
    }
}

/// THE REQUIRES RULE IS ADVICE ONLY WHEN ITS TRIGGER IS IN THE CALL. A rule whose
/// check is `requires` is bound to every command that can create its trigger
/// (so the refusal reaches them all), and its text was shown before every one
/// of them, trigger or not: noise nobody could silence, because a rule that can
/// refuse is never silenced. On the moment of action (`call_content` set) it
/// is left out when the call does not carry the trigger, read with the matcher
/// the check itself uses (`absent_guard::requires_trigger_in_call`). The refusal
/// itself is a separate path and does not read this. Other items and inputs
/// without `call_content` are untouched.
fn requires_trigger_absent(candidate: &LiveItem, input: &ServeInput, commands: &[Vec<Segment>], segments: &[Segment]) -> bool {
    if input.call_content.is_none() {
        return false;
    }
    let reaches = |value: &str| commands.iter().any(|segments| crate::shell::reaches_any(value, segments));
    crate::absent_guard::requires_trigger_in_call(&candidate.item, segments, reaches) == Some(false)
}

/// Every Command target of `input`, cut into its segments in the dialect of its
/// tool (`input.dialect`; sh unless it is a PowerShell call) - the
/// reading `absent_guard::command_anchor_names` gives a command's text,
/// done once per call here rather than once per candidate.
fn command_segments(input: &ServeInput) -> Vec<Vec<Segment>> {
    input
        .targets
        .iter()
        .filter(|(kind, _)| *kind == TargetKind::Command)
        .map(|(_, command)| {
            if offered_as_a_tool_name(input, command) {
                vec![crate::shell::tool_segment(command, "")]
            } else {
                crate::shell::segments(command, input.dialect)
            }
        })
        .collect()
}

/// Is this Command target the bare NAME of the tool being called
/// (`ServeInput::add_tool_name`: `Agent`, `Grep`, `Write`) rather than shell
/// text? Such a name is read as the tool's own pseudo-segment, as the guards
/// read it (`shell::tool_segment`, `shell::reaches_call`), so an anchor spelled
/// as the tool reaches its call and the shell word `grep` does not reach the
/// Grep tool. An explicit Command target given by hand (`check --target
/// command:..`) names no tool and stays shell text.
fn offered_as_a_tool_name(input: &ServeInput, command: &str) -> bool {
    !input.shell_call && input.command.as_deref() == Some(command)
}

/// Is this item even eligible to reach a gate at all? Delegates to the ONE
/// definition of "which kinds can fire" (`model::item::Kind::can_fire`) -
/// this function must never re-decide that boolean itself (see
/// `model/tests/single_can_fire_definition.rs`, which greps the whole
/// workspace for exactly that regression).
///
/// A `Report` or a `Chunk` may never reach a gate (the write gate already
/// refuses either of them with a binding - this is the SECOND lock on the
/// same door: even one hand-built with a binding, bypassing the gate
/// entirely, must still never be selected here). A `Lookup` is a different
/// door: it answers only an explicit request for its own key, never a
/// moment/target match (see `item::Kind`'s own doc comment), so it is
/// excluded here too, not served by this path at all.
fn eligible(kind: Kind) -> bool {
    kind.can_fire()
}

/// Every live item whose kind may reach a gate and at least one of whose
/// bindings matches the input, ranked worst-first: severity, then closeness
/// to what is actually happening, then id (never length - see the test
/// module). This is `select` in the CONTRACT sense: the ONE function every
/// channel (hook/check/why) calls to decide what applies, before any cap.
pub fn select(candidates: &[LiveItem], input: &ServeInput) -> Vec<RankedItem> {
    let commands = command_segments(input);
    let trigger_segments = call_segments_for_triggers(input, &commands);
    let mut hits: Vec<RankedItem> = candidates
        .iter()
        .filter(|c| eligible(c.item.kind))
        // The same scoping session start applies, through the same single
        // place. Without it every project's moment-bound rules competed for
        // this surface's four slots in every project - see
        // `project::applies_to` for the measurement that found it.
        .filter(|c| crate::project::applies_to(c.item.project.as_deref(), input.project.as_deref()))
        .filter(|c| c.item.bindings.iter().any(|b| binding_matches(b, input, c.item.project.as_deref(), &commands)))
        .filter(|c| !skipped_on_a_read_only_call(c, input, &commands))
        .filter(|c| !requires_trigger_absent(c, input, &commands, &trigger_segments))
        .map(|c| {
            // Reached only through a script's content: say through which.
            let direct = c.item.bindings.iter().any(|b| binding_matches_directly(b, input, c.item.project.as_deref(), &commands));
            let via = if direct {
                None
            } else {
                c.item.bindings.iter().find_map(|b| route_of(b, input)).map(|(route, literal)| format!("{} names {literal}", route.script))
            };
            RankedItem { id: c.id.clone(), item: c.item.clone(), via }
        })
        .collect();

    // The keys are computed once per hit (`sort_by_cached_key`): the closeness and the place
    // checks are not cheap, and a comparator would run them on every comparison.
    use std::cmp::Reverse;
    hits.sort_by_cached_key(|hit| {
        (
            // 0. A FACT REACHED ONLY THROUGH A SCRIPT COMES AFTER EVERY FACT THE CALL
            //    ITSELF REACHES. The route is an inference, so it never takes a
            //    direct fact's place, whatever its weight.
            hit.via.is_some(),
            // 1. IRREVERSIBLE KEEPS THE TOP BAND, always. Nothing lighter may
            //    displace a warning about something that cannot be undone, whatever
            //    else is true of it. This band is what makes the rest of this
            //    ordering safe to change at all.
            !is_irreversible(&hit.item),
            // 2. THEN THE ONE ANCHORED AT WHAT YOU ARE TOUCHING. If severity decided
            //    everything and closeness were never consulted across bands, opening the
            //    busiest file would show general warnings about deploying and none of the
            //    facts about that very file. A
            //    general rule still reaches you at the moment it is about; the
            //    specific one has only this one chance. This holds for files,
            //    folders AND commands: a note bound to the very command being
            //    run (`git tag`) is read before the notes that only reach the
            //    call through the broad moment it maps to (commit); otherwise the
            //    notes bound to the command itself are never shown.
            Reverse(anchored_at_a_place(&hit.item) || bound_to_this_command(&hit.item, input, &commands)),
            // 2b. AND AMONG PLACES, THE EXACT ONE FIRST. Since a directory
            //     anchor reaches the files inside it (see
            //     `normalize::target_matches`), one rule about a whole tree
            //     could otherwise sit in front of the rule about the very file
            //     being touched. The broad one still reaches you; the precise
            //     one has only this place.
            Reverse(at_this_exact_place(&hit.item, input)),
            // 3. Then weight, as before, among items equally close.
            severity_rank(hit.item.severity),
            // 3b. AT EQUAL WEIGHT, THE RULE THAT CAN REFUSE BEFORE THE NOTE THAT
            //     CAN ONLY INFORM: with more notes than slots, the one with a
            //     refusing check must not fall out behind an informing note of
            //     the same severity on id order alone. Severity stays the first
            //     key.
            Reverse(crate::sweep::can_refuse(&hit.item)),
            // 4. Higher overlap with the context first.
            Reverse(closeness(&hit.item.text, &input.context)),
            // 5. Deterministic, never length.
            hit.id.clone(),
        )
    });
    // NO PLACE HOLDS MORE THAN THREE STARTER NOTES. A block shows four, so the
    // owner's own first rule at a place always fits only if THOR's own starter
    // notes leave one free. `git tag` is a commit moment AND the command the
    // changelog-flow notes are bound to, so three flow notes and three commit
    // notes meet there. The first three (the ones anchored at the command come
    // first) stay; the owner's own notes are never counted or cut.
    let mut starters = 0;
    hits.retain(|h| {
        if !is_starter_note(&h.item) {
            return true;
        }
        starters += 1;
        starters <= MAX_STARTER_NOTES_PER_PLACE
    });
    hits
}

/// The tag every starter note of the install carries (`ops::install`).
pub const STARTER_TAG: &str = "workflow-starter";

/// The most starter notes one place shows (`select`).
pub const MAX_STARTER_NOTES_PER_PLACE: usize = 3;

/// A starter note the install stored (not pinned to every conversation).
fn is_starter_note(item: &Item) -> bool {
    item.tags.iter().any(|t| t == STARTER_TAG) && !item.bindings.iter().any(|b| matches!(b, Binding::Always))
}

/// A warning about something that cannot be undone. Its own key in the
/// ordering, so nothing lighter can ever take its place - see `select`.
fn is_irreversible(item: &Item) -> bool {
    item.severity == Some(Severity::Irreversible)
}

/// Is this item anchored at the very thing being touched, rather than at a
/// directory somewhere above it? Both reach you; this decides which one is
/// read first when only a few fit.
fn at_this_exact_place(item: &Item, input: &ServeInput) -> bool {
    item.bindings.iter().any(|b| match b {
        Binding::Target { kind: TargetKind::Path, value } => input.targets.iter().any(|(k, v)| {
            *k == TargetKind::Path && model::normalize::normalize_target(value) == model::normalize::normalize_target(v)
        }),
        Binding::Target { kind: TargetKind::Dir, value } => input.targets.iter().any(|(_, v)| {
            model::normalize::normalize_target(value) == model::normalize::normalize_target(v)
        }),
        _ => false,
    })
}

/// Is one of this item's Command bindings reached by the call itself? The very
/// matcher that put it into the pool (`binding_matches_directly`), so a
/// command that does not match the call, or one reached only through a
/// script's content, gets nothing.
fn bound_to_this_command(item: &Item, input: &ServeInput, commands: &[Vec<Segment>]) -> bool {
    item.bindings.iter().any(|b| {
        matches!(b, Binding::Target { kind: TargetKind::Command, .. })
            && binding_matches_directly(b, input, item.project.as_deref(), commands)
    })
}

/// Is this item bound to a PLACE - a file or a directory - rather than
/// reaching the pool through a broad moment? A place-bound item gets one
/// chance, at that place; a moment-bound one reaches you wherever that moment
/// is detected, so it has others.
fn anchored_at_a_place(item: &Item) -> bool {
    item.bindings
        .iter()
        .any(|b| matches!(b, Binding::Target { kind: TargetKind::Path | TargetKind::Dir, .. }))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod route_tests;
