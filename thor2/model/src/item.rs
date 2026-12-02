//! The four item kinds, their typed bindings, and the item itself.
//!
//! Every field below is a real, typed value serialised as canonical JSON -
//! never a formatted string parsed back out of prose. See `FINDINGS-1.0.md`
//! F1 for the defect class this replaces: 1.0 carried type, anchors, tags,
//! project and expiry as a `[memory/gotcha | tags: ... | anchors: ...]`
//! footer glued to the end of the body, so a content-only revise had to
//! *carry it over* by parsing - and "metadata silently dropped on a revise"
//! was a real defect class, not a hypothetical one, because there was
//! nothing in the schema to protect it.

use intent::Action;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// The five item kinds. Each does exactly one job (see the workspace design
/// note's table): a `Rule` never expires and is served at a gate; an
/// `Orientation` lives until revised and is also served at a gate; a
/// `Report` expires and is found only by searching, never served at a gate;
/// a `Lookup` lives until revised and is served only on an explicit request
/// for its `key`; a `Chunk` is a piece of source code or documentation
/// pulled from a repo - archive exactly like `Report`: lives until revised,
/// fully searchable, never served at a gate. See `Kind::can_fire` for the
/// one place that decides which of these five may ever reach an injection
/// surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rule,
    Orientation,
    Report,
    Lookup,
    Chunk,
}

impl Kind {
    /// Whether an item of this kind may ever reach an injection surface - a
    /// gate that fires at a moment of action, unprompted. True only for
    /// `Rule` and `Orientation`; `Report`, `Lookup` and `Chunk` are archive:
    /// fully searchable, never served up unprompted.
    ///
    /// This is the ONE place in the workspace that decides this boolean.
    /// Every serve-path channel (`serve::rank::eligible`'s selection filter,
    /// `serve::audit::audit_rows`'s reporting filter) calls this method
    /// rather than re-deciding the same thing locally - `model/tests/
    /// single_can_fire_definition.rs` greps the whole workspace's source for
    /// a second inline decision of this exact boolean and fails if one
    /// appears anywhere outside this function's own body.
    pub fn can_fire(self) -> bool {
        matches!(self, Kind::Rule | Kind::Orientation)
    }
}

/// Ordered from heaviest to lightest, exactly as measured in the real data
/// (71 irreversible / 208 costly / 22 house_style, of 301). Derived `Ord`
/// follows declaration order, so `Severity::Irreversible < Severity::Costly
/// < Severity::HouseStyle` - a severity that prevents data loss outranks one
/// about tone, and when something has to be cut it is cut from the bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Irreversible,
    Costly,
    HouseStyle,
}

/// What kind of thing a `Target` binding's value names.
///
/// `Route` and `Host` were added for the thor2 migration (see RESULTS.md P3):
/// the mechanical conversion of already-extracted items parked 108 of them
/// because their target was an HTTP route or a bare hostname, neither of
/// which had a shape here. A UNC network share (`\\server\share\path`) is
/// NOT a third new shape - it is a path, so `reuse/target_shapes.py`'s
/// classifier maps it onto `Path` directly rather than getting its own kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Path,
    Dir,
    Symbol,
    Command,
    Project,
    Route,
    Host,
}

/// A binding is a typed value, never a substring lifted out of the text at
/// serve time. `Moment` reuses the closed action vocabulary from crate
/// `intent` (so a rule declares the MEANING, never a trigger string);
/// `Target` names an exact path/dir/symbol/command/project; `Always` is the
/// pinned layer, spelled out explicitly rather than implied by an empty list
/// (an item with no bindings at all is simply unbound, which the write gate
/// refuses for a `Rule` - see `gate::declare`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    Moment(Action),
    Target { kind: TargetKind, value: String },
    Always,
}

