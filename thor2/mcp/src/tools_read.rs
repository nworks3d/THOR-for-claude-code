use super::*;

#[tool_router(router = read_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Code lane: shows one item whole, by id. Use lookup instead when the id is not already known. Read-only. Reports a plain, honest error - never a blank reply that could look like success - when the id is unknown, when the item is DIVERGED (more than one current head; read history, then use resolve), or when its stored body will not parse. With fired: true it also lists where the item fired recently in this session (when, and the command or file) - what a verdict is judged by. Replies with the item as formatted JSON (then the firings, when asked), or the error text.", annotations(title = "Get an item", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn get(&self, Parameters(args): Parameters<GetArgs>) -> String {
        let session = self.session.session_id.clone();
        self.blocking(move |s| match model::store::show(s, &args.id) {
            Ok(mut item) => {
                // The stored teeth label can be older than the refusals on record.
                serve::prove::with_current_teeth_label(s, &args.id, &mut item);
                let shown = serde_json::to_string_pretty(&item).map_err(|e| format!("could not render item: {e}"))?;
                match args.fired {
                    Some(true) => Ok(format!("{shown}\n\n{}", recent_firings(s, &item.id, session.as_deref()))),
                    _ => Ok(shown),
                }
            }
            Err(e) => Err(e.to_string()),
        })
        .await
    }

    #[tool(description = "Code lane: searches THOR's memory - every project, archive kinds (Report, Chunk) included - never scoped to only the current project. Call this before remember, so an existing near-duplicate becomes a revise instead. No arguments returns the catalogue of scopes; scope alone lists everything filed there; scope with query narrows a search to it; query alone searches everywhere; key answers only a Lookup item's own exact key (query, scope and kind are then ignored); kind narrows a search to rule, orientation, report or chunk - several at once with a comma, and 'fires' as shorthand for every kind that can fire at a moment, which is what you want when the fact has to steer an action (case-insensitive, an obvious plural such as 'rules' accepted) - without it, Report hits tend to dominate a plain search since their own text runs long, and asking for kind lookup is refused rather than silently answered empty, since a Lookup register only ever answers to its own key. THOR's own evaluation reports are left out of a search answer (the reply says how many); pass kind: report, include_evaluations: true, a query that names the evaluation-report tag, or an eval- id to get them, and note that other Reports rank after rules, orientations and chunks. Read-only, and never an injection surface - nothing here reaches you unprompted. A query word is looked for in an item's text, tags and id: an id is read as words only when it is a readable slug and the word has 4 or more letters, or when the word is the whole id (so a machine-made id can be pasted whole); a hit found only by its id comes after the others. When no item holds the exact words, a multi-word query is tried again with each long word matched by its first letters (other word forms), and the reply says so in one line. A lookup with no clear hit is not an answer: check the project's own files, and say 'not found' rather than guess. Replies with up to 25 matching lines (id, kind, text) and how many more exist, the catalogue, or a plain 'no matches'. The whole reply stays near 20000 characters: a long body (a Report) is cut to its first part and says to use get with its id for the rest, short rules stay whole, and the reply ends with how many were cut.", annotations(title = "Search the memory", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn lookup(&self, Parameters(args): Parameters<LookupArgs>) -> String {
        let vectors = self.vectors.clone();
        #[cfg(feature = "semantic")]
        let embedder_cache = self.embedder_cache.clone();
        self.blocking(move |s| {
            if let Some(key) = args.key.as_deref().filter(|k| !k.is_empty()) {
                return match serve::lookup::by_key(s, key) {
                    Some(hit) => Ok(format!(
                        "{} ({:?}): {}",
                        hit.id,
                        hit.item.kind,
                        cut_hit_text(&hit.id, &hit.item.text, LOOKUP_MAX_CHARS - LOOKUP_NOTES_ROOM)
                    )),
                    None => Ok(format!("no lookup found for key '{key}'")),
                };
            }
            // Parsed once, up front, so an unknown value or "lookup" itself is
            // refused before anything is searched - see `serve::lookup::parse_searchable_kind`'s
            // own doc comment for why `Kind::Lookup` gets a different refusal
            // than a plain typo.
            let kinds = match args.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                None => Vec::new(),
                Some(raw) => serve::lookup::parse_searchable_kinds(raw)?,
            };
            // NEITHER given is not a mistake any more: it asks what addresses
            // exist. Why: the store
            // held 2 Lookup items out of 3523 and neither had ever been
            // served, because `search` filters that kind out by design and
            // nothing could ask which keys exist. A holder nobody can discover
            // is a write-only holder, so the kind stayed unused and lists were
            // stored as loose facts instead - where an answer is capped and
            // looks complete.
            let scope = args.scope.as_deref().filter(|sc| !sc.trim().is_empty());
            let Some(query) = args.query.as_deref().filter(|q| !q.is_empty()) else {
                // A scope on its own opens that folder; nothing at all asks
                // which folders there are. Two steps, and the first one is
                // discoverable without knowing a single name in advance.
                return Ok(match scope {
                    Some(sc) => serve::lookup::render_scope(sc, &serve::lookup::in_scope(s, sc)),
                    None => serve::lookup::render_catalog(&serve::lookup::catalog(s)),
                });
            };
            // Letter AND meaning, exactly like the CLI's own `search` - see
            // `with_vectors` for the defect that came from these two doors
            // answering differently. Degrades to the literal search on its
            // own whenever no sidecar or model is present. The semantic arm
            // reuses this server's own cached embedder (GAP 1: this process
            // is long-lived, so the model is loaded at most once for its
            // whole life instead of once per call) rather than loading a
            // fresh one on every call the way the CLI's one-shot process can
            // afford to.
            let hits = match vectors.as_deref() {
                #[cfg(feature = "semantic")]
                Some(path) => {
                    let mut cache = embedder_cache.lock().unwrap_or_else(|p| p.into_inner());
                    serve::lookup::search_best_effort_cached(s, path, None, query, &mut cache)
                }
                #[cfg(not(feature = "semantic"))]
                Some(_) => serve::lookup::search(s, query),
                None => serve::lookup::search(s, query),
            };
            // The shared finishing step (`serve::lookup::finish`, the CLI's own too): the scope
            // narrows the finished ranking, the kinds narrow it again, evaluation reports go
            // unless asked for, and the other Reports rank behind the rules. It only ever
            // removes or moves hits, so a scoped search is the unscoped one minus what is filed
            // elsewhere. `unfiltered_count` is what `other_kind_hint` names when a kind
            // filter leaves nothing.
            let serve::lookup::Finished { hits, unfiltered_count, evaluations_left_out } = serve::lookup::finish(
                hits,
                &serve::lookup::Ask {
                    query,
                    scope,
                    kinds: &kinds,
                    include_evaluations: args.include_evaluations.unwrap_or(false),
                },
            );
            // How many the expiry rule held back, so a thin answer is never
            // mistaken for an empty memory (see lookup::search_with_expired),
            // and whether the LITERAL leg (search's own text match) found
            // anything at all for this query - the precondition
            // `meaning_only_note` below needs, independent of scope/kind.
            let leg = serve::lookup::literal_leg(s, query);
            let withheld = leg.withheld;
            let literal_found_any = leg.found_any();
            let stems_only = leg.stem_only();
            let mut out = String::new();
            if hits.is_empty() {
                // A thin answer must name the kind when one was asked for, so
                // it reads as "nothing of that kind" rather than "nothing at
                // all" - the same courtesy `scope` already gets below. When a
                // kind WAS asked for, it also says how many hits of other
                // kinds this ranking found - a bare "no matches" there would
                // be a lie by omission (see `other_kind_hint`'s own doc
                // comment).
                let kind_note = if kinds.is_empty() {
                    String::new()
                } else {
                    format!(
                        " of kind {}{}",
                        serve::lookup::kind_names(&kinds),
                        serve::lookup::other_kind_hint(unfiltered_count)
                    )
                };
                match scope {
                    Some(sc) => out.push_str(&format!(
                        "no matches for '{query}'{kind_note} in scope '{sc}'. Drop 'scope' to search \
                         everywhere, or pass scope alone to see everything it holds.\n"
                    )),
                    None => out.push_str(&format!("no matches for '{query}'{kind_note}\n")),
                }
            }
            // A CAP, AND IT SAYS SO. Reported from a real session and
            // reproduced: a single common word returned 270,000 characters
            // across 797 items, which the caller's own transport then cut off
            // at an arbitrary point. An answer that has to be truncated by
            // something downstream is not an answer, and a silent truncation
            // reads as "that is all there is".
            //
            // The whole set is still reachable - narrow the query, or ask for
            // one by id with get - and the line below says exactly how much is
            // not shown, because a cap nobody is told about is the same defect
            // in a politer form.
            //
            // A SECOND CAP, ON CHARACTERS (2.6.3). 25 whole Report bodies came to
            // 115k to 175k characters and Claude Code refused the answer. The
            // hit lines are held to `LOOKUP_MAX_CHARS`: the long bodies are
            // cut to a first part (with their id and "use get for the rest"),
            // the short rules stay whole, and the rank is untouched.
            const MAX_HITS: usize = 25;
            let shown: Vec<(String, String, String)> = hits
                .iter()
                .take(MAX_HITS)
                .map(|hit| (hit.id.clone(), format!("{} ({:?}): ", hit.id, hit.item.kind), hit.item.text.clone()))
                .collect();
            let exact_first = hits.first().is_some_and(|hit| hit.id == query.trim());
            let (lines, cut) = lookup_lines_for(&shown, LOOKUP_MAX_CHARS - LOOKUP_NOTES_ROOM, exact_first);
            out.push_str(&lines);
            // Every hit shown came from the meaning leg alone, nothing
            // literally matched the query at all - say so, since an answer
            // built entirely from semantic extras otherwise looks exactly
            // like an ordinary literal result (see `meaning_only_note`'s own
            // doc comment).
            if !hits.is_empty() {
                if let Some(note) = serve::lookup::meaning_only_note(literal_found_any) {
                    out.push_str(note);
                    out.push('\n');
                }
                // Nothing held the exact words: the literal hits above stand
                // on word stems alone. Said in one plain line.
                if stems_only {
                    out.push_str(serve::lookup::stem_match_note());
                    out.push('\n');
                }
            }
            // No literal answer (no matches, meaning-only or stem-only hits):
            // a memory search is one source, not the end of the road.
            if let Some(hint) = serve::lookup::look_in_files_hint(hits.is_empty(), literal_found_any, stems_only) {
                out.push_str(hint);
                out.push('\n');
            }
            if hits.len() > MAX_HITS {
                out.push_str(&format!(
                    "({} more match(es) not shown, of {} in total. Add a word to narrow it, or ask for one by id with get.)\n",
                    hits.len() - MAX_HITS,
                    hits.len()
                ));
            }
            if withheld > 0 {
                out.push_str(&format!(
                    "({withheld} match(es) held back: their own expiry date has passed. Ask for one by id with get if you need it.)\n"
                ));
            }
            if let Some(note) = serve::lookup::left_out_note(evaluations_left_out, "kind: report or include_evaluations: true") {
                out.push_str(&note);
                out.push('\n');
            }
            if cut > 0 {
                out.push_str(&format!(
                    "({cut} result(s) above were cut to fit about {LOOKUP_MAX_CHARS} characters. Each says where it was cut; ask for the whole text with get and the id.)\n"
                ));
            }
            Ok(out)
        })
        .await
    }

    #[tool(description = "Code lane: walks one item's whole life by id, oldest first - every declare, revise and retraction, each with its sequence number, revision hash and author. Use get instead for only the current version. Read-only; nothing is ever deleted from the log, so this still answers for a retracted item - read it before you revise or retract again. Consecutive item_served events (hundreds, for a rule that fires often) are summarised as ONE line with a count and the date range; every other event is kept in full; pass all: true for the full raw history. For a long life pass since_seq (only the events from that sequence number on) and last (only the newest N): an answer never holds more than about 20,000 characters, and one that would says how many older lines it left out. Replies with one line per revision, or the plain 'no history for id X' for an unknown id (not an error).", annotations(title = "Show item history", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn history(&self, Parameters(args): Parameters<HistoryArgs>) -> String {
        self.blocking(move |s| match model::store::history(s, &args.id) {
            Ok(log) if log.is_empty() => Ok(format!("no history for id '{}'", args.id)),
            Ok(log) => Ok(history_answer(&log, &args)),
            Err(e) => Err(e.to_string()),
        })
        .await
    }

    #[tool(description = "Code lane: reports what the memory holds right now - live item counts per kind, how many Rule/Orientation items exist, how many were declared but have never once fired, how many were served repeatedly without ever being marked useful, and how many carry no falsifier. Use get or history instead for one specific item. Read-only, takes no arguments. Replies with a 'THOR <version>' line first, so a pasted reply always names the build, then one count per line.", annotations(title = "Show memory status", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn status(&self) -> String {
        self.blocking(move |s| {
            let st = serve::status::store_status(s);
            // Why: a pasted status reply carried no build
            // number at all, so a bug report could not say which THOR was
            // running except by build log or git tag - see
            // `thor_core::is_version_flag`'s own doc comment for the fuller
            // survey this line is one half of (the other half is every
            // binary's own `--version`).
            let mut out = format!("THOR {}\n", env!("CARGO_PKG_VERSION"));
            for row in &st.counts {
                out.push_str(&format!("{:?}: {}\n", row.kind, row.count));
            }
            out.push_str(&format!(
                "fireable total (Rule + Orientation): {}\n\
                 declared, never fired: {}\n\
                 served repeatedly, never marked useful: {} (a count, not a filter)\n\
                 retired as noise (called noise {}+ times, never marked useful): {}\n\
                 missing falsifier: {}\n",
                st.fireable_total,
                st.declared_never_fired,
                st.served_never_marked,
                serve::decay::NOISE_MARKS_BEFORE_STALE,
                st.decayed,
                st.missing_falsifier
            ));
            Ok(out)
        })
        .await
    }
}
