use super::*;

// ------------------------------------------------------------------ status

/// What this store knows right now (CONTRACT gap 3): the fact-store half
/// (item counts per kind, how many are declared but never fired) always
/// runs; the code-index half only when both `--index-db` and `--repo` are
/// given - printed as a plain sentence either way, so "not configured" is
/// never confused with "configured and silent".
pub(crate) fn cmd_status(db_path: &Path, index_db: Option<&Path>, repo: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let s = read_or_die(status::store_status(&store));
    println!("{:<12} {:>6}", "kind", "count");
    for row in &s.counts {
        println!("{:<12} {:>6}", format!("{:?}", row.kind), row.count);
    }
    match s.delivery_log_error {
        Some(_) => println!("\ndeclared, never fired: {}", s.never_fired_text()),
        None => println!("\ndeclared, never fired: {} of {} fireable item(s)", s.declared_never_fired, s.fireable_total),
    }
    println!(
        "served repeatedly, never marked useful: {} of {} fireable item(s) - a count to look at, not a filter",
        s.served_never_marked, s.fireable_total
    );
    println!(
        "retired as noise (called noise {}+ times since the last mark of usefulness): {} of {} fireable item(s) - still fully findable via search",
        serve::decay::NOISE_MARKS_BEFORE_STALE, s.decayed, s.fireable_total
    );
    println!("missing falsifier: {} of {} fireable item(s)", s.missing_falsifier, s.fireable_total);
    println!("\n{}", s.semantic_search);
    #[cfg(feature = "semantic")]
    print_vectors_report(&store, &serve::semantic_paths::default_vectors_path(db_path));

    match (index_db, repo) {
        (Some(index_db), Some(repo)) => match lookup::code_index_status(index_db, repo) {
            Ok(p) => println!("\n{}", format_code_provenance(&p)),
            Err(e) => println!("\ncode index: {e}"),
        },
        (None, None) => println!("\ncode index: not checked (pass --index-db and --repo to check one)"),
        _ => println!("\ncode index: both --index-db and --repo are required to check one"),
    }
}

// ---------------------------------------------- surface 4: vectors (semantic)

/// Print how many vectors are stored and whether they still match the
/// current content - shared by `cmd_status`'s own semantic block and the
/// dedicated `vectors-status` command, so the two can never phrase this
/// differently.
#[cfg(feature = "semantic")]
pub(crate) fn print_vectors_report(store: &EventStore, vectors_path: &Path) {
    match serve::vectors::report(store, vectors_path) {
        Ok(r) => {
            println!("vectors sidecar : {}", vectors_path.display());
            println!("model_id        : {}", r.model_id_stored.as_deref().unwrap_or("(none - never built)"));
            println!("expected        : {}", r.model_id_expected);
            println!(
                "model_id        : {}",
                if r.model_id_matches() { "matches" } else { "MISMATCH - vectors_build must run again" }
            );
            println!("stored vectors  : {} (of {} live item(s))", r.stored_count, r.live_count);
            println!("missing (no vector yet)                : {}", r.missing);
            println!("stale (content changed since embedding) : {}", r.stale);
            println!("orphaned (no longer a live item)        : {}", r.orphaned);
        }
        Err(e) => println!("semantic vectors: could not be read ({e})"),
    }
}

/// Rebuild the sidecar from every live, non-Lookup item (feature `semantic`).
#[cfg(feature = "semantic")]
pub(crate) fn cmd_vectors_build(db_path: &Path, model_dir: Option<&Path>, vectors_db: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let model_dir = model_dir.map(PathBuf::from).or_else(serve::semantic_paths::default_model_dir);
    let Some(model_dir) = model_dir else {
        eprintln!("no per-user data directory could be resolved for the model - pass --model-dir");
        std::process::exit(1);
    };
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    match serve::vectors::build(&store, &model_dir, &vectors_db) {
        Ok(n) => println!("built {n} vector(s) at {}", vectors_db.display()),
        Err(e) => {
            eprintln!("could not build vectors: {e}");
            std::process::exit(1);
        }
    }
}

/// How many vectors are stored and whether they still match the current
/// content (feature `semantic`).
#[cfg(feature = "semantic")]
pub(crate) fn cmd_vectors_status(db_path: &Path, vectors_db: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    print_vectors_report(&store, &vectors_db);
}

/// Embed only what changed, drop what is no longer live, and print one
/// honest line (feature `semantic`) - see `serve::vectors::refresh`'s own
/// doc comment for exactly what counts as changed.
#[cfg(feature = "semantic")]
pub(crate) fn cmd_vectors_refresh(db_path: &Path, model_dir: Option<&Path>, vectors_db: Option<&Path>, budget: usize) {
    let store = open_store_or_die(db_path);
    let model_dir = model_dir.map(PathBuf::from).or_else(serve::semantic_paths::default_model_dir);
    let Some(model_dir) = model_dir else {
        eprintln!("no per-user data directory could be resolved for the model - pass --model-dir");
        std::process::exit(1);
    };
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    match serve::vectors::refresh(&store, &model_dir, &vectors_db, budget) {
        Ok(outcome) if outcome.model_id_mismatch => {
            println!("refused: stored model_id does not match this binary's - run vectors-build first");
        }
        Ok(outcome) if outcome.embedded == 0 && outcome.deleted == 0 => {
            println!("nothing needed doing at {}", vectors_db.display());
        }
        Ok(outcome) => {
            println!(
                "embedded {}, deleted {}, {} remaining at {}",
                outcome.embedded, outcome.deleted, outcome.remaining, vectors_db.display()
            );
        }
        Err(e) => {
            eprintln!("could not refresh vectors: {e}");
            std::process::exit(1);
        }
    }
}
