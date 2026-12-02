use super::*;

/// A human line for a code answer's provenance - shared by `cmd_search_code`
/// and `cmd_status` so the two never phrase "how stale is this" differently.
pub(crate) fn format_code_provenance(p: &lookup::CodeProvenance) -> String {
    let current = match &p.current_commit {
        Ok(c) => c.clone(),
        Err(e) => format!("unknown ({e})"),
    };
    let differ = p.files_differ.map(|n| n.to_string()).unwrap_or_else(|| "an unknown number of".to_string());
    let uncommitted =
        p.uncommitted_changed.map(|n| n.to_string()).unwrap_or_else(|| "an unknown number of".to_string());
    let line = format!(
        "code index at commit {}, current commit {current}, {differ} file(s) differ, {uncommitted} file(s) uncommitted",
        p.indexed_commit
    );
    match lookup::other_checkout_line(p) {
        Some(other) => format!("{line}. {other}"),
        None => line,
    }
}

/// Surface 4's code door: search the code index against a repository,
/// printing its own drift line first, then every hit with the commit it
/// came from. A human-facing lookup, so a real error (a missing index, an
/// unreachable repository) is reported plainly and exits non-zero, never
/// swallowed.
pub(crate) fn cmd_search_code(index_db: &Path, repo: &Path, query: &str, limit: usize) {
    match lookup::search_code(index_db, repo, query, limit) {
        Ok(answer) => {
            println!("{}", format_code_provenance(&answer.provenance));
            if answer.hits.is_empty() {
                println!("no matches for '{query}'");
                return;
            }
            for hit in &answer.hits {
                println!(
                    "{}:{}-{} (commit {})\n{}\n",
                    hit.path, hit.start_line, hit.end_line, hit.commit_id, hit.text
                );
            }
            if let Some(note) = &answer.note {
                println!("{note}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// Who defines and who uses one name. Provenance first, deliberately: a line
/// number from an index three commits behind is a wrong line number, and the
/// reader has to see that before the list, not after it.
pub(crate) fn cmd_where_used(index_db: &Path, repo: &Path, name: &str, limit: usize) {
    match lookup::where_used(index_db, repo, name, limit) {
        Ok(usage) => {
            println!("{}", format_code_provenance(&usage.provenance));
            if usage.defined_at.is_empty() && usage.referenced_at.is_empty() {
                println!("the index knows no symbol named '{name}'");
                usage.notes.iter().for_each(|note| println!("{note}"));
                return;
            }
            println!("defined at ({} of {}):", usage.defined_at.len(), usage.defined_total);
            for s in &usage.defined_at {
                println!("  {}:{}", s.path, s.line);
            }
            println!("used at ({} of {}):", usage.referenced_at.len(), usage.referenced_total);
            for s in &usage.referenced_at {
                println!("  {}:{}", s.path, s.line);
            }
            usage.notes.iter().for_each(|note| println!("{note}"));
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// A file's shape. "Never indexed" and "indexed, defines nothing" are printed
/// as different sentences, because they call for different next steps.
pub(crate) fn cmd_outline(index_db: &Path, path: &str) {
    match lookup::outline(index_db, path) {
        Ok(None) => {
            println!(
                "'{path}' is not in the code index - check the path is repository-relative, or \
                 the file was added after the index was last built"
            );
        }
        Ok(Some(names)) if names.is_empty() => {
            println!("'{path}' is indexed but defines no named symbols");
        }
        Ok(Some(names)) => {
            println!("{path} ({} definitions):", names.len());
            for (name, line) in &names {
                println!("  {line}: {name}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
