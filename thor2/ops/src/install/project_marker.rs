use super::*;

/// What happened to the project marker on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerOutcome {
    Written,
    AlreadyThere,
}

/// Write the marker that gives a folder its own memory scope.
///
/// Without one, everything a person stores while working in that folder lands
/// in the shared memory every project sees, and search there competes with
/// projects they were not asking about. THOR gets worse the more it is used,
/// which is the opposite of the promise.
///
/// A marker that already names a DIFFERENT key is refused. Re-scoping a
/// project silently would strand every fact already filed under the old key:
/// they stay in the store, they simply stop being served here, and nothing
/// says so.
pub fn write_project_marker(dir: &Path, key: &str) -> anyhow::Result<MarkerOutcome> {
    let key = key.trim();
    anyhow::ensure!(!key.is_empty(), "a project key cannot be blank");
    anyhow::ensure!(
        !key.contains('\n') && !key.contains('\r'),
        "a project key is one line, and {key:?} is not"
    );

    let marker = dir.join(serve::project::MARKER_FILE_NAME);
    if marker.exists() {
        let current = fs::read_to_string(&marker)?;
        let current = current.trim();
        anyhow::ensure!(
            current == key,
            "{} already scopes this folder to {current:?} - refusing to re-scope it to {key:?}, \
             which would strand every fact already filed under {current:?}",
            marker.display()
        );
        return Ok(MarkerOutcome::AlreadyThere);
    }

    serve::store_dir::write_always(&marker, format!("{key}\n"))?;
    Ok(MarkerOutcome::Written)
}

/// The id `record_project_opened` writes under for project `key` - one
/// record per project, forever. Only the installer may write any event on it
/// (`model::store::reserved_id_owner`), so no retract or revise from anywhere
/// else can tombstone it or move its working copy.
///
/// Ids in this store carry no character restriction of their own to derive
/// around: `model::gate::declare` validates an item's SHAPE (its bindings,
/// falsifier, text length, scope) but never its id, and `entity_id` is a
/// free-form SQLite TEXT column with no format constraint
/// (`core::event_store`'s schema). `key` itself is already constrained to a
/// single, non-blank line by every path that can produce it
/// (`serve::project::resolve_project`'s marker read and git-root basename;
/// `write_project_marker`'s own refusal of a `--project` value containing a
/// newline), so it is used exactly as given, with no separate normalisation
/// step to invent.
pub fn project_opened_record_id(key: &str) -> String {
    model::store::project_opened_id(key)
}

/// The record itself, pure: its exact id/kind/project/tags/text are
/// testable with no store at all. `today` is `YYYY-MM-DD`. `files` is how
/// many files the code read found; `None` for a registration that read no
/// code at all (`install --register-root`), whose text then says only that.
pub(crate) fn project_record(id: String, key: &str, files: Option<usize>, today: &str) -> model::item::Item {
    let text = match files {
        Some(files) => format!(
            "Project {key}: install read its code on {today} ({files} file(s)) so it can be \
             searched with search_code and kept fresh after a commit, a merge or pull, a rebase and a branch switch. Notes filed under '{key}' \
             belong to this repository."
        ),
        None => format!(
            "Project {key}: install registered its working copy on {today}. Notes filed under \
             '{key}' belong to this project (a code repository, or a plain topic folder that has no code to search)."
        ),
    };
    model::item::Item {
        id,
        kind: model::item::Kind::Report,
        text,
        bindings: Vec::new(),
        severity: None,
        project: Some(key.to_string()),
        tags: vec!["working-contract".to_string(), "project-record".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}
