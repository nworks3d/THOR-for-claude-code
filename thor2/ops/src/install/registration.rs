use super::*;

// ------------------------------------------------ the registered working copy
//
// WHY A PROJECT HAS ONE REGISTERED CHECKOUT (A2, Z3). A rule's file check is
// only worth trusting when it is tried against the project's real checkout -
// and "real" was whatever folder the session happened to run in, so a second
// copy with a planted line could prove anything. The installer now records,
// once, where the project's checkout lives (`model::store`'s trailing
// `"root"` key on the project record, installer events only), and a second
// copy can never take that over: a registration moves only when the folder it
// names is gone.

/// What `register_root` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// The project had no record yet: it now has one, carrying this checkout.
    Created { root: String },
    /// The record existed without a working copy: it now carries this one.
    Registered { root: String },
    /// The project's record was retracted before this build, so the working
    /// copy is registered on a record of its own
    /// (`model::store::project_root_id`).
    CreatedUnderRootRecord { root: String },
    /// This checkout is already the registered one: nothing was written.
    AlreadyHere { root: String },
    /// The registered folder no longer exists, so the registration moved here.
    Moved { from: String, to: String },
}

/// Why `register_root` wrote nothing. `Display` is the exact line printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterRefusal {
    /// The folder is neither inside a git checkout nor a marked topic folder.
    NotACheckout { cwd: String },
    /// The folder is far too broad to be one topic: the home folder, Desktop,
    /// Documents, Downloads or a whole drive (`what` names which, for the
    /// person). Everything a person ever does there would land in one memory.
    /// `has_memory` is true when an earlier install already put a memory there.
    TooBroad { cwd: String, what: String, has_memory: bool },
    /// The registered folder still exists and is still a checkout of this
    /// project: a second copy.
    StillACheckout { key: String, old: String },
    /// The registered folder still exists but no longer resolves to this
    /// project - editing its marker is not a move (D3).
    StillExists { key: String, old: String },
    /// The top of this checkout resolves to another project, or to none.
    ResolvesElsewhere { key: String, root: String, resolved: Option<String> },
    /// The store could not be read or written.
    Store(String),
}

impl std::fmt::Display for RegisterRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegisterRefusal::NotACheckout { cwd } => write!(
                f,
                "REFUSED: {cwd} is not set up as a topic folder yet. The assistant runs the installer from INSIDE the folder for the topic \
                 with --topic added (no git or code needed). Nothing was changed."
            ),
            RegisterRefusal::TooBroad { cwd, what, has_memory: false } => write!(
                f,
                "REFUSED: {cwd} is your {what}, which is too broad to be one topic. Make a \
                 folder for just one subject (for example 'Kitchen renovation') and the assistant runs this again \
                 from inside it. Nothing was changed."
            ),
            RegisterRefusal::TooBroad { cwd, what, has_memory: true } => write!(
                f,
                "REFUSED: {cwd} is your {what}, which is too broad to be one topic, yet an earlier install gave it a \
                 memory of its own (the hidden file .thor-project in it). It was not taken over. Folders inside it \
                 can have their own memory: make a folder for just one subject (for example 'Kitchen renovation') \
                 and the assistant runs this again from inside it. To end the broad memory, remove that hidden file; \
                 the notes already filed under it stay. Nothing was changed."
            ),
            RegisterRefusal::StillACheckout { key, old } => write!(
                f,
                "REFUSED: '{key}' is registered at {old}, which is still a checkout of it - a second copy cannot take \
                 over its registration. Nothing was changed."
            ),
            RegisterRefusal::StillExists { key, old } => write!(
                f,
                "REFUSED: '{key}' is registered at {old}, which still exists. Moving a registration is the owner's \
                 call: if the project really moved, the owner removes or renames the old folder, then runs this \
                 again. Nothing was changed."
            ),
            RegisterRefusal::ResolvesElsewhere { key, root, resolved } => {
                let resolved = match resolved {
                    Some(other) => format!("project '{other}'"),
                    None => "no project".to_string(),
                };
                write!(
                    f,
                    "REFUSED: the checkout at {root} resolves to {resolved}, not '{key}' - run this from inside a \
                     checkout of '{key}' (its .thor-project marker, or else its folder name, is what names it). \
                     Nothing was changed."
                )
            }
            RegisterRefusal::Store(e) => write!(f, "REFUSED: the memory could not be read or written: {e}. Nothing was changed."),
        }
    }
}

impl std::error::Error for RegisterRefusal {}

