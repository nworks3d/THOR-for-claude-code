use super::*;

// ------------------------------------------------------- surface 4: lookup

/// Surface 4: free-text search over every live item, any project, archive
/// kinds (Report/Chunk) included - never an injection surface, so there is
/// no delivery to record here at all. Calls `search_best_effort`, which
/// silently degrades to plain text match without the `semantic` feature, or
/// with it but no usable model/sidecar - so this one call site is correct in
/// every build without an `#[cfg]` of its own.
/// `cmd_search`'s reply body, kept separate from the `println!` calls so a
/// unit test can check it directly. This workspace's usual way to prove a
/// CLI end to end is spawning the real compiled binary (`serve/tests/*.rs`,
/// using `env!("CARGO_BIN_EXE_serve")`), but that mechanism only works from
/// a DIFFERENT target in the same package (an integration test, an example,
/// another bin) - never from the `serve` bin's own unit tests, which is all
/// this file may add to (see this file's own top-of-file doc comment on the
/// four channels this binary owns). So this returns a plain `String`, the
/// same shape the agent's own `lookup` tool already builds for exactly this
/// reason.
///
/// Never mistaken for a second reply engine: it is the ONLY place `cmd_search`
/// builds its normal-answer text, called by `cmd_search` itself and by this
/// file's own tests.
pub(crate) fn render_search_reply(
    hits: &[lookup::LookupHit],
    query: &str,
    kinds: &[Kind],
    unfiltered_count: usize,
    literal_found_any: bool,
    stems_only: bool,
    withheld: usize,
) -> String {
    let mut out = String::new();
    if hits.is_empty() {
        // Names the kinds asked for, so a thin answer reads as "nothing of
        // that kind" rather than as an empty memory - and, when the
        // unfiltered ranking DID find something, how many hits of other
        // kinds there were (see `other_kind_hint`'s own doc comment: a bare
        // "no matches" there would be a lie by omission).
        if kinds.is_empty() {
            out.push_str(&format!("no matches for '{query}'\n"));
        } else {
            out.push_str(&format!(
                "no matches for '{query}' of kind {}{}\n",
                lookup::kind_names(kinds),
                lookup::other_kind_hint(unfiltered_count)
            ));
        }
    } else {
        for hit in hits {
            out.push_str(&format!("{:<28} {:<12} {}\n", hit.id, format!("{:?}", hit.item.kind), hit.item.text));
        }
        // Every hit above came from the meaning leg alone - say so, since an
        // answer built entirely from semantic extras otherwise looks exactly
        // like an ordinary literal result (see `meaning_only_note`'s own doc
        // comment).
        if let Some(note) = lookup::meaning_only_note(literal_found_any) {
            out.push_str(note);
            out.push('\n');
        }
        // The literal hits stand on word stems alone - the same one line the
        // agent's lookup tool gives.
        if stems_only {
            out.push_str(lookup::stem_match_note());
            out.push('\n');
        }
    }
    if let Some(hint) = lookup::look_in_files_hint(hits.is_empty(), literal_found_any, stems_only) {
        out.push_str(hint);
        out.push('\n');
    }
    if withheld > 0 {
        out.push_str(&format!(
            "({withheld} match(es) held back: their own expiry date has passed. `get <id>` still shows them whole.)\n"
        ));
    }
    out
}

/// The `--explain`/`--explain-id` block: strictly ADDITIONAL text meant to be
/// appended after `render_search_reply`'s own output, never altering it -
/// see `explain_only_appends_never_alters_the_normal_reply_lines`, the test
/// this guarantees. `hits` is the exact (already kind-filtered) list
/// `render_search_reply` just rendered, so the per-hit lines below name
/// exactly what was shown, never a wider or narrower set.
pub(crate) fn render_explain_block(
    explanation: &lookup::ExplainAnswer,
    hits: &[lookup::LookupHit],
    show_per_hit: bool,
    explain_id: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("explain:");
    match (explanation.floor, explanation.cap) {
        // Printed ONCE here, since a number a caller cannot see is not a
        // diagnosis - never re-typed per line below.
        (Some(floor), Some(cap)) => out.push_str(&format!(" floor {floor:.3}, cap {cap}\n")),
        _ => out.push_str(" no meaning door ran this call - every hit here is literal\n"),
    }
    if show_per_hit {
        let by_id: std::collections::HashMap<&str, &lookup::ExplainedHit> =
            explanation.hits.iter().map(|h| (h.id.as_str(), h)).collect();
        for hit in hits {
            match by_id.get(hit.id.as_str()) {
                Some(eh) if eh.literal => out.push_str(&format!("  {} literal\n", hit.id)),
                Some(eh) => out.push_str(&format!("  {} meaning {:.3}\n", hit.id, eh.similarity.unwrap_or(0.0))),
                // Cannot happen while explain_best_effort and search_best_effort
                // agree on ids (see this file's own test module and lookup/semantic_search_tests.rs's
                // explain_path_and_plain_search_best_effort_agree_on_ids_and_order)
                // - skipped rather than panicking if that ever stops holding.
                None => {}
            }
        }
    }
    if let (Some(id), Some(target)) = (explain_id, &explanation.target) {
        out.push_str(&render_explain_target(id, target));
    }
    out
}