/// A machine-runnable check an item may optionally carry, alongside its
/// prose `falsifier`. Unlike `falsifier` (free text, read and judged by a
/// person, never evaluated by anything), a `Check` is executed by
/// `crate::check::run`, which reports one of three outcomes - `Holds`,
/// `Fails`, `CannotRun` - never a boolean, because "this proves nothing
/// either way" is a real, distinct answer from both "true" and "false".
///
/// Five forms, no globs: four name one exact file, relative to a root the
/// caller supplies at run time (never an absolute path baked into the item
/// itself); the fifth, `Forbidden`, names no file at all - see its own doc
/// comment below. See `crate::check` for the runner and `gate::declare` for
/// the write-time rules on when an item may carry one at all.
///
/// `AbsentAll` was added after the first three (see this module's own test
/// section "check field - AbsentAll variant" for the backward-compatibility
/// proof this requires): a single rule in the owner's head - his typography
/// rule forbids the em dash, the en dash, the minus glyph, two kinds of
/// curly quote and the ellipsis character, six literals, one rule - must not
/// need one `Absent` item PER literal, which is the exact same-topic-cluster
/// shape the rest of this workspace spent effort learning to treat as one
/// lead rather than six near-duplicates. `AbsentAll` carries the whole set
/// on one item with one falsifier instead.
///
/// `Forbidden` was added after `AbsentAll` (see this module's own test
/// section "check field - Forbidden variant" for its own backward-
/// compatibility proof), for the SAME typography rule: that rule is not
/// actually about any one file. "Never write an em dash" binds the writer,
/// not a directory - anchoring it to a path (as `AbsentAll` requires) was a
/// currency-proof formality with nothing real behind it, and the side
/// effect of that formality was that the rule only ever fired for writing
/// under whichever one directory happened to hold the anchor, never
/// anywhere else it was meant to apply too. `Forbidden` names the literals
/// and nothing else: no path, because there is no file this fact depends
/// on, and so nothing about it can ever go stale. See `crate::check::run`'s
/// own doc comment for what that means for the runner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// The named path exists.
    PathExists { path: String },
    /// The named file still contains this exact literal string - or, when
    /// `path` names a DIRECTORY instead, at least one regular file directly
    /// inside it does (never a subdirectory - see `crate::check::run`'s own
    /// `read_bounded_targets` for the full reasoning and the gap this
    /// closes: a single check_path could not otherwise cover a fact that
    /// spans two files in the same directory).
    Contains { path: String, literal: String },
    /// The named file does not contain this exact literal string - or, when
    /// `path` names a DIRECTORY instead, no regular file directly inside it
    /// does (never a subdirectory - see `crate::check::run`'s own
    /// `read_bounded_targets`).
    Absent { path: String, literal: String },
    /// The named file contains NONE of these exact literal strings - holds
    /// only when every one of them is absent, fails as soon as any single
    /// one of them is present. The set form of `Absent`, for a rule that
    /// forbids several literals together as one fact. Never empty - see
    /// `gate::check_check`'s own refusal for an empty (or empty-containing)
    /// list. Like `Absent`, `path` may also name a DIRECTORY - see
    /// `crate::check::run`'s own `read_bounded_targets` - in which case this
    /// holds only when no regular file directly inside it (never a
    /// subdirectory) contains any of the literals.
    AbsentAll { path: String, literals: Vec<String> },
    /// NONE of these exact literal strings may ever be written, full stop -
    /// no path, because unlike the four forms above, there is no file whose
    /// current content decides the answer: the rule names nothing outside
    /// itself, so there is nothing that can rot and nothing left to prove.
    /// The set-only, path-less sibling of `AbsentAll` - prefer this one when
    /// the rule forbids something self-contained (a banned character, a
    /// banned word, a banned phrase, wherever it might be written), and
    /// `AbsentAll` when the rule is really about one specific file's current
    /// content (a file that could move, or content that could change).
    /// Never empty, for the same reason `AbsentAll`'s list is never empty -
    /// see `gate::check_check`.
    Forbidden { literals: Vec<String> },
    /// CONDITIONAL, and the only form that catches an OMISSION.
    ///
    /// Every form above asks whether some text is present or absent. That
    /// cannot see a forgotten field: forgetting leaves no fragment to look
    /// for. Banning the thing itself would work and would also refuse every
    /// honest use of it - by this system's own doctrine the most expensive
    /// outcome there is.
    ///
    /// So this one carries a TRIGGER and a set of REQUIREMENTS: REACH is
    /// decided entirely by this item's own `Command` bindings (`gate::
    /// declare`'s ground 23 forces every `Requires` check onto one, never
    /// `Always`) - when a call matches ANY of them, at least one of
    /// `required` must appear in it too, or the call is refused. `when`
    /// either names WHICH of the item's own bindings is the trigger being
    /// described (then it is never compared against the call itself), or is
    /// a specific literal INSIDE the bound command - "-p my-dev" inside an
    /// `ssh` call - and then only a reached call that carries it owes an
    /// answer. The write gate (ground 24) allows exactly those two, so a
    /// reader is never pointed at a binding this item does not actually
    /// carry. The set is what was forgotten.
    ///
    /// The set, rather than one word, is the other half of the same measured
    /// case: "name a model" is satisfied by any of the cheap ones, and a rule
    /// that accepted only one of them would refuse the other.
    ///
    /// THE CASE IT WAS BUILT FROM, twenty-four agents
    /// were spawned for title work, every one of them on the session's
    /// expensive model, because the field naming a cheap one was simply left
    /// out. The rule saying to name it had existed for weeks.
    Requires {
        when: String,
        /// Reads a bare string as well as a list, so an item written before
        /// the set existed still loads. A store that stops being readable by
        /// a newer build is the one failure this format may never have - and
        /// it happened the same hour, on the first item ever written with
        /// this form.
        #[serde(deserialize_with = "one_or_many")]
        required: Vec<String>,
        /// A TOOL call that holds only these values passes without an answer:
        /// `field=value` tokens, `field=` meaning the field is absent or
        /// empty (`shell::exempt_call` says exactly how a call is read).
        /// Optional and never written when empty, so every body and hash
        /// written before it existed stays byte for byte the same, and an
        /// older build, which ignores the key, still reads the rule - and
        /// then judges it with no exemption, which is stricter, never looser.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exempt: Vec<String>,
    },
}

