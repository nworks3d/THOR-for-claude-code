//! The MCP surface: the door an agent uses to read and write THOR 2.0's
//! memory directly, over stdio (`rmcp`, mirroring the running 1.0 server's
//! own recipe in `thor/src/mcp.rs` - same crate, same stdio transport, a much
//! smaller tool set because 2.0 has a much smaller model: five kinds and one
//! write gate instead of one kind doing three jobs).
//!
//! Sixteen tools, and deliberately no more. Six keep a fact honest, two make
//! or unmake a standing rule, three read, three answer questions about the
//! code, and two open a second, fully separate lane for the owner's everyday
//! knowledge:
//!
//!   remember declare a NEW item, through `model::store::declare` - the
//!             write gate's refusal grounds apply unconditionally, and a
//!             refusal comes back as a loud, reasoned reply, never silence
//!             and never a partial write.
//!   revise correct an EXISTING item, through `model::store::revise` -
//!             the same gate, plus its own field-preservation check (no
//!             field the item already carried may silently vanish).
//!   retract take a wrong item OUT (`model::store::retract`). A reason is
//!             required. Nothing is deleted: the log keeps every step.
//!   resolve settle an entity with more than one head
//!             (`model::store::resolve`), the state `get` calls DIVERGED.
//!   pin add the Always binding (`model::store::revise`) so an item is
//!             served in full at every session start - idempotent, and
//!             refused (loudly) when this kind may carry no binding at all.
//!   unpin remove the Always binding (`model::store::revise`) -
//!             idempotent, and refused (loudly) when that would leave the
//!             item with no binding left to ever fire on.
//!   get show one item whole, by id, through `model::store::show`.
//!   history walk one item's whole life (`model::store::history`), oldest
//!             first, retractions included.
//!   lookup search - every project, archive kinds included, exactly the
//!             doctrine `serve::lookup` documents for surface 4 (OPZOEKEN);
//!             also the only door onto a `Lookup` item's own key.
//!   search_code substring search over the indexed SOURCE
//!             (`serve::lookup::search_code`).
//!   where_used who defines and who uses one symbol name
//!             (`serve::lookup::where_used`) - the blast radius of a change.
//!   outline what one file declares, in line order
//!             (`serve::lookup::outline`).
//!   mark record that an item actually helped
//!             (`serve::mark::record_useful`) - recorded and reported, but
//!             it decides nothing about what fires.
//!   status what the store holds right now: counts per kind, how many
//!             fireable items never fired, how many were served repeatedly, how many
//!             carry no falsifier (`serve::status::store_status`).
//!   library read the second lane: the owner's everyday knowledge - recipes,
//!             books, a training log and the like - through the `library`
//!             crate, which depends on nothing from the code side at all.
//!   shelve write into that same second lane. Different in kind from the
//!             fourteen above, not just a fourteenth-and-fifteenth: nothing
//!             filed here can ever be injected, ranked against a standing
//!             rule, or counted toward any cap - see `library`'s own
//!             Cargo.toml for why that is a dependency-graph guarantee, not
//!             a promise kept by care.
//!
//! Every code answer carries the commit its index was read at and whether the
//! checkout has moved on since, so a stale line number is always a LABELLED
//! stale line number.
//!
//! Why retract, resolve and history are here and were not before: without
//! them an agent can fill this memory but cannot maintain it. A fact that is
//! simply wrong has no way out, a diverged entity stays stuck forever, and
//! nobody can see what a fact said before. All three read and write through
//! `model`, so the write gate still governs everything that lands.
//!
//! Why pin and unpin are here and were not before: a standing rule in 2.0 is
//! an item bound `Always` (served in full at every session start, by the
//! hook that selects only `Always`-bound items - see this crate's own note
//! below on why that hook has no tool of its own here) - but nothing in this
//! crate could add or remove that binding during a session.
//! 1.0 had `pin`/`unpin`; 2.0 simply had no tool onto the same capability, so
//! an agent could notice a rule ought to stand (or ought to stop standing)
//! and have no way to act on it. Both go through `model::store::revise`, so
//! the same write gate that governs `revise` governs these two as well.
//!
//! What is NOT here, on purpose: a tool for session start, the moment of
//! action, or the prompt surface. Those three are hooks (CONTRACT.md) - they
//! fire on their own, unprompted, at the moment they apply. Handing an agent
//! a tool that calls them itself would recreate exactly the "one ranked pool
//! an agent chooses from" that 2.0 was built to remove. A companion test
//! under this crate's own `tests/` directory greps this crate's source for
//! each of those three surfaces' own entry points and fails if any of them
//! is ever named in this crate's code.
//!
//! Failure policy at this boundary (CONTRACT.md's two policies, applied to
//! an MCP tool rather than a CLI): `remember`/`revise`/`pin`/`unpin`/`mark`
//! are write and declare, so a refusal is always prose with the reason and
//! the fix, never swallowed. `get`/`lookup`/`status` are read, so a broken or
//! missing store comes back as a plain, honest error text - never a panic,
//! and never an empty reply that could be mistaken for "nothing found".

use model::item::{Binding, Item, Kind, Severity, TargetKind};
use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, Meta, ServerCapabilities, ServerInfo};
use rmcp::{tool, tool_handler, tool_router, ServerHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use thor_core::event_store::EventStore;
use thor_core::inbox::{self, InboxOp};

#[macro_use]
mod secret;
mod arg_shapes;
mod args;
mod capture;
mod checker;
mod collections;
mod failed_call;
mod filing;
mod handler;
mod pins;
mod refusals;
mod render;
mod revise_plan;
mod run;
mod server;
mod shelf;
mod stamp;
mod tools_code;
mod tools_declare;
mod tools_library;
mod tools_mark;
mod tools_read;
mod tools_standing;
mod verdicts;
mod warnings;

pub use arg_shapes::*;
pub use args::*;
pub use capture::*;
pub use checker::*;
pub use failed_call::*;
pub use run::*;
pub use secret::*;
pub use server::*;
pub use warnings::*;
use collections::*;
use filing::*;
use pins::*;
use refusals::*;
use render::*;
use revise_plan::*;
use shelf::*;
use stamp::*;
use verdicts::*;

#[cfg(test)]
mod tests;