/// One line naming exactly why `--explain-id`'s named `id` did or did not
/// make the ranking - see `lookup::ExplainedTarget`'s own doc comment for
/// what each case means. Always names `id` itself: this line often follows
/// several per-hit lines above it (when `--explain` was also given), so a
/// reader must never have to guess which id this one is about.
pub(crate) fn render_explain_target(id: &str, target: &lookup::ExplainedTarget) -> String {
    match target {
        lookup::ExplainedTarget::Literal => format!("explain {id}: a literal hit - the floor and the cap never apply to it\n"),
        lookup::ExplainedTarget::Meaning { similarity } => format!("explain {id}: a meaning hit, similarity {similarity:.3}\n"),
        lookup::ExplainedTarget::BelowFloor { similarity, floor } => {
            format!("explain {id}: scored {similarity:.3} - below the floor {floor:.3}, so it never became a candidate\n")
        }
        lookup::ExplainedTarget::CutByCap { similarity, cap, outscored_by } => format!(
            "explain {id}: scored {similarity:.3}, above the floor - but {outscored_by} other candidate(s) outscored it, and only the top {cap} are ever shown\n"
        ),
        lookup::ExplainedTarget::NoVector => format!("explain {id}: no vector is on record for it, so no similarity could be computed\n"),
        lookup::ExplainedTarget::NotACandidate => {
            format!("explain {id}: not a live searchable candidate right now (unknown, a Lookup register, or expired)\n")
        }
    }
}

/// Everything `cmd_search` prints, in one string: the normal answer
/// (`render_search_reply`), then, only when asked, the explain block
/// strictly appended after it. Split out from `cmd_search` so a test can
/// call it directly against an in-memory store instead of spawning the
/// compiled binary - see `render_search_reply`'s own doc comment for why.
pub(crate) fn build_search_reply(
    store: &EventStore,
    vectors_path: &Path,
    query: &str,
    kinds: &[Kind],
    include_evaluations: bool,
    explain: bool,
    explain_id: Option<&str>,
) -> anyhow::Result<String> {
    // The memory is read ONCE; the literal leg, the meaning leg and the explanation share it.
    let items = serve::live::live_items(store)?;
    let leg = lookup::literal_leg(&items, query);
    let (withheld, literal_found_any, stems_only) = (leg.withheld, leg.found_any(), leg.stem_only());
    let hits = best_effort_hits(leg, vectors_path, query);
    let lookup::Finished { hits, unfiltered_count, evaluations_left_out } =
        lookup::finish(hits, &lookup::Ask { query, scope: None, kinds, include_evaluations });
    let mut out = render_search_reply(&hits, query, kinds, unfiltered_count, literal_found_any, stems_only, withheld);
    if let Some(note) = lookup::left_out_note(evaluations_left_out, "--kind report or --include-evaluations") {
        out.push_str(&note);
        out.push('\n');
    }
    if explain || explain_id.is_some() {
        let explanation = lookup::explain_best_effort(&items, vectors_path, None, query, explain_id);
        out.push_str(&render_explain_block(&explanation, &hits, explain, explain_id));
    }
    Ok(out)
}

/// The literal hits, reordered and extended by meaning when the meaning leg can run (feature
/// `semantic`, a model and a vector file present), exactly the literal hits otherwise.
fn best_effort_hits(leg: lookup::LiteralLeg, _vectors_path: &Path, _query: &str) -> Vec<lookup::LookupHit> {
    #[cfg(feature = "semantic")]
    {
        lookup::search_best_effort_cached(leg, _vectors_path, None, _query, &mut None)
    }
    #[cfg(not(feature = "semantic"))]
    {
        leg.into_hits()
    }
}

/// Surface 4: free-text search over every live item, any project, archive
/// kinds (Report/Chunk) included - never an injection surface, so there is
/// no delivery to record here at all. Calls `search_best_effort`, which
/// silently degrades to plain text match without the `semantic` feature, or
/// with it but no usable model/sidecar - so this one call site is correct in
/// every build without an `#[cfg]` of its own.
pub(crate) fn cmd_search(db_path: &Path, query: &str, kind: Option<&str>, include_evaluations: bool, explain: bool, explain_id: Option<&str>) {
    // Parsed BEFORE the store is opened and before anything is ranked: an
    // unusable kind is a mistake in the question, and answering an unfiltered
    // search instead would look like a result. Exit 2, not 1: a refused
    // argument is not the same outcome as a search that ran and found nothing.
    let kinds: Vec<Kind> = match kind.map(str::trim).filter(|k| !k.is_empty()) {
        None => Vec::new(),
        Some(raw) => match lookup::parse_searchable_kinds(raw) {
            Ok(k) => k,
            Err(refusal) => {
                eprintln!("{refusal}");
                std::process::exit(2);
            }
        },
    };
    let store = open_store_or_die(db_path);
    let vectors_path = serve::semantic_paths::default_vectors_path(db_path);
    print!("{}", read_or_die(build_search_reply(&store, &vectors_path, query, &kinds, include_evaluations, explain, explain_id)));
}

/// Surface 4's other door: an explicit request for exactly one Lookup's key.
pub(crate) fn cmd_lookup_key(db_path: &Path, key: &str) {
    let store = open_store_or_die(db_path);
    match read_or_die(lookup::by_key(&store, key)) {
        Some(hit) => println!("{}", hit.item.text),
        None => println!("no lookup found for key '{key}'"),
    }
}