/// One string or a list of them, both read as a list. See
/// `Check::Requires::required` for why this exists.
fn one_or_many<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(v) => v,
    })
}

/// A typed memory item. Field order below IS the canonical JSON field order:
/// `serde_json::to_string` on this struct (never on a `serde_json::Value`
/// map) serialises fields in declaration order, so canonicalisation needs no
/// `preserve_order` feature and no manual key sorting - it falls out of the
/// struct definition by construction. See `store::canonical_body` and its
/// round-trip test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub text: String,
    pub bindings: Vec<Binding>,
    pub severity: Option<Severity>,
    pub project: Option<String>,
    pub tags: Vec<String>,
    /// ISO-8601 date. Only a `Report` may carry one (see `gate::declare`,
    /// refusal ground 2): a `Rule` never expires.
    pub expires: Option<String>,
    /// Required for a `Lookup` (see `gate::declare`, refusal ground 6);
    /// meaningless for the other three kinds.
    pub key: Option<String>,
    /// Free text naming what observation would prove this fact wrong - never
    /// evaluated by anything mechanical, never a gate of its own. It exists
    /// because a detector that decides at READ time whether a fact has gone
    /// stale depends on a model choosing to look, and that was measured at 0
    /// of 20 independently. A field filled in at WRITE time instead simply
    /// travels with the fact and is shown wherever the fact is shown, so the
    /// reader - never a machine - judges whether it still holds.
    ///
    /// Required at write time for `Rule` and `Orientation` (see
    /// `gate::declare`): those two kinds never expire by design, which is
    /// exactly where staleness would otherwise hide with nothing to name it.
    /// Optional for `Report`, `Lookup` and `Chunk` - a `Report` already has an
    /// expiry date, and a `Lookup`/`Chunk` is an archive fact answered by an
    /// explicit request, not a standing claim.
    ///
    /// `#[serde(default)]` so a body written before this field existed (every
    /// item migrated from 1.0) still parses as `None`, rather than failing to
    /// deserialise at all - the requirement above binds only NEW writes
    /// through `gate::declare`, never old bodies already on disk.
    #[serde(default)]
    pub falsifier: Option<String>,
    /// A machine-runnable check (see `Check`, and `crate::check::run` for the
    /// runner), alongside the prose `falsifier` above. Optional even for a
    /// `Rule` or `Orientation` - unlike `falsifier`, which those two kinds
    /// require - because most facts still have no mechanical way to check
    /// themselves; a prose falsifier is required either way. Refused for a
    /// `Report`, `Lookup` or `Chunk` (see `gate::declare`), for the same
    /// reason a binding is: only a kind that can ever reach a gate is a
    /// candidate to be proven current by a check that passes right now.
    ///
    /// `#[serde(default)]` for the same reason `falsifier` carries it: a
    /// body written before this field existed has no `"check"` key at all,
    /// and must still parse as `None` rather than fail to deserialise.
    ///
    /// `skip_serializing_if = "Option::is_none"` goes one step further than
    /// `falsifier`'s own attribute, and is the reason the hash stays stable
    /// for every item already in a real store. With only `#[serde(default)]`
    /// (`falsifier`'s current attribute), an item with `check: None` would
    /// still serialise a `"check":null` key that never existed in a body
    /// written before this field did - changing the canonical body, and so
    /// the hash chained into the event log, for every already-migrated item.
    /// Skipping the key entirely when `None` makes an item with no check
    /// serialise BYTE-FOR-BYTE identically to how it serialised before this
    /// field existed. See `store::canonical_body` and this module's own
    /// `an_item_without_a_check_serialises_with_no_check_key_at_all` test.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
}