/// A folder path the way a registration stores it: forward slashes, no
/// trailing slash. Never through `std::fs::canonicalize`, which on Windows
/// prefixes `\\?\` and would make the same folder compare unequal.
pub(crate) fn root_string(path: &Path) -> String {
    let s = path.display().to_string().replace('\\', "/");
    match s.strip_suffix('/') {
        Some(stripped) if !stripped.is_empty() && !stripped.ends_with(':') => stripped.to_string(),
        _ => s,
    }
}

/// Whether two registered folder paths name the same folder: separators
/// already equal (`root_string`), and on Windows compared without regard to
/// case, the way the filesystem itself compares them.
pub(crate) fn same_root(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// The folder a registration records for `cwd`: the top of the git checkout it
/// sits in, else the top of the marked topic folder it sits in (a plain folder
/// with a `.thor-project` file and no git above it). `None` for any other
/// folder.
pub(crate) fn registration_top(cwd: &Path) -> Option<PathBuf> {
    serve::project::git_root(cwd).or_else(|| serve::project::plain_root(cwd))
}

/// The name a plain folder gets as a topic: its own folder name. Refused for
/// the home folder and for a drive root, which are far too broad to be one
/// topic (everything a person ever does there would share one memory).
pub fn topic_folder_name(dir: &Path) -> Result<String, RegisterRefusal> {
    let too_broad = |has_memory: bool| {
        let what = match serve::claude_dirs::home_dir().and_then(|home| serve::inventory::broad_place(&home, dir)) {
            Some(what) if what == "drive root" => "whole drive".to_string(),
            Some(what) if what == "home folder" => "whole home folder".to_string(),
            Some(what) => format!("{what} folder"),
            None => "whole home folder or a whole drive".to_string(),
        };
        RegisterRefusal::TooBroad { cwd: root_string(dir), what, has_memory }
    };
    if serve::claude_dirs::home_dir().is_some_and(|home| serve::inventory::broad_place(&home, dir).is_some()) {
        return Err(too_broad(dir.join(".thor-project").is_file()));
    }
    dir.file_name().and_then(|n| n.to_str()).map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).ok_or_else(|| too_broad(false))
}

/// The topic a plain folder is, or would become: the folder that carries (or
/// will carry) the `.thor-project` marker, and the key it holds. Run from a
/// subfolder of an existing topic, it is the topic's own top. A folder with no
/// marker yet is named after itself, except the home folder and a drive root,
/// which are far too broad (`ops::install::topic_folder_name`).
pub fn topic_of(here: &Path) -> Result<(PathBuf, String), RegisterRefusal> {
    let dir = serve::project::plain_root(here).unwrap_or_else(|| here.to_path_buf());
    // A broad folder that an earlier install marked is reported, never adopted.
    if model::checkout::is_too_broad_folder(&dir) {
        topic_folder_name(&dir)?;
    }
    let key = match serve::project::resolve_project(&dir) {
        Some(key) => key,
        None => topic_folder_name(&dir)?,
    };
    Ok((dir, key))
}

/// What a registration of a checkout would do, decided before anything is
/// written.
pub(crate) enum Plan {
    /// Nothing is registered for the project yet: first come.
    First,
    /// This checkout is already the registered one.
    AlreadyHere,
    /// The registered folder is gone: the registration moves here.
    MoveFrom(String),
}

/// The plan for registering `root` as `key`'s working copy, or the refusal.
/// A registered folder that still exists is never taken over (D3), whether
/// it still resolves to `key` or not: editing a marker is not a move.
pub(crate) fn registration_plan(
    root: &str,
    key: &str,
    existing: Option<&model::store::RootRegistration>,
) -> Result<Plan, RegisterRefusal> {
    let Some(existing) = existing else { return Ok(Plan::First) };
    let old = PathBuf::from(&existing.root);
    let old_text = root_string(&old);
    if same_root(&old_text, root) {
        return Ok(Plan::AlreadyHere);
    }
    if old.exists() {
        return Err(if serve::project::resolve_project(&old).is_some_and(|r| serve::project::same_project_name(&r, key)) {
            RegisterRefusal::StillACheckout { key: key.to_string(), old: old_text }
        } else {
            RegisterRefusal::StillExists { key: key.to_string(), old: old_text }
        });
    }
    Ok(Plan::MoveFrom(old_text))
}

/// Refuse, BEFORE anything is written anywhere (settings, marker, code index,
/// store), a per-project install from a folder whose project is already
/// registered at another folder that still exists. `Ok` when there is nothing
/// to protect: no store yet, no git checkout here, or no registration that
/// this folder would take over.
pub fn check_registration(db: &Path, cwd: &Path, key: &str) -> Result<(), RegisterRefusal> {
    if !db.exists() {
        return Ok(());
    }
    let Some(top) = registration_top(cwd) else { return Ok(()) };
    check_registration_at(db, &top, key)
}

