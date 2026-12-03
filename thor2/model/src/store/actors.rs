use super::*;

/// Everything that can go wrong declaring or revising an item. Never
/// swallowed: every variant is meant to be shown to the writer.
#[derive(Debug)]
pub enum WriteError {
    /// The write gate refused the item before anything was appended.
    Refused(Refusal),
    /// Canonical serialisation failed (should not happen for a well-formed
    /// `Item`; surfaced rather than unwrapped so a caller never panics).
    Serialize(serde_json::Error),
    /// The underlying log append failed (I/O, a stale parent_rev, a
    /// retracted head - see `thor_core::event_store::MutateConflict`).
    Store(anyhow::Error),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Refused(r) => write!(f, "{r}"),
            WriteError::Serialize(e) => write!(f, "could not serialize item: {e}"),
            WriteError::Store(e) if store_cannot_be_written(e) => write!(f, "{}", UNWRITABLE_STORE_TEXT),
            WriteError::Store(e) => write!(f, "store error: {e}"),
        }
    }
}

impl std::error::Error for WriteError {}

/// What a tool answers when the memory file cannot be written: plain, with what
/// to tell the person. The first words are matched by `serve::person_line`.
pub const UNWRITABLE_STORE_TEXT: &str = "the memory file cannot be written right now, so nothing was saved. Tell the person in one sentence: THOR's memory file or the folder it is in is read-only, or the disk is full, so nothing was saved, and THOR carries on by itself once the file can be written again. Do not retry the write until then, and do not store the note anywhere else.";

/// Whether a failed append is the memory file being read-only or the disk being
/// full (SQLite's own wording, anywhere in the error chain).
pub fn store_cannot_be_written(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        let text = cause.to_string().to_lowercase();
        text.contains("readonly database")
            || text.contains("read-only")
            || text.contains("disk is full")
            || text.contains("disk full")
            || text.contains("no space left")
    })
}

/// Everything that can go wrong reading an item back.
#[derive(Debug)]
pub enum ReadError {
    /// No live event exists for this id.
    NotFound(String),
    /// The entity has more than one current head (a resolve is needed first);
    /// carries how many.
    Diverged(usize),
    /// The stored body was not valid canonical JSON for an `Item`.
    Parse(serde_json::Error),
    /// The head is a tombstone: this item was retracted, on purpose, and is no
    /// longer live. Reported by kind rather than left to fail as a parse error,
    /// so "someone decided this is wrong" never reaches a caller disguised as
    /// "the body is corrupt". Carries the reason given at retraction.
    Retracted(String),
    /// The underlying log read failed.
    Store(anyhow::Error),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::NotFound(id) => write!(f, "no item found for id '{id}'"),
            ReadError::Diverged(n) => write!(f, "id has {n} diverged heads; resolve before reading"),
            ReadError::Parse(e) => write!(f, "stored body is not a valid item: {e}"),
            ReadError::Retracted(why) => write!(
                f,
                "this item was retracted and is no longer live ({why}); a retraction is a \
                 decision, so bring it back with a fresh declare, never by revising the tombstone"
            ),
            ReadError::Store(e) => write!(f, "store error: {e}"),
        }
    }
}

impl std::error::Error for ReadError {}

// ------------------------------------------------------------ the actor fence
//
// Reserved actor names are not refused by one
// binary at a time, so any other binary - a repair tool, the pins tool, a
// migration, a mark - could still write as `eval-machine` or `installer`, and
// a reader that trusts an actor then trusts a forgery. The fence now lives
// HERE, in the one module every write goes through: each public write
// function refuses a reserved name passed as a plain string, and THOR's own
// writers pass a `SystemActor` instead - a token whose constructor a grep test
// (`system_actor_is_built_only_in_the_named_modules`, below) allows in a short
// list of modules only.

/// The actor THOR's installer writes as. The only actor a project's
/// working-copy registration is ever read from (`root_registrations`).
pub const INSTALLER_ACTOR: &str = "installer";

/// Every actor name that belongs to THOR itself. None of them may be passed as
/// a plain string to a write function in this module (see `fence`).
///
/// `teeth-probe` is a legacy name that is never written again, and `hook` is
/// the name the hook itself stamps its own recorded events with: both stay
/// reserved so nothing else can write under them. Spelled as literals on
/// purpose - the constants that carry the same names elsewhere in this file may
/// retire, and the reservation must not retire with them.
pub const RESERVED_ACTORS: &[&str] = &[
    INSTALLER_ACTOR,
    "retest",
    "teeth-eval",
    "teeth-write",
    "eval-machine",
    "eval-validator",
    "attester",
    "order-earlier",
    "teeth-probe",
    "hook",
];