/// A string did not name one of a closed enum's variants. Carries the value
/// that failed and the exact list of valid ones, so a caller (a CLI, a
/// config loader) can report what to write instead rather than just that it
/// was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownVariant {
    pub value: String,
    pub valid: &'static [&'static str],
}

impl fmt::Display for UnknownVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown value '{}'; valid: {}", self.value, self.valid.join(", "))
    }
}

impl std::error::Error for UnknownVariant {}

const KIND_NAMES: &[&str] = &["rule", "orientation", "report", "lookup", "chunk"];
const SEVERITY_NAMES: &[&str] = &["irreversible", "costly", "house_style"];
const TARGET_KIND_NAMES: &[&str] = &["path", "dir", "symbol", "command", "project", "route", "host"];

impl FromStr for Kind {
    type Err = UnknownVariant;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "rule" => Ok(Kind::Rule),
            "orientation" => Ok(Kind::Orientation),
            "report" => Ok(Kind::Report),
            "lookup" => Ok(Kind::Lookup),
            "chunk" => Ok(Kind::Chunk),
            _ => Err(UnknownVariant { value: s.to_string(), valid: KIND_NAMES }),
        }
    }
}

impl FromStr for Severity {
    type Err = UnknownVariant;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "irreversible" => Ok(Severity::Irreversible),
            "costly" => Ok(Severity::Costly),
            "house_style" => Ok(Severity::HouseStyle),
            _ => Err(UnknownVariant { value: s.to_string(), valid: SEVERITY_NAMES }),
        }
    }
}

impl FromStr for TargetKind {
    type Err = UnknownVariant;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "path" => Ok(TargetKind::Path),
            "dir" => Ok(TargetKind::Dir),
            "symbol" => Ok(TargetKind::Symbol),
            "command" => Ok(TargetKind::Command),
            "project" => Ok(TargetKind::Project),
            "route" => Ok(TargetKind::Route),
            "host" => Ok(TargetKind::Host),
            _ => Err(UnknownVariant { value: s.to_string(), valid: TARGET_KIND_NAMES }),
        }
    }
}

/// How many items one served block ever holds.
///
/// WHY A DELIVERY NUMBER LIVES IN THE ITEM MODEL. The write gate has to be
/// able to ask "would this item ever be shown", and the answer depends on how
/// many places a block has. `serve` already depends on `model`, so the
/// constant cannot live there and be read here without inverting that. It is
/// re-exported as `serve::render::MAX_ITEMS`, which stays the name every
/// existing caller uses: one definition, two doors.
pub const MAX_ITEMS: usize = 4;

/// The byte length of `serve::render::FRAMING_LINE`, the first line of every
/// standing-rules block. The text stays in `serve` (a rule guards it there); the
/// write gate only needs its size, and a `serve` test fails the day the two
/// differ.
pub const FRAMING_LINE_BYTES: usize = 73;