/// `check_registration` for a folder that is already known to be the top of
/// its project - a plain folder about to become a topic has no marker yet, so
/// `registration_top` cannot find it from the folder alone.
pub fn check_registration_at(db: &Path, top: &Path, key: &str) -> Result<(), RegisterRefusal> {
    if !db.exists() {
        return Ok(());
    }
    let store = EventStore::open_existing(db).map_err(|e| RegisterRefusal::Store(e.to_string()))?;
    let existing = own_registration(&store, key, false);
    registration_plan(&root_string(top), key, existing.as_ref()).map(|_| ())
}

/// The registration of `key` that belongs to THIS machine
/// (`model::machine::current_machine_id`): one written for it, else - when
/// `per_machine` is false - an ordinary one (no machine id, the main
/// machine's). A registration made for another machine is never this
/// machine's, so it is neither refused against nor moved. With no machine ids
/// anywhere this is the newest registration, exactly as before.
pub(crate) fn own_registration(store: &EventStore, key: &str, per_machine: bool) -> Option<model::store::RootRegistration> {
    let me = model::machine::current_machine_id();
    let all = model::store::root_registrations(store, key);
    let tagged = all.iter().rev().find(|r| r.machine.as_deref() == Some(me.as_str()));
    let plain = all.iter().rev().find(|r| r.machine.is_none());
    tagged.or(if per_machine { None } else { plain }).cloned()
}

/// Register the checkout `cwd` sits in as project `key`'s working copy - the
/// one function both entry points use: the per-project install
/// (`record_project_opened`) and `install --register-root`.
///
/// The registered folder is the top of the checkout (`git_root(cwd)`), and it
/// must resolve to `key`. Then:
/// - no record yet: the record is created carrying the root (`files` names
///   how much code was read, `None` when none was);
/// - a record without a root: one `fact_revised` by the installer adds it;
/// - a record retracted before this build: `project-<key>-root-by-install`
///   carries it instead;
/// - the same root: nothing is written;
/// - another root that no longer exists: moved;
/// - another root that still exists: refused (`registration_plan`).
pub fn register_root(
    store: &mut EventStore,
    cwd: &Path,
    key: &str,
    files: Option<usize>,
) -> Result<RegisterOutcome, RegisterRefusal> {
    register_root_for(store, cwd, key, files, false)
}

/// `register_root`, optionally for THIS machine only (`per_machine`, the
/// opt-in for a project checked out on two machines at different paths): the
/// registration is tagged with the machine id and an ordinary registration
/// (another machine's) is neither refused against nor moved. A second
/// checkout on this same machine is refused exactly as without the flag. A
/// machine that already has a tagged registration keeps writing tagged ones.
pub fn register_root_for(
    store: &mut EventStore,
    cwd: &Path,
    key: &str,
    files: Option<usize>,
    per_machine: bool,
) -> Result<RegisterOutcome, RegisterRefusal> {
    let Some(top) = registration_top(cwd) else {
        return Err(RegisterRefusal::NotACheckout { cwd: root_string(cwd) });
    };
    let root = root_string(&top);
    let resolved = serve::project::resolve_project(&top);
    // The same project spelled another way (case, spaces, hyphens) is still it.
    if !resolved.as_deref().is_some_and(|r| serve::project::same_project_name(r, key)) {
        return Err(RegisterRefusal::ResolvesElsewhere { key: key.to_string(), root, resolved });
    }
    let existing = own_registration(store, key, per_machine);
    let plan = registration_plan(&root, key, existing.as_ref())?;
    let machine = (per_machine || existing.as_ref().is_some_and(|r| r.machine.is_some()))
        .then(model::machine::current_machine_id);
    write_registration(store, key, files, root, plan, machine.as_deref())
}

/// Register `root` as `key`'s working copy FOR THE MACHINE `machine_id`, on
/// the main machine, without looking at the folder (it lives on the other
/// machine): the route a laptop's registration takes, because the log has
/// one writer. The same path again writes nothing; another path replaces the
/// machine's old one - the owner named it, and this machine cannot see the
/// other's disk.
pub fn register_root_remote(
    store: &mut EventStore,
    key: &str,
    root: &str,
    machine_id: &str,
) -> Result<RegisterOutcome, RegisterRefusal> {
    let root = root_string(Path::new(root));
    let existing = model::store::root_registrations(store, key)
        .into_iter()
        .rev()
        .find(|r| r.machine.as_deref() == Some(machine_id));
    let plan = match existing {
        None => Plan::First,
        Some(old) if same_root(&root_string(Path::new(&old.root)), &root) => Plan::AlreadyHere,
        Some(old) => Plan::MoveFrom(root_string(Path::new(&old.root))),
    };
    write_registration(store, key, None, root, plan, Some(machine_id))
}

