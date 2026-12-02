use super::*;

/// Whether `item` is an evaluation report filing.
pub(crate) fn is_evaluation_report(item: &Item) -> bool {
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
pub(crate) fn refuse_a_filing_the_checker_would_not_count(item: &Item, checker_version: impl FnOnce() -> Option<String>) -> Result<(), String> {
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
pub(crate) static STARTED_UNIX: std::sync::OnceLock<i64> = std::sync::OnceLock::new();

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
pub(crate) fn installed_checker_version() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    serve::eval_filing::installed_checker_version(exe.parent()?)
}
