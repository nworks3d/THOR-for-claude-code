//! Was this refusal a real refusal of a real tool call? Asked of the
//! session's own Claude Code transcript, answered once, and recorded.
//!
//! THE LEAK THIS CLOSES (Z9, measured on a real log: one session, fourteen
//! refusals, and no tool call behind any of them in any of its 328 transcript
//! files). A refusal in the log was field evidence when it was stamped by the
//! hook, in a session the log showed other activity for. Both are cheap to
//! produce: pipe two hand-built payloads into `serve hook` with a real session
//! id - a SessionStart, then a PreToolUse - and the log holds a served item and
//! a refusal, exactly as a real session leaves them. What a hand-fed payload
//! cannot leave is the transcript line of the tool call it pretends to be.
//!
//! WHAT A REAL BLOCK LEAVES:
//! the assistant's `tool_use` block with the call's id, name and input, then a
//! user line whose `tool_result` block for that id has `is_error` true and
//! content "PreToolUse:<Tool> hook error: [THOR] rule <id>...". Nothing else:
//! a block leaves no hook attachment (those appear only for a call that was
//! let through, and only after it finished), so none is looked for.
//!
//! HOW THE TRANSCRIPT IS FOUND (the reader recipe of that step): always from
//! the refusal's own session id, never from a path a payload names - the main
//! file `<projects>/<folder>/<session>.jsonl` plus every `.jsonl` under
//! `<projects>/<folder>/<session>/`, walked recursively, because a subagent's
//! and a workflow agent's calls live in files of their own there. Lines are
//! matched STRUCTURALLY (a `tool_use` block whose `id` field is the id, a
//! `tool_result` block whose `tool_use_id` is), never by finding the id's text
//! on a line: any command can mention an id. Copies of one line (same `uuid`)
//! count once; two different calls under one id are never attested.
//!
//! RECORDED ONCE (X3, N8). Transcripts are deleted after about 30 days, so the
//! answer is written to the log the first time it can be given - at every Stop
//! of the session (`record_refusal_verifications`), one `gate_stood_aside` by
//! actor `attester` per refusal (`model::store::record_refusal_verification`).
//! Readers use only that recorded verdict: an unrecorded refusal whose
//! transcript is gone is never proof. A refusal whose session has no
//! transcript on this machine yet is left unrecorded, not recorded as false,
//! so a later Stop can still decide it.
//!
//! WHAT STAYS OPEN (N9): a hand-written transcript line, or a patched build,
//! can forge any of this. Each leaves the forged file behind.
//!
//! THE SECOND HALF: WHICH SESSION MADE A WRITE. The tool server
//! cannot know which session calls it: every write it made was stamped with
//! one shared session name, so a verdict typed into a shell (`serve mark`) or
//! sent by a second client counted exactly like the evaluating session's own.
//! Two functions, because what is on disk while a call RUNS differs from what
//! is on disk at the Stop (the hook's
//! attachments are written only after the tool finished):
//! - `check_call_in_flight` (the writer) looks for POSITIVE evidence of a side
//!   door only - no tool call id in the call's `_meta`, no session id in the
//!   server's environment, or the transcript already holding that id under
//!   another tool or other arguments. A line not on disk yet is `Unseen`,
//!   never a refusal and never a wait. It refuses nothing by itself: the
//!   answer rides in the write's `att` stamp.
//! - `verify_write` (the reader, at the Stop) demands all three lines: the
//!   tool_use with the same THOR tool and argument digest, THOR's PreToolUse
//!   marker for it in a hook attachment (`write_marker` - a hand-fed hook run
//!   prints it into a Bash result, never into an attachment), and a result
//!   naming this write's own `event seq N` (a replayed real id names another
//!   seq). `record_write_verifications` records the answer once per write, at
//!   every Stop of the session; every reader uses only that record.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use thor_core::event_store::{Event, EventKind, EventStore};

use model::item::{Binding, Check, Item, TargetKind};
use model::store::{Att, SystemActor, ASSISTANT_DELIVERY_ACTOR, ATTESTER_ACTOR};

mod transcript;
mod refusals;
mod writes;
mod hook_faults;
mod timeline;
mod routine_reread;
mod owner_words;

pub use transcript::*;
pub use refusals::*;
pub use writes::*;
pub use hook_faults::*;
pub use timeline::*;
pub use routine_reread::*;
pub use owner_words::*;

pub mod fixture;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_tests;
#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod step_26_tests;