/// A write by THOR itself. The field is private, so the only way to hold one
/// is `SystemActor::new`, and a grep test fails when that is called outside
/// the modules allowed to (see `system_actor_is_built_only_in_the_named_modules`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemActor {
    name: &'static str,
}

impl SystemActor {
    /// Panics when `name` is not one of `RESERVED_ACTORS`: a system actor
    /// with an ordinary name would be a token that means nothing, and that is
    /// a programming mistake, never a runtime condition.
    pub fn new(name: &'static str) -> Self {
        assert!(RESERVED_ACTORS.contains(&name), "SystemActor::new: '{name}' is not a reserved actor name");
        Self { name }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// Who is writing: an ordinary name (the tool server, a CLI's `--actor`, a
/// repair tool) or THOR itself. Every write function in this module takes
/// `impl Into<WriteActor>`, so a plain `&str` still reads exactly as before
/// and only the reserved names are refused (see `fence`).
#[derive(Debug, Clone, Copy)]
pub enum WriteActor<'a> {
    Named(&'a str),
    System(SystemActor),
}

impl<'a> WriteActor<'a> {
    pub fn name(&self) -> &'a str {
        match self {
            WriteActor::Named(name) => name,
            WriteActor::System(actor) => actor.name(),
        }
    }
}

impl<'a> From<&'a str> for WriteActor<'a> {
    fn from(name: &'a str) -> Self {
        WriteActor::Named(name)
    }
}

impl<'a> From<&'a String> for WriteActor<'a> {
    fn from(name: &'a String) -> Self {
        WriteActor::Named(name.as_str())
    }
}

impl<'a> From<SystemActor> for WriteActor<'a> {
    fn from(actor: SystemActor) -> Self {
        WriteActor::System(actor)
    }
}

impl<'a> From<&SystemActor> for WriteActor<'a> {
    fn from(actor: &SystemActor) -> Self {
        WriteActor::System(*actor)
    }
}

/// The refusal for a reserved actor name passed as a plain string, or `Ok`.
/// Public so a binary can refuse the name EARLY, before it opens anything,
/// with the very same sentence the store gives (`model.exe --actor`,
/// `serve hook --actor`).
pub fn refuse_reserved_actor(actor: &str) -> Result<(), Refusal> {
    if RESERVED_ACTORS.contains(&actor) {
        return Err(Refusal {
            kind: Default::default(),
            problem: format!("the actor name {actor} is reserved for THOR itself"),
            fix: "write without --actor, or with your own name".to_string(),
        });
    }
    Ok(())
}

const PROJECT_ID_PREFIX: &str = "project-";
const PROJECT_OPENED_SUFFIX: &str = "-opened-by-install";
const PROJECT_ROOT_SUFFIX: &str = "-root-by-install";

/// The id of project `key`'s working-copy record, written by the installer.
pub fn project_opened_id(key: &str) -> String {
    format!("{PROJECT_ID_PREFIX}{key}{PROJECT_OPENED_SUFFIX}")
}

/// The id the installer registers a working copy under when the project's
/// own record (`project_opened_id`) was retracted before this build - a
/// tombstone can never be revised, so the registration needs a record of its
/// own.
pub fn project_root_id(key: &str) -> String {
    format!("{PROJECT_ID_PREFIX}{key}{PROJECT_ROOT_SUFFIX}")
}

/// The project key a working-copy record id names: the inverse of `project_opened_id` and
/// `project_root_id`. `None` for any other id.
pub fn project_key_of_record(id: &str) -> Option<&str> {
    id.strip_prefix(PROJECT_ID_PREFIX)
        .and_then(|rest| rest.strip_suffix(PROJECT_OPENED_SUFFIX).or_else(|| rest.strip_suffix(PROJECT_ROOT_SUFFIX)))
}

/// The one actor allowed to write any event on `entity_id`, when the id is
/// reserved for THOR itself; `None` for every ordinary id.
///
/// - `project-<key>-opened-by-install` and `project-<key>-root-by-install`:
///   only `installer`. Retracting the project record would otherwise
///   tombstone it, and no registration could ever land again.
/// - `evaluation-start-*`: only `eval-machine`.
/// - the ids that start with a `MACHINE_POINT_PREFIXES` entry (THOR's own
///   open points, `machine_point_id`): only `eval-machine` - it writes one
///   when a blocker holds a rule and closes it when the blocker lifts.
/// - `teeth-a4-cutoff` (`A4_CUTOFF_ID`): only `retest` - THOR's record of the
///   one point before which a contains check counts as old stock.
pub fn reserved_id_owner(entity_id: &str) -> Option<&'static str> {
    // Looser than `project_key_of_record` on purpose: any id of this shape is THOR's, even one
    // with no key between prefix and suffix.
    let project_record = entity_id.starts_with(PROJECT_ID_PREFIX)
        && (entity_id.ends_with(PROJECT_OPENED_SUFFIX) || entity_id.ends_with(PROJECT_ROOT_SUFFIX));
    if project_record {
        return Some(INSTALLER_ACTOR);
    }
    if entity_id.starts_with("evaluation-start-") || is_machine_point_id(entity_id) {
        return Some("eval-machine");
    }
    if entity_id == A4_CUTOFF_ID {
        return Some(RETEST_ACTOR);
    }
    if entity_id == ORDER_EVIDENCE_ID {
        return Some(ORDER_ACTOR);
    }
    None
}

