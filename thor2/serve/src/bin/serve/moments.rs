use super::*;

// ---------------------------------------------------- the Remember moment

/// This memory's own "write a fact" tool names - mirror `mcp::Mcp::remember`
/// and `mcp::Mcp::revise` (`mcp/src/tools_declare.rs`), the two `#[tool]` methods that
/// call `model::store::declare`/`model::store::revise`. Named constants,
/// never inline literals, because the crate dependency between the two only
/// runs ONE way (mcp depends on serve, never the reverse - `mcp/Cargo.toml`),
/// so the compiler has no way to catch either string drifting out of sync
/// with the method it names; a rename of either `#[tool]` fn in
/// `mcp/src/tools_declare.rs` must be echoed here by hand.
pub(crate) const MCP_REMEMBER_TOOL: &str = "remember"; // mirrors mcp::Mcp::remember
const MCP_REVISE_TOOL: &str = "revise"; // mirrors mcp::Mcp::revise

/// The file or folder a Grep or Glob call searches, when it names one: those
/// two tools carry it in `path`, never in the `file_path` Read, Write and Edit
/// carry - so until this existed no search ever fired a rule anchored at the
/// place it searched (no shape of either did). Used ONLY
/// for the informing surface: it is never handed to a guard, so a search is
/// never refused, whatever is anchored there. `None` for every other tool, and
/// for a search that names no path (the session's own directory).
pub(crate) fn searched_path<'a>(tool_name: &str, tool_input: Option<&'a Value>) -> Option<&'a str> {
    if !matches!(tool_name, "Grep" | "Glob") {
        return None;
    }
    tool_input?.get("path")?.as_str().map(str::trim).filter(|p| !p.is_empty())
}

/// The tool-name half of a namespaced MCP tool call. Claude Code calls an MCP
/// tool as `mcp__<server-name>__<tool-name>` - the server-name half is
/// whatever the user's own Claude Code config happens to call the server
/// (already renamed once in this project's own history), so matching the
/// FULL string would silently stop working the next time it is renamed
/// again, and this binary has no way to keep a literal server name in sync
/// with a config file it never reads. Only the part after the LAST double
/// underscore is compared. A tool name with no double underscore at all (an
/// ordinary built-in tool - "Write", "Bash", ...) has nothing to strip, so
/// the whole name comes back unchanged; it will simply never equal
/// `MCP_REMEMBER_TOOL`/`MCP_REVISE_TOOL`.
pub(crate) fn mcp_tool_suffix(tool_name: &str) -> &str {
    tool_name.rsplit_once("__").map_or(tool_name, |(_, suffix)| suffix)
}

/// Whether this tool call is this memory's own `remember` or `revise` - the
/// moment of WRITING or CORRECTING a fact. Nothing else derives
/// `intent::Action::Remember` (see `intent`'s own closed vocabulary doc
/// comment - `from_command`/`from_path`/`from_draft` none of them produce
/// it), so this is the ONLY place that moment can ever fire from.
pub(crate) fn is_remember_moment(tool_name: &str) -> bool {
    let suffix = mcp_tool_suffix(tool_name);
    suffix == MCP_REMEMBER_TOOL || suffix == MCP_REVISE_TOOL
}