/// The second line of the standing-rules block, right after the framing line.
pub const STANDING_RULES_HEADER: &str = "Standing rules for this session:";

/// The most bytes a session start hook output may carry (see
/// `serve::session_start` for how 9,800 was measured). Here, not there, because
/// the write gate refuses a pin that would not fit in it.
pub const HOOK_OUTPUT_LIMIT_BYTES: usize = 9_800;

/// Appended to a session start right after Claude Code has summarized the
/// conversation (`serve::session_start::compact_reminder`). It must always be
/// shown: it is the one line that says the summary is no proof, so it has a
/// reserve in the hook output of exactly its own size. Here, not in `serve`,
/// because the write gate counts that reserve too.
pub const COMPACT_REMINDER: &str = "[THOR] This session's context was just summarized, so the summary is not proof of anything in it. Before you call something done, tested, flashed, deployed or live, check it again now - run the check, read the file, or ask the machine. Numbers, sizes, names and paths taken from the summary are unverified too: measure them again before you state them.";

/// The one line a session start adds when other extra lines did not fit in what
/// the standing rules left (`serve::session_start::fit_extras`). It must always
/// be shown, so that nothing is left out silently: it has a reserve of its own size.
pub const EXTRAS_DROPPED_NOTE: &str = "[THOR] Some other lines of this session start did not fit in the hook output next to the standing rules and are left out; doctor shows what a start adds.";

/// The most bytes the line for a session in a folder of no project may take
/// (`serve::other_project::no_project_line_with` shortens itself to it). It must
/// always be shown, so a session start in such a folder reserves its room.
pub const NO_PROJECT_LINE_MAX_BYTES: usize = 600;

/// The bytes the standing rules leave free in a session start for the two lines
/// that must always be shown, each with its two-byte separator.
pub const START_EXTRAS_RESERVE_BYTES: usize = COMPACT_REMINDER.len() + 2 + EXTRAS_DROPPED_NOTE.len() + 2;

/// The most bytes the block of standing rules may take: the hook output limit
/// less the reserve. The write gate refuses a pin past it, and the session start
/// gives the rules this room first, so what the gate accepts is shown.
pub const STANDING_BLOCK_LIMIT_BYTES: usize = HOOK_OUTPUT_LIMIT_BYTES - START_EXTRAS_RESERVE_BYTES;

/// The same limit for the block of a session in a folder of no project (only the
/// global pinned notes are served there): it also keeps the room of the
/// no-project line. A project's block keeps `STANDING_BLOCK_LIMIT_BYTES`.
pub const NO_PROJECT_STANDING_LIMIT_BYTES: usize = STANDING_BLOCK_LIMIT_BYTES - (NO_PROJECT_LINE_MAX_BYTES + 2);

/// The most bytes the standing rules of a block for `project` may take.
pub fn standing_limit_for(project: Option<&str>) -> usize {
    if project.is_none() {
        NO_PROJECT_STANDING_LIMIT_BYTES
    } else {
        STANDING_BLOCK_LIMIT_BYTES
    }
}

/// One standing rule as its block line, without the newline.
pub fn standing_line(id: &str, text: &str) -> String {
    format!("- [{id}] {text}")
}

/// The bytes the two head lines of a standing-rules block take, newlines
/// included.
pub fn standing_head_bytes() -> usize {
    FRAMING_LINE_BYTES + 1 + STANDING_RULES_HEADER.len() + 1
}

/// Severity, heaviest first, with a missing severity sinking below every
/// declared one - never landing between costly and irreversible, and never
/// silently acting as if it were between irreversible and costly either.
/// (Ord's own default for `Option<Severity>` puts `None` FIRST, which would
/// rank a severity-less item as if it outranked `Irreversible` - exactly the
/// silent-middle-value failure this function exists to refuse.)
pub fn severity_rank(severity: Option<Severity>) -> u8 {
    match severity {
        Some(Severity::Irreversible) => 0,
        Some(Severity::Costly) => 1,
        Some(Severity::HouseStyle) => 2,
        None => 3,
    }
}

#[cfg(test)]
mod tests;