/// The command a reader runs, from inside a checkout, to register it as its
/// project's working copy - always with `--db`, so it registers into the
/// memory the printing process has open and never into a default one.
///
/// Lives here rather than in `ops` because `serve` and `mcp` print it too, and
/// neither can depend on `ops` (it depends on both of them);
/// `ops::install::register_command_for` is this same function.
pub fn register_command_for(db: Option<&Path>) -> String {
    format!("install{} --register-root --db \"{}\"", std::env::consts::EXE_SUFFIX, db_argument(db))
}

/// The full per-project install command, run from inside a checkout, with
/// `--db` for the same reason `register_command_for` carries it.
pub fn install_command_for(db: Option<&Path>) -> String {
    format!("install{} --db \"{}\"", std::env::consts::EXE_SUFFIX, db_argument(db))
}

/// The store path a printed command names, or a placeholder that says what
/// belongs there when the printing process has no file of its own open.
pub(super) fn db_argument(db: Option<&Path>) -> String {
    match db {
        Some(db) => db.display().to_string(),
        None => "<path to thor.db>".to_string(),
    }
}

/// Let a write through the fence, or refuse it. Returns the actor name the
/// event is stamped with.
///
/// Two grounds, both refused before anything is read or appended:
/// - a reserved actor name passed as a plain string (`refuse_reserved_actor`);
/// - an event on a reserved id (`reserved_id_owner`) by any other actor - a
///   `SystemActor` of the wrong name included.
///
/// Public so a write outside this module that appends an event on an item
/// (the mark writers in `serve::mark`) goes through the very same fence.
pub fn fence<'a>(store: &EventStore, actor: WriteActor<'a>, entity_id: &str) -> Result<&'a str, WriteError> {
    if let WriteActor::Named(name) = actor {
        refuse_reserved_actor(name).map_err(WriteError::Refused)?;
    }
    let name = actor.name();
    match reserved_id_owner(entity_id) {
        Some(owner) if owner != name => Err(WriteError::Refused(reserved_id_refusal(store, entity_id, owner))),
        _ => Ok(name),
    }
}

pub(super) fn reserved_id_refusal(store: &EventStore, entity_id: &str, owner: &str) -> Refusal {
    if owner == INSTALLER_ACTOR {
        Refusal {
            kind: Default::default(),
            problem: format!("this record is THOR's own registration of a project's working copy ('{entity_id}')"),
            fix: format!(
                "run {} from inside the checkout instead",
                register_command_for(store.path().as_deref())
            ),
        }
    } else if owner == ORDER_ACTOR {
        Refusal {
            kind: Default::default(),
            problem: format!("'{entity_id}' is THOR's own record of the tidy step, written only by `serve inventory` and `install --tidy` themselves"),
            fix: format!("do the tidy step of the first-session text; give your own item an id other than '{ORDER_EVIDENCE_ID}'"),
        }
    } else if owner == RETEST_ACTOR {
        Refusal {
            kind: Default::default(),
            problem: format!(
                "'{entity_id}' is THOR's own record of the A4 cutoff for old contains checks, written once by THOR's \
                 retest and never moved"
            ),
            fix: format!("give your own item an id other than '{A4_CUTOFF_ID}'"),
        }
    } else if is_machine_point_id(entity_id) {
        Refusal {
            kind: Default::default(),
            problem: format!("this open point is THOR's own ('{entity_id}'); it closes itself when its subject settles"),
            fix: format!(
                "leave it alone - settle the rules it names, or do what its own text says, and the next evaluation start closes it. Give your own item an id that does not begin with {}",
                MACHINE_POINT_PREFIXES.iter().map(|prefix| format!("'{prefix}'")).collect::<Vec<_>>().join(", ")
            ),
        }
    } else {
        Refusal {
            kind: Default::default(),
            problem: format!("'{entity_id}' is THOR's own record of an evaluation start, written only by THOR itself"),
            fix: "give your own item an id that does not begin with 'evaluation-start-'".to_string(),
        }
    }
}
