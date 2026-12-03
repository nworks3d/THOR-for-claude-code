use super::*;

const BARE_ROLE_NAMES: &[&str] = &["main", "mod", "lib", "index", "test", "util"];

/// A bare (unqualified - no directory component) file name whose stem is a
/// generic role every project has one of. "src/main.rs" is not bare (the
/// directory makes it distinct); a lone "main.rs" is, because it matches
/// every project's entry point.
pub(crate) fn is_bare_role_name(normalized_value: &str) -> bool {
    if normalized_value.contains('/') {
        return false;
    }
    let stem = normalized_value.split('.').next().unwrap_or(normalized_value);
    BARE_ROLE_NAMES.contains(&stem)
}

thread_local! {
    /// The registered folder of the project the item being judged belongs to, set by
    /// `with_project_root` around a gate call that has a store to ask.
    static PROJECT_ROOT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` (a call into this gate) knowing the folder the item's project is
/// registered at: a bare file name that exists at the top of that folder is then
/// a precise anchor, not a name "every project has".
pub fn with_project_root<R>(root: Option<std::path::PathBuf>, f: impl FnOnce() -> R) -> R {
    let before = PROJECT_ROOT.with(|cell| cell.replace(root));
    let out = f();
    PROJECT_ROOT.with(|cell| cell.replace(before));
    out
}

/// Whether `value` (no folder part) names a file at the top of the project's
/// registered folder, when this gate call knows one.
fn exists_at_project_root(value: &str) -> bool {
    let name = value.trim().replace('\\', "/");
    let name = name.trim_start_matches("./");
    if name.is_empty() || name.contains('/') {
        return false;
    }
    PROJECT_ROOT.with(|cell| cell.borrow().as_ref().is_some_and(|root| root.join(name).is_file()))
}

/// The `Host` counterpart to `BARE_ROLE_NAMES`: every machine resolves
/// "localhost" to itself, and "0.0.0.0" is the networking convention for
/// "every interface" - both name no machine in particular, so a binding on
/// either matches every environment the same way a bare role name matches
/// every project.
const BARE_HOST_NAMES: &[&str] = &["localhost", "0.0.0.0"];

fn is_bare_host_name(normalized_value: &str) -> bool {
    BARE_HOST_NAMES.contains(&normalized_value)
}

/// Parse a raw action name into a `Moment` binding. Refuses an unknown name
/// with the full closed vocabulary to use instead (refusal ground 5).
pub fn parse_moment(name: &str) -> Result<Binding, Refusal> {
    match name.parse::<Action>() {
        Ok(action) => Ok(Binding::Moment(action)),
        Err(_) => Err(Refusal::new(
            format!("'{name}' is not a known action"),
            format!("use one of the known actions: {}", Action::known_names_sorted().join(", ")),
        )),
    }
}

pub(crate) fn check_target_binding(kind: TargetKind, value: &str) -> Result<(), Refusal> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(Refusal::new(
            "a Target binding has an empty or whitespace-only value",
            "give the binding the exact value it must match, or drop the binding entirely",
        )
        .of_kind(RefusalKind::TargetEmptyValue));
    }
    // '?' is a glob wildcard for a path/symbol/command/project, but ordinary
    // syntax for a Route (a query string, e.g. "/admin/orders/:id?preview=1")
    // - measured on the real 55 http-route items this migration parked: 2 of
    // them carry a literal '?' and neither is a wildcard. '*' keeps meaning
    // "matches everything" for every kind, Route included (an Express-style
    // catch-all route really is spelled with one).
    if trimmed.contains('*') || (kind != TargetKind::Route && trimmed.contains('?')) {
        return Err(Refusal::new(
            format!("the Target value '{trimmed}' contains a glob wildcard, so it matches everything"),
            "name the exact path, symbol, command or project instead of a glob pattern",
        )
        .of_kind(RefusalKind::TargetGlobWildcard));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(Refusal::new(
            format!("the Target value '{trimmed}' names the current or parent directory, so it matches everything"),
            "name the exact path this binding must match, not '.' or '..'",
        )
        .of_kind(RefusalKind::TargetDotOrDotdot));
    }
    let normalized_value = normalize_target(trimmed);
    if kind == TargetKind::Path && is_bare_role_name(&normalized_value) && !exists_at_project_root(trimmed) {
        return Err(Refusal::new(
            format!(
                "'{trimmed}' is a bare role name (main, mod, lib, index, test, util) - every project has one, so it matches everything, and it is not a file at the top of this project's own folder"
            ),
            "name the file with the folder it sits in (for example src/main.py). For a file at the top of the project's folder, write just its name once the project's folder is registered and the file is there: it is then read as that one file",
        )
        .of_kind(RefusalKind::TargetBareRoleName));
    }
    // GROUND 11 (CONTINUED): the same rot ground 11 refuses in an item's
    // text is worse in a Target value, because the anchor is what decides
    // whether the item ever fires at all - a Path/Dir value carrying a line
    // number can never match a real file path, so the item would stay
    // silent forever. Measured on the real store: an item anchored to
    // "thor/src/courier.rs:716". Reuses `find_line_number_reference` (never
    // a second recogniser) on `trimmed`, not `normalized_value`:
    // `normalize_target` lowercases the value, which would silently break
    // the "L93" form's capital-L match - exactly why the text-level check
    // above also reads `item.text` directly rather than a normalised copy
    // of it. Symbol, Command, Project, Route and Host are deliberately left
    // alone: a colon-and-digits value is ordinary syntax there (a host:port
    // or a port-bearing command, for instance), never a line number.
    if matches!(kind, TargetKind::Path | TargetKind::Dir) {
        if let Some(reference) = find_line_number_reference(trimmed) {
            return Err(Refusal::new(
                format!(
                    "the Target value '{trimmed}' carries a line-number reference ('{reference}') - a target carrying a line number can never match a real path, so this item would never fire"
                ),
                "anchor the file itself, and put the location in the text instead, as a symbol or a short quoted string",
            ));
        }
    }
    // GROUND 16: a Path/Dir target whose VALUE has one of three shapes can
    // never match a real file or directory, decided lexically - never by
    // touching the filesystem (see `crate::anchor_shape::unmatchable`, the
    // one place this decision is made; `serve/examples/stale_anchors.rs`'s
    // own read-only census sorts a non-resolving anchor into the same
    // buckets, among others, for its report). A census of the real store
    // found 29 anchors exactly this shape - 19 web routes stored as a
    // Path, 6 values that are not paths at all, 4 unexpanded
    // environment-variable templates - each one silent forever, because
    // nothing told whoever wrote it. Gated to Path/Dir for the same reason
    // ground 11 (continued) is: a leading slash or a bare word is ordinary
    // syntax for a Route/Host/Command/Symbol/Project, never a sign of rot
    // there - a Route value is SUPPOSED to start with a slash, and a
    // Command or Symbol is routinely a bare word.
    //
    // `BareWord` is further narrowed to `Path` alone, never `Dir`: a
    // directory has no "file extension" to begin with, so a bare,
    // unqualified directory name is the ORDINARY way to write a real
    // anchor, not a sign it is wrong - this store already anchors real
    // rules to bare directory names ("frozen", "node_modules", ".git",
    // measured across `serve`'s own real fixtures). Refusing that shape
    // would trade a silent non-firer for a wrongly refused legitimate
    // anchor, which is the one trade this ground must never make.
    // `EnvTemplate` and `Route` carry no such exception: an unexpanded
    // template or a route shape is exactly as wrong for a directory as it
    // is for a file.
    if matches!(kind, TargetKind::Path | TargetKind::Dir) {
        let shape = anchor_shape::unmatchable(trimmed)
            .filter(|shape| kind == TargetKind::Path || *shape != UnmatchableAnchor::BareWord);
        if let Some(shape) = shape {
            let (problem, fix) = match shape {
                UnmatchableAnchor::EnvTemplate => (
                    format!(
                        "the Target value '{trimmed}' contains an environment-variable template, which is never expanded on disk, so a Path/Dir target can never match it"
                    ),
                    "anchor the exact expanded file or command the fact is really about, not an unexpanded template".to_string(),
                ),
                UnmatchableAnchor::Route => (
                    format!(
                        "the Target value '{trimmed}' has the shape of a web route (a single leading slash, no further separator), so a Path/Dir target can never match it"
                    ),
                    "bind this as Target kind Route instead of Path/Dir - route is a target kind this store already has".to_string(),
                ),
                UnmatchableAnchor::BareWord => (
                    format!(
                        "the Target value '{trimmed}' has no path separator and no file extension, so it does not name a real file"
                    ),
                    "anchor the exact file or command the fact is really about, qualified with at least a directory or an extension".to_string(),
                ),
            };
            return Err(Refusal::new(problem, fix));
        }
    }
    if kind == TargetKind::Host && is_bare_host_name(&normalized_value) {
        return Err(Refusal::new(
            format!(
                "'{trimmed}' is a bare host name (localhost, 0.0.0.0) - every environment has one, so it matches everything"
            ),
            "name the exact hostname this binding must match, not a generic loopback or all-interfaces name",
        )
        .of_kind(RefusalKind::TargetBareHostName));
    }
    if kind == TargetKind::Route && normalized_value == "/" {
        return Err(Refusal::new(
            "the Route value '/' is the root path, so it matches every route under it",
            "name the exact route this binding must match, not the bare root '/'",
        )
        .of_kind(RefusalKind::TargetRootRoute));
    }
    Ok(())
}

/// GROUNDS 13/14 for a `Check::PathExists`/`Contains`/`Absent`/`AbsentAll`
/// (see `declare`): an empty path names nothing to check, and a glob
/// character in it means it does not name one exact file - a `Check` is
/// deliberately narrower than a Target binding (see `Check`'s own doc
/// comment: "no globs"), so this does not reuse `check_target_binding`
/// above. The path is trimmed before the emptiness check, the same as
/// `check_target_binding` does for a Target value, because a path made only
/// of whitespace can never name a real file either way. Never called for
/// `Forbidden`, the one form with no path at all - see `check_check` below.
pub(crate) fn check_path(path: &str) -> Result<(), Refusal> {
    if path.trim().is_empty() {
        return Err(Refusal::new(
            "a check has an empty or whitespace-only path",
            "name the exact file this check must look at, or drop the check entirely",
        ));
    }
    if path.contains('*') || path.contains('?') {
        return Err(Refusal::new(
            format!("the check path '{path}' contains a glob wildcard, so it does not name one exact file"),
            "name the exact file this check must look at instead of a glob pattern",
        )
        .of_kind(RefusalKind::TargetGlobWildcard));
    }
    // GROUND 26: a check_path naming one of the filesystem's own root-level
    // directories is too broad to mean anything, the identical judgement
    // `check_target_binding` already makes for a `Dir` Target value (see
    // `anchor_shape::is_a_root_directory`, reused here rather than a second,
    // independently maintained list). Applies to every path-carrying form,
    // `PathExists` included: since `Contains`/`Absent`/`AbsentAll` now accept
    // a directory as well as a file (see `Check::Absent`'s own doc comment),
    // this is the one place, at write time, that can refuse the shape
    // lexically, with no filesystem to resolve against - it catches an
    // absolute spelling like "/tmp" outright; a RELATIVE directory that only
    // resolves to something this broad (a bare "." naming the whole
    // checkout) is a known, narrower gap - see this project's own report on
    // this change for why it is flagged rather than guessed at here.
    if anchor_shape::is_a_root_directory(path.trim()) {
        return Err(Refusal::new(
            format!("the check path '{path}' is one of the filesystem's own root-level directories"),
            "name the exact file, or the specific project directory, this check must look at - never a system-wide root",
        ));
    }
    Ok(())
}

/// The write-time counterpart to `check_path` above for the one thing a pure,
/// root-less validator cannot decide: whether a check_path a caller means to
/// use as a DIRECTORY (see `Check::Absent`'s own doc comment on the two
/// shapes one path can carry) actually resolves to a real, existing,
/// non-root-level one. `check_path`/`check_check`/`declare` stay pure on
/// purpose (no filesystem, no root - see `proves_something`'s own doc
/// comment: "declare is pure and has no filesystem root to resolve
/// against"), so this lives beside them rather than inside them, callable
/// only where a root is actually available - `store::declare_in` is that
/// caller today (see its own doc comment on the neighbourhood toll, the
/// identical shape: a check needing a root simply does not run without one).
///
/// Three outcomes, proven directly below rather than inferred from
/// `declare_in`'s own narrower use of this (see that function's doc comment
/// for exactly when it calls this and why it only ever exercises two of the
/// three):
///   - `path`, resolved against `root`, is a real, existing directory that is
///     not one of the filesystem's own roots: accepted.
///   - it does not exist there at all: refused - unlike an ordinary FILE
///     check_path (which may legitimately name something not written yet;
///     see the `deliberate-anchor` tag `store::archive` already honours for
///     that pattern), a directory this check is meant to scan cannot mean
///     anything before it exists, so a typo is caught here instead of
///     silently producing a check that can only ever report `CannotRun`.
///   - it resolves to one of `anchor_shape::is_a_root_directory`'s own closed
///     list: refused, the same judgement `check_path` above already makes
///     lexically, reproven here against the real, resolved path rather than
///     the raw string, for a check_path that only becomes root-like once
///     `root` is joined onto it.
pub fn check_dir_check_path_exists(path: &str, root: &Path) -> Result<(), Refusal> {
    // Cheap and lexical first, exactly the order `check_path` above already
    // keeps between its own glob check and this same judgement: a root-level
    // directory is refused on its spelling alone, before anything touches
    // the filesystem. This ordering is not just style here - resolving an
    // ABSOLUTE value like "/tmp" against `root` on Windows does not join it
    // as a subdirectory at all (`Path::join` on an absolute or root-anchored
    // path replaces everything but `root`'s own drive prefix, the identical
    // footgun `check::resolve_within_root`'s own doc comment describes), so
    // checking existence first would answer "does not exist" for entirely
    // the wrong path, never reaching this judgement at all.
    if anchor_shape::is_a_root_directory(path.trim()) {
        return Err(Refusal::new(
            format!("'{path}' is one of the filesystem's own root-level directories"),
            "name the specific project directory this check must look at - never a system-wide root",
        ));
    }
    let resolved = root.join(path);
    if !resolved.is_dir() {
        return Err(Refusal::new(
            format!("the directory '{path}' does not exist in this checkout"),
            "create the directory first, or correct the path if this was a typo - a directory check_path has to be there to mean anything",
        ));
    }
    Ok(())
}

/// Every `Action` variant nothing in `serve`'s real runtime path ever
/// produces, so a Moment binding to one is silent forever.
///
/// `intent::from_command`/`from_path` cover the rest between them (see
/// their own doc comments for exactly which), and `serve/src/bin/serve/moments.rs`'s
/// hook adds `Remember` explicitly (`is_remember_moment`). `intent::
/// from_draft` is the one producer with NO caller anywhere in `serve`
/// outside its own tests - confirmed by reading the whole workspace for
/// `from_draft`, not assumed - so the two actions it alone would ever
/// produce, `Answer` and `ClaimDone`, are schema-valid and utterly silent:
/// the memory accepts a Moment binding to either one, and the owner
/// believes the rule is live.
///
/// `model` cannot see `serve`'s call graph to prove this for itself - this
/// list is a STATEMENT about that graph, kept here because the write gate is
/// the one place cheap enough to check on every write. It must be kept in
/// step by hand if `serve` ever grows a caller for `from_draft`, or loses
/// one for `from_command`/`from_path`.
pub(crate) const DEAD_MOMENTS: &[Action] = &[Action::Answer, Action::ClaimDone];

/// `pub`: `ops::health`'s own doctor line (listing live items whose ONLY
/// bindings are dead moments, so the owner can re-bind what the write gate
/// only ever protects going forward) reads this SAME definition rather than
/// keeping its own copy of the list - one decision, never two that could
/// silently drift apart.
pub fn is_dead_moment(action: Action) -> bool {
    DEAD_MOMENTS.contains(&action)
}

/// A costly or irreversible Rule/Orientation whose every binding is a
/// project name. A project binding reaches only a prompt in which the owner
/// types that name (`serve::prompt`); `serve::input` never offers one at a
/// tool call and session start serves `Always` alone. So such an item never
/// guards the call it is about.
///
/// `pub` for the same reason `is_dead_moment` is: doctor's own line counting
/// what is already stored reads this one definition, never its own copy.
pub fn is_weighted_project_only(item: &Item) -> bool {
    item.kind.can_fire()
        && matches!(item.severity, Some(Severity::Irreversible | Severity::Costly))
        && !item.bindings.is_empty()
        && item.bindings.iter().all(|b| matches!(b, Binding::Target { kind: TargetKind::Project, .. }))
}

/// A Rule/Orientation with no binding at all: it can never fire. The gate
/// refuses a new one; doctor counts the ones stored before that.
pub fn is_unbound(item: &Item) -> bool {
    item.kind.can_fire() && item.bindings.is_empty()
}
