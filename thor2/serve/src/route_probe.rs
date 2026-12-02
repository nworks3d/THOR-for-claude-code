//! THE ROUTE PROBE (item 71): a rule bound to one route of a capability is
//! silent on another. `fusion-geen-nieuwe-bodies-maken` was bound to an MCP
//! tool and to the host `127.0.0.1:27182`; a PowerShell script that talked to
//! the same host never reached it, because the host sat inside the script
//! file and the command line named no host.
//!
//! WHAT THIS DOES. For every live rule bound to a host (and every rule bound
//! to a tool by name, with the hosts its own text names and the tool's own
//! name), it looks through the 30-day record of real calls (`corpus`) for the
//! two kinds of call that are a route to that host or tool the rule's bindings
//! never reached: a shell call that EXECUTES a script file that names it, and a
//! Write or Edit that PUTS it into a script file. The script's content is read
//! from the disk the way the hook reads it (`script_routes`, with a deadline),
//! and from the Write and Edit calls on record (matched by full path) when the
//! script is gone. Each gap says whether the hook's look-through already
//! reaches it. It names such a rule with an example call and the `revise` that
//! adds a binding for that script (its folder, when the gate would refuse the
//! script's own place).
//!
//! WHAT IT DOES NOT COUNT. A plain mention of the host in a command's text (a
//! grep for it), in an agent brief, in a tool argument or in a document is
//! text about the host, not a route to it: the guard's own host extraction
//! finds no host there, and binding a rule on that would widen it on no
//! evidence.
//!
//! WHAT IT NEVER DOES. It only REPORTS. It blocks nothing, writes nothing and
//! widens no binding: the owner or the evaluating agent adds the real binding
//! knowingly. It runs at `serve sweep` time only (not in doctor) on data THOR
//! already keeps, so the hot path pays nothing.
//!
//! KNOWN LIMITS. A host read from a rule's own text can be something that is
//! no host at all (an e-mail address, a file extension). And a script that
//! merely lives on a share named like the host is counted as talking to it.
//! That is why doctor does not print this: it is a look someone asks for.

use crate::corpus::{self, CallRow};
use crate::input::{self, ServeInput};
use crate::script_routes::{file_name_of, script_of, script_path, SCRIPT_EXTENSIONS};
use model::item::{Binding, Item, TargetKind};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thor_core::event_store::EventStore;

mod rows;
mod gaps;
mod disk;
mod lines;
pub(crate) use rows::*;
pub use gaps::*;
pub use disk::*;
pub use lines::*;

/// How many rules a report names before it says how many more there are.
pub const MAX_RULES_LISTED: usize = 8;

/// One rule with a route it does not reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteGap {
    pub rule: String,
    /// The host, or the tool-name suffix, the route leads to.
    pub host: String,
    /// What the rule is bound to that this stands for, as a few words: `host
    /// 127.0.0.1:27182` or `the tool mcp__x__fusion_mcp_execute`.
    pub bound_to: String,
    /// Whether the hook's look-through reaches this route now (A), or why not.
    pub reach: Reach,
    /// How many real calls mention the host and were never reached.
    pub calls: usize,
    /// The newest such call, in a few words.
    pub example: String,
    /// The `revise` that adds the missing binding. A suggestion for a person
    /// to read; nothing applies it.
    pub revise: String,
}

/// Whether the hook's look-through (`script_routes`) reaches a route now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The script can be read from the disk now, so the hook offers the rule
    /// when a call runs it.
    Now,
    /// A script was written that holds it: the hook reaches it once a call runs
    /// that script and the file is on disk.
    Later,
    /// The hook cannot reach it, for this reason. A true remaining gap.
    Cannot(&'static str),
}

impl Reach {
    fn words(self) -> String {
        match self {
            Reach::Now => "The hook already offers this rule when such a script runs, as information".to_string(),
            Reach::Later => "The hook will offer this rule once a call runs that script and it is on disk".to_string(),
            Reach::Cannot(why) => format!("The hook cannot reach this: {why}"),
        }
    }
}

#[cfg(test)]
mod tests;
