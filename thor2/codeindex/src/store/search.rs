use super::*;

/// One hit from `search`, with the file it came from and the commit that
/// content was read at.
///
/// `text` is an EXCERPT around the matching lines, not the whole stored
/// chunk. Chunks are 200 lines, which is the right size to store and far too
/// much to answer with: this tool's own job is to say WHERE something is
/// written so the reader can open the real file, and a two-hit answer must not
/// arrive as 400 lines of source. That is the noise this whole rebuild
/// exists to refuse. `start_line`/`end_line` describe the excerpt, so a line
/// number still points where it says it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub path: String,
    pub commit_id: String,
    pub chunk_index: i64,
    pub start_line: i64,
    pub end_line: i64,
    pub text: String,
}

/// Lines of context kept either side of a matching line. Enough to see what
/// the match sits in (a signature, the head of a block) without handing back
/// the file.
pub(crate) const EXCERPT_CONTEXT: usize = 3;

/// Cut `chunk_text` down to the lines that match `query`, plus
/// `EXCERPT_CONTEXT` either side, merging runs that overlap. Returns the
/// excerpt and its own absolute 1-based start and end line.
///
/// A match is the one the SQL makes: the query as a substring of the chunk
/// text, ASCII case folded, so a query that spans two lines is found too. The
/// chunk only reaches this function because the SQL matched it, so no match
/// here means the two definitions drifted apart; that is caught by a debug
/// assertion, and the first window is returned rather than nothing (an empty
/// excerpt would read as "found it, but it is blank").
pub(crate) fn excerpt_around_match(chunk_text: &str, chunk_start_line: i64, query: &str) -> (String, i64, i64) {
    let lines: Vec<&str> = chunk_text.lines().collect();
    if lines.is_empty() {
        return (String::new(), chunk_start_line, chunk_start_line);
    }

    let matching = matching_lines(chunk_text, query);
    debug_assert!(
        !matching.is_empty() || query.is_empty(),
        "the SQL matched this chunk but the excerpt found no match for {query:?}"
    );

    let keep: Vec<usize> = if matching.is_empty() {
        (0..lines.len().min(EXCERPT_CONTEXT * 2 + 1)).collect()
    } else {
        let mut keep = std::collections::BTreeSet::new();
        for &i in &matching {
            let from = i.saturating_sub(EXCERPT_CONTEXT);
            let to = (i + EXCERPT_CONTEXT).min(lines.len() - 1);
            for j in from..=to {
                keep.insert(j);
            }
        }
        keep.into_iter().collect()
    };

    let first = *keep.first().unwrap_or(&0);
    let last = *keep.last().unwrap_or(&0);

    // Runs that are not contiguous get an explicit gap marker, so nobody
    // reads two separate regions as one continuous piece of the file.
    let mut out = String::new();
    let mut previous: Option<usize> = None;
    for &i in &keep {
        if let Some(p) = previous {
            if i != p + 1 {
                out.push_str("...\n");
            }
        }
        out.push_str(lines[i]);
        out.push('\n');
        previous = Some(i);
    }

    (out, chunk_start_line + first as i64, chunk_start_line + last as i64)
}

/// The indexes of the lines of `chunk_text` that any occurrence of `query`
/// touches, found the way the SQL `LIKE` finds it: a substring of the whole
/// text, ASCII case folded.
fn matching_lines(chunk_text: &str, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let haystack = chunk_text.to_ascii_lowercase();
    let needle = query.to_ascii_lowercase();
    let mut line_starts = Vec::new();
    let mut offset = 0;
    for segment in chunk_text.split_inclusive('\n') {
        line_starts.push(offset);
        offset += segment.len();
    }
    let line_of = |byte: usize| line_starts.partition_point(|start| *start <= byte) - 1;
    let mut touched = std::collections::BTreeSet::new();
    for (at, found) in haystack.match_indices(&needle) {
        touched.extend(line_of(at)..=line_of(at + found.len() - 1));
    }
    touched.into_iter().collect()
}

/// Everything `search` answers with: the hits, AND where they came from.
/// Requirement 2 again - a hit's text is never handed back without also
/// saying what commit produced it and whether the working copy has moved on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchAnswer {
    pub hits: Vec<SearchHit>,
    pub provenance: Provenance,
    /// More matching places exist than `hits` holds: the limit cut the list
    /// (in path order). Without this a cut list reads as the whole answer.
    pub more_exist: bool,
}

impl SearchAnswer {
    /// The plain sentence that belongs under the hits when the limit cut them.
    pub fn note(&self) -> Option<String> {
        self.more_exist.then(|| {
            format!(
                "Only the first {} matching place(s) are shown, in path order, and more exist. Search again with a more specific word, or ask for a larger limit.",
                self.hits.len()
            )
        })
    }
}

/// Case-insensitive substring search over stored chunk text - an archive
/// lookup, not a ranked retrieval system (see the module docs on `Store`).
/// `%` and `_` in `query` are matched literally by escaping them for SQL
/// LIKE, so a query containing them searches for that literal text rather
/// than acting as a wildcard.
pub fn search(
    store: &Store,
    path: &Path,
    query: &str,
    limit: usize,
) -> Result<SearchAnswer, CodeIndexError> {
    let provenance = provenance(store, path)?;
    let escaped = query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let pattern = format!("%{escaped}%");

    let mut stmt = store.conn.prepare(
        "SELECT f.path, f.commit_id, c.chunk_index, c.start_line, c.end_line, c.text
         FROM chunk c JOIN file f ON f.id = c.file_id
         WHERE c.text LIKE ?1 ESCAPE '\\' COLLATE NOCASE
         ORDER BY f.path, c.chunk_index
         LIMIT ?2",
    )?;
    // One row more than asked for: that is how a cut list is told from a whole one.
    let fetch = i64::try_from(limit).unwrap_or(i64::MAX - 1).saturating_add(1);
    let mut hits = stmt
        .query_map(params![pattern, fetch], |row| {
            let chunk_start: i64 = row.get(3)?;
            let chunk_text: String = row.get(5)?;
            // Answer with the matching lines, not the 200-line chunk they
            // were stored in - see `SearchHit`'s own doc comment.
            let (text, start_line, end_line) = excerpt_around_match(&chunk_text, chunk_start, query);
            Ok(SearchHit {
                path: row.get(0)?,
                commit_id: row.get(1)?,
                chunk_index: row.get(2)?,
                start_line,
                end_line,
                text,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let more_exist = hits.len() > limit;
    hits.truncate(limit);

    Ok(SearchAnswer { hits, provenance, more_exist })
}
