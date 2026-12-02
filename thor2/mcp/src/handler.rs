use super::*;

pub(crate) const INSTRUCTIONS: &str = "THOR: sixteen tools, two memories behind them - each tool's own description names its lane. The \
CODE lane (remember, revise, retract, lookup, get, history, pin, unpin, mark, resolve, status, \
search_code, where_used, outline) holds facts about code and how to work: a write gate, \
standing rules that fire on their own, a cap on what is ever shown at once. The LIBRARY lane \
(library, shelve) holds the owner's everyday knowledge - recipes, books, a training log, \
expenses - in its own file, never injected, ranked, or capped. Anything about the owner's own \
life goes to shelve, never remember.\n\nREPLICA MODE: on a replica (a remote connector), every \
writing tool answers 'queued for the main machine' instead of writing - applied later at the \
main machine, where the write gate actually runs. Not a failure: do not retry it or fall back \
to a different tool. The item will not turn up in lookup here yet. A replica has no library to \
read, and says so; filing still queues the same way.\n\nMAINTAIN, DO NOT ONLY FILL: correct \
with revise rather than storing a near-duplicate; remove a wrong item with retract (a reason is \
required; nothing is deleted, history still walks it, oldest first); settle a DIVERGED item \
(what get reports for more than one current head) with resolve.\n\nCHECKS: remember/revise can \
attach check_kind (plus check_path and check_literal or check_literals) - a machine-runnable \
proof of a Rule/Orientation's own currency, alongside the required falsifier, never instead of \
it. Only a check that is tried and currently HOLDS can block a write; prose alone can inform, \
never block. Six kinds: path_exists, contains, absent, absent_all (a literal set in one file or \
directory), forbidden (a literal set with no file at all), requires (a trigger plus every \
acceptable answer, catching something FORGOTTEN rather than written; a requires check on a tool can also take check_exempt, field=value entries naming what a call may hold to pass without the answer). Prefer forbidden with \
nothing to anchor to; prefer the anchored kinds when a real file could move or its content \
could change.\n\nBINDINGS: a Rule/Orientation needs at least one - a Moment (only what a real \
command or file actually produces fires: publish, commit, deploy and the rest, plus remember \
itself; a NEW answer/claim_done binding is refused, since neither fires yet), a Target (an \
exact path, command or tool - never a glob or bare role name), or Always (what pin/unpin toggle \
on an existing item). A costly or irreversible item bound ONLY to a project name is refused \
too: that binding reaches a prompt where the owner types the name, never a tool call - bind it \
to the file, command or moment it is about, or pin it.\n\nSECRETS: a real secret token in a \
note (its text, falsifier, key, tags, anchors or check) or in any other argument of a writing call (sk_/pk_ live or test keys, ghp_ and other GitHub tokens, xox Slack, \
AKIA, tskey-, sk-ant-, AIza, a JWT, a PEM private key header with its key body) is refused for every kind, with no \
override: the log keeps every write and its backup copies it. Store WHERE the secret lives (a \
file or variable name), never its value, and rotate it if it was real.\n\nNOT HERE ON PURPOSE: session start, the moment of action, and the \
prompt surface are hooks that fire on their own. No tool calls them - one that could would \
recreate the one ranked pool THOR was built to remove.";

#[tool_handler]
impl ServerHandler for ThorMcpServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        CALL_FAILED
            .scope(std::cell::Cell::new(false), async {
                let result = self.tool_router.call(tcc).await;
                let failed = CALL_FAILED.with(|failed| failed.get());
                result.map(|result| flag_a_refusal(result, failed))
            })
            .await
    }

    /// Why: `ServerInfo::new` alone leaves `server_info` at
    /// rmcp's own `Implementation::from_build_env()` default, which expands
    /// `env!("CARGO_PKG_VERSION")` (and `CARGO_CRATE_NAME`) INSIDE RMCP'S OWN
    /// crate - verified against rmcp 1.8.0's source
    /// (`Implementation::from_build_env`, `~/.cargo/registry/src/.../
    /// rmcp-1.8.0/src/model.rs`). So a client's server list, and the public
    /// directory, showed the SDK's own name and version, never THOR's - the
    /// only way to know which THOR build answered was a build log or git
    /// tag. `with_server_info` overrides both fields: "thor" (the same name
    /// `ops::install::install_tool_server` already registers this server
    /// under) and this crate's own `CARGO_PKG_VERSION`.
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("thor", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