pub(crate) fn write_registration(
    store: &mut EventStore,
    key: &str,
    files: Option<usize>,
    root: String,
    plan: Plan,
    machine: Option<&str>,
) -> Result<RegisterOutcome, RegisterRefusal> {
    let at = serve::time::now_iso8601();
    let store_err = |e: model::store::WriteError| RegisterRefusal::Store(e.to_string());
    match plan {
        Plan::AlreadyHere => return Ok(RegisterOutcome::AlreadyHere { root }),
        Plan::MoveFrom(from) => {
            let id = model::store::root_registrations(store, key)
                .pop()
                .map(|r| r.id)
                .unwrap_or_else(|| project_opened_record_id(key));
            model::store::revise_project_root_for(store, &id, &root, &at, machine, installer()).map_err(store_err)?;
            return Ok(RegisterOutcome::Moved { from, to: root });
        }
        Plan::First => {}
    }
    let today: String = at.chars().take(10).collect();
    let opened = project_opened_record_id(key);
    match model::store::show(store, &opened) {
        Err(model::store::ReadError::NotFound(_)) => {
            let item = project_record(opened, key, files, &today);
            model::store::declare_project_record_for(store, &item, &root, &at, machine, installer()).map_err(store_err)?;
            Ok(RegisterOutcome::Created { root })
        }
        Ok(_) => {
            model::store::revise_project_root_for(store, &opened, &root, &at, machine, installer()).map_err(store_err)?;
            Ok(RegisterOutcome::Registered { root })
        }
        Err(model::store::ReadError::Retracted(_)) => {
            let fallback = model::store::project_root_id(key);
            match model::store::show(store, &fallback) {
                Err(model::store::ReadError::NotFound(_)) => {
                    let item = project_record(fallback, key, files, &today);
                    model::store::declare_project_record_for(store, &item, &root, &at, machine, installer()).map_err(store_err)?;
                    Ok(RegisterOutcome::CreatedUnderRootRecord { root })
                }
                Ok(_) => {
                    model::store::revise_project_root_for(store, &fallback, &root, &at, machine, installer()).map_err(store_err)?;
                    Ok(RegisterOutcome::Registered { root })
                }
                Err(e) => Err(RegisterRefusal::Store(e.to_string())),
            }
        }
        Err(e) => Err(RegisterRefusal::Store(e.to_string())),
    }
}

/// Record, in the memory itself, that this project's code was read - and
/// register the checkout it was read from as the project's working copy
/// (`register_root`). This closes the gap `mcp::refuse_a_new_collection`
/// otherwise leaves open.
///
/// Why: `build_project_index` (above) reads a project's
/// code into its own sidecar, under project name `key`, but never told the
/// MAIN store that name was open. The write gate's own collection check
/// (`mcp::refuse_a_new_collection`, `mcp/src/collections.rs`) passes a project only
/// when a `.thor-project` marker names it or the scope catalogue
/// (`serve::lookup::catalog`, built from LIVE items in the main store)
/// already lists it - and the code index is a sidecar that catalogue never
/// reads. So the very first well-formed note filed under a freshly-installed
/// project (plain `install`, no `--project`, so no marker either) was
/// refused as an unknown collection, pointed at `install --project <name>` -
/// advice that is stale now that plain `install` already reads the code
/// under the folder's own name.
///
/// One live `Report` scoped to `key` is enough to close it: `catalog()`
/// already counts a `Report` toward its own `project` field (see
/// `serve::lookup::catalog`'s `Kind::Report | Kind::Chunk` arm), so nothing
/// about the gate itself needs to change once this exists.
///
/// IDEMPOTENT. A second run from the same checkout writes nothing
/// (`RegisterOutcome::AlreadyHere`); a record that already exists keeps its
/// text, and only gains the working copy it did not carry yet.
pub fn record_project_opened(
    db: &Path,
    cwd: &Path,
    key: &str,
    files: usize,
) -> Result<RegisterOutcome, RegisterRefusal> {
    let mut store = EventStore::new(db).map_err(|e| RegisterRefusal::Store(e.to_string()))?;
    register_root(&mut store, cwd, key, Some(files))
}

/// `record_project_opened` for a plain topic folder: no code was read, so the
/// record says only that the folder was registered.
pub fn record_topic_opened(db: &Path, cwd: &Path, key: &str) -> Result<RegisterOutcome, RegisterRefusal> {
    let mut store = EventStore::new(db).map_err(|e| RegisterRefusal::Store(e.to_string()))?;
    register_root(&mut store, cwd, key, None)
}
