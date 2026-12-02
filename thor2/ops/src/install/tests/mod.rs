use super::*;

mod eval_command;
mod hooks;
mod project_marker;
mod seeding;
mod seeding_retry;
mod starter_pack;
mod store_and_rulebook;
mod tool_server;

/// Today, as `YYYY-MM-DD` - the same derivation `register_root` makes
/// from the one clock this workspace shares (`serve::time::now_iso8601`).
fn today_ymd() -> String {
    serve::time::now_iso8601().chars().take(10).collect()
}

fn server_args(db: &str) -> Vec<String> {
    vec!["--db".to_string(), db.to_string()]
}
