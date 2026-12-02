use super::*;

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

/// Where the code index lives, when one is configured. Both halves are needed
/// together: the database holds the chunks, the checkout is what provenance is
/// measured against, and a hit without provenance is the "answer from an
/// unknown moment" this whole index exists to avoid.
#[derive(Clone)]
pub struct CodeIndexPaths {
    pub index_db: std::path::PathBuf,
    pub repo: std::path::PathBuf,
}
