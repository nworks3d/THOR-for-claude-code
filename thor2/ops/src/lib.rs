//! The operational layer: replicating the log to a NAS/remote copy over HTTP
//! (`transport`), recording when that replication last succeeded
//! (`ship_state`), remembering when the off-site backup failed
//! (`backup_state`), draining a replica's captured writes back into the
//! authority (`drain`), installing THOR's hooks into an agent's settings file
//! (`install`) and git's own hooks directory (`githooks`), and a
//! plain-language health check over both plus the fact store (`health`).

pub mod backup_setup;
pub mod backup_state;
pub mod choices;
pub mod copy_filter;
pub mod copy_health;
pub mod copy_setup;
pub mod drain;
pub mod git_run;
pub mod githooks;
pub mod health;
pub mod install;
pub mod limited;
pub mod pull;
pub mod questionnaire;
pub mod ship_state;
pub mod text;
pub mod tidy;
pub mod transport;
pub mod uninstall;
