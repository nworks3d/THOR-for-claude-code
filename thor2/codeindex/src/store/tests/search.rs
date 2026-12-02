use super::*;

// ---- where_used: every call counts, also next to the definition --------

/// 12.2 end to end: the definition and its calls sit in one 200-line chunk,
/// and where_used must still name every call.
#[test]
fn where_used_counts_calls_in_the_same_chunk_as_the_definition() {
    let repo = TestRepo::init();
    repo.write("lib.rs", "fn helper() {}\nfn main() {\n    helper();\n    helper();\n}\n");
    repo.commit("initial");
    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let usage = crate::symbols::where_used(&store, "helper", 30).unwrap();

    assert_eq!(usage.defined_at.iter().map(|s| s.line).collect::<Vec<_>>(), vec![1]);
    assert_eq!(usage.referenced_at.iter().map(|s| s.line).collect::<Vec<_>>(), vec![3, 4], "{usage:?}");
}

/// A list cut at the limit says how many more exist, and every answer
/// says what counts as a use here.
#[test]
fn a_where_used_list_cut_at_the_limit_says_how_many_more_exist() {
    let repo = TestRepo::init();
    let mut body = String::from("fn helper() {}\n");
    for i in 0..5 {
        body.push_str(&format!("fn caller{i}() {{ helper(); }}\n"));
    }
    repo.write("lib.rs", &body);
    repo.commit("initial");
    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let cut = crate::symbols::where_used(&store, "helper", 2).unwrap();
    assert_eq!((cut.referenced_at.len(), cut.referenced_total), (2, 5));
    assert!(cut.more_exist());
    let said = cut.notes().join("\n");
    assert!(said.contains("used at: 2 of 5 are shown") && said.contains("3 more exist"), "{said}");
    assert!(!said.contains("defined at:"), "the definition list was not cut: {said}");
    assert!(said.contains("right in front of an opening bracket"), "{said}");
    assert!(said.contains("does not prove that nothing else uses it"), "{said}");

    let whole = crate::symbols::where_used(&store, "helper", 30).unwrap();
    assert!(!whole.more_exist());
    let said = whole.notes().join("\n");
    assert!(!said.contains("more exist"), "{said}");
    assert!(said.contains("What counts as a use here"), "the definition of a use is always said: {said}");
}

#[test]
fn a_search_cut_at_the_limit_says_more_exist_and_a_whole_one_does_not() {
    let repo = TestRepo::init();
    for name in ["a.txt", "b.txt", "c.txt"] {
        repo.write(name, "the needle is here");
    }
    repo.commit("initial");
    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let cut = search(&store, repo.path(), "needle", 2).unwrap();
    assert_eq!(cut.hits.len(), 2);
    assert!(cut.more_exist);
    assert!(cut.note().is_some_and(|n| n.contains("first 2") && n.contains("more exist")), "{:?}", cut.note());

    let whole = search(&store, repo.path(), "needle", 3).unwrap();
    assert_eq!(whole.hits.len(), 3);
    assert!(!whole.more_exist && whole.note().is_none());
}

// ---- chunk-level provenance travels with every hit --------------------

#[test]
fn every_search_hit_carries_the_commit_its_content_came_from() {
    let repo = TestRepo::init();
    repo.write("a.txt", "findable text here");
    let commit = repo.commit("initial");

    let mut store = Store::in_memory().unwrap();
    build_full(&mut store, repo.path()).unwrap();

    let answer = search(&store, repo.path(), "findable", 10).unwrap();
    assert_eq!(answer.hits.len(), 1);
    assert_eq!(answer.hits[0].commit_id, commit);
    assert_eq!(answer.hits[0].path, "a.txt");
}

// ------------------------------------------------------------ excerpts

/// Chunks are 200 lines, which is right for storage and far too much for an
/// answer: this tool says WHERE something is written so the reader opens the
/// real file, and a two-hit search must not arrive as 400 lines of source.
#[test]
fn a_hit_answers_with_the_matching_lines_not_the_whole_chunk() {
    let mut body = String::new();
    for i in 1..=200 {
        body.push_str(&format!("line {i} of filler\n"));
    }
    body.push_str("the needle lives here\n");

    let (text, start, end) = excerpt_around_match(&body, 1, "needle");
    assert!(text.contains("the needle lives here"), "the matching line must be in the excerpt");
    let lines = text.lines().count();
    assert!(lines <= EXCERPT_CONTEXT * 2 + 1, "excerpt must stay small, got {lines} lines");
    assert!(
        lines < body.lines().count() / 10,
        "an excerpt of a 201-line chunk must be a small fraction of it, got {lines}"
    );
    assert_eq!(end, 201, "the last kept line is the match itself");
    assert_eq!(start, 201 - EXCERPT_CONTEXT as i64, "context above the match is kept");
}

/// Line numbers must describe the EXCERPT, not the chunk it came from -
/// a number that points somewhere else is worse than no number.
#[test]
fn the_reported_lines_are_the_excerpts_own_absolute_lines() {
    let body = "a\nb\nTARGET\nd\ne\n";
    // This chunk starts at line 101 of its file.
    let (text, start, end) = excerpt_around_match(body, 101, "target");
    assert!(text.contains("TARGET"), "case-insensitive match, like the SQL side");
    assert_eq!(start, 101, "three lines of context above line 3 clamps to the chunk start");
    assert_eq!(end, 105);
}

/// Two matches far apart must not read as one continuous piece of file.
#[test]
fn separated_matches_are_shown_with_an_explicit_gap() {
    let mut body = String::from("hit one\n");
    for i in 0..50 {
        body.push_str(&format!("filler {i}\n"));
    }
    body.push_str("hit two\n");

    let (text, _, _) = excerpt_around_match(&body, 1, "hit");
    assert!(text.contains("hit one") && text.contains("hit two"));
    assert!(text.contains("..."), "a gap between kept runs must be marked: {text}");
    assert!(text.lines().count() < 20, "still an excerpt, not the chunk");
}

/// The SQL matches the query as a substring of the whole chunk text, so a query
/// that spans two lines is a hit. The excerpt must show the lines it spans, not
/// fall back to the head of the chunk.
#[test]
fn a_query_spanning_two_lines_is_excerpted_where_it_is() {
    let mut body = String::new();
    for i in 1..=40 {
        body.push_str(&format!("filler {i}\n"));
    }
    body.push_str("first half\nsecond half\n");
    for i in 41..=80 {
        body.push_str(&format!("filler {i}\n"));
    }

    let (text, start, end) = excerpt_around_match(&body, 1, "first half\nsecond half");
    assert!(text.contains("first half") && text.contains("second half"), "{text}");
    assert_eq!((start, end), (38, 45), "three lines of context around lines 41 and 42");
}

/// The SQL folds ASCII case only, and the excerpt does the same: an ASCII
/// query in another case still finds its line.
#[test]
fn the_excerpt_folds_case_exactly_as_the_search_does() {
    let (text, _, _) = excerpt_around_match("Caf\u{c9} one\ncafe two\n", 1, "CAFE");
    assert!(text.contains("cafe two"), "{text}");
}
