use super::*;

/// How many definition and use sites per side `where_used` returns when the caller names no limit.
const WHERE_USED_DEFAULT_SITES: usize = 30;
/// The most sites per side `where_used` returns, however many are asked for: past this the list
/// is no longer something to read.
const WHERE_USED_MAX_SITES: usize = 200;
/// How many snippets `search_code` returns when the caller names no limit (the tool description says 10).
const SEARCH_CODE_DEFAULT_HITS: usize = 10;
/// The most snippets `search_code` returns, however many are asked for: each is a whole code chunk.
const SEARCH_CODE_MAX_HITS: usize = 50;

#[tool_router(router = code_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Code lane: answers who defines and who uses one symbol name - the question to ask before changing a function, struct or variable, since the reference list IS the blast radius. Use outline instead to see everything one file declares. Read-only. Resolution is by bare name only, so two unrelated things sharing a name come back together - open the files rather than treating the list as a conclusion. Replies with every definition and use site as file:line, the indexed commit, and whether the checkout has since moved on.", annotations(title = "Find symbol usage", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn where_used(&self, Parameters(args): Parameters<WhereUsedArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return failed(NO_CODE_INDEX.to_string());
        };
        let limit = args.limit.unwrap_or(WHERE_USED_DEFAULT_SITES).clamp(1, WHERE_USED_MAX_SITES);
        off_runtime(move || {
            let usage = serve::lookup::where_used(&code.index_db, &code.repo, &args.name, limit)
                .map_err(|e| format!("where_used failed: {e}"))?;
            if usage.defined_at.is_empty() && usage.referenced_at.is_empty() {
                return Ok(format!(
                    "the index knows no symbol named '{}'. {} {}",
                    args.name,
                    drift_line(&usage.provenance),
                    usage.notes.join(" ")
                ));
            }
            let mut out = format!("{}\n", drift_line(&usage.provenance));
            out.push_str(&format!("defined at ({}):\n", shown_of(usage.defined_at.len(), usage.defined_total)));
            for s in &usage.defined_at {
                out.push_str(&format!("  {}:{}\n", s.path, s.line));
            }
            out.push_str(&format!("used at ({}):\n", shown_of(usage.referenced_at.len(), usage.referenced_total)));
            for s in &usage.referenced_at {
                out.push_str(&format!("  {}:{}\n", s.path, s.line));
            }
            for note in &usage.notes {
                out.push_str(note);
                out.push('\n');
            }
            Ok(out)
        })
        .await
    }

    #[tool(description = "Code lane: lists what one file declares, in line order - its shape without reading the whole thing. Use where_used instead to find every caller of one symbol. Takes a repository-relative path. Read-only. States plainly when the index has never seen that path, which differs from 'this file defines nothing' - a file added since the last index build falls in the first case. Replies with one line per definition (name and line number), or the plain 'not indexed' or 'defines nothing' text.", annotations(title = "Outline a file", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn outline(&self, Parameters(args): Parameters<OutlineArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return failed(NO_CODE_INDEX.to_string());
        };
        off_runtime(move || {
            // Claude Code's Edit gives an absolute path; the index holds repository-relative ones.
            let wanted = serve::lookup::repo_relative(&code.repo, &args.path);
            match serve::lookup::outline(&code.index_db, &wanted).map_err(|e| format!("outline failed: {e}"))? {
                None => Ok(format!(
                    "'{}' is not in the code index - check the path is repository-relative, or the \
                        file was added after the index was last built",
                    args.path
                )),
                Some(names) if names.is_empty() => Ok(format!("'{}' is indexed but defines no named symbols", args.path)),
                Some(names) => {
                    let mut out = format!("{} ({} definitions):\n", args.path, names.len());
                    for (name, line) in &names {
                        out.push_str(&format!("  {line}: {name}\n"));
                    }
                    Ok(out)
                }
            }
        })
        .await
    }

    #[tool(description = "Code lane: searches the indexed SOURCE CODE of the current project, not the memory - a case-insensitive substring search. Use lookup instead for facts stored in memory, or where_used for one symbol's callers. Read-only. Every answer names the commit the text was read at and whether the working copy has since moved on - open the real file before trusting a line number. States plainly when no code index is configured, rather than returning an empty result. Replies with up to 10 matching snippets as path:start-end plus text.", annotations(title = "Search the code", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn search_code(&self, Parameters(args): Parameters<SearchCodeArgs>) -> String {
        let Some(code) = self.code.clone() else {
            return failed(NO_CODE_INDEX.to_string());
        };
        let limit = args.limit.unwrap_or(SEARCH_CODE_DEFAULT_HITS).clamp(1, SEARCH_CODE_MAX_HITS);
        off_runtime(move || {
            let answer = serve::lookup::search_code(&code.index_db, &code.repo, &args.query, limit)
                .map_err(|e| format!("code search failed: {e}"))?;
            let drift = drift_line(&answer.provenance);
            if answer.hits.is_empty() {
                return Ok(format!("no code matches '{}'. {drift}", args.query));
            }
            let mut out = format!("{drift}\n");
            for hit in &answer.hits {
                out.push_str(&format!("{}:{}-{}\n{}\n\n", hit.path, hit.start_line, hit.end_line, hit.text));
            }
            if let Some(note) = &answer.note {
                out.push_str(note);
                out.push('\n');
            }
            Ok(out)
        })
        .await
    }
}
