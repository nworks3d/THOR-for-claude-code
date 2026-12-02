use super::*;
use model::item::{Binding, Item, Kind, Severity, TargetKind};

mod attempt_marker;
mod check_path_dir;
mod classify;
mod command_guard;
mod conditional_reach;
mod content_guard;
mod dir_guard;
mod location_guard;
mod recovery;
mod requires_and_forbidden;
mod scoped_target_matches;
mod shell_comments;
mod staleness;

use command_guard::*;
use content_guard::*;
use dir_guard::*;
use location_guard::*;
