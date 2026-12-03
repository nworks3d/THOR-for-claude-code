use super::*;

mod check_rows_json;
mod copy_mode;
mod crowding_debt;
mod decay_notice;
mod evaluation_debt;
mod hook_actor_and_no_record;
mod hook_preflight;
mod hook_verdicts;
mod line_for_the_person;
mod panic_place;
mod prose_marking;
mod remember_moment;
mod resolve_session_id;
mod search_explain;
mod setup_debt;
mod stop_transcript;
mod subagent_detection;
mod unreadable_memory;
mod valid_actor_label;

/// A checkout the way `project::resolve_project` recognises one, holding
/// one file, plus a store on disk beside it.
fn checkout(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(name);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("guarded.rs"), "fn kept() {}\n").unwrap();
    (dir, root)
}
