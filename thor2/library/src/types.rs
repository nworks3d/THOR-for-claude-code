/// What the librarian says when it will not do something: what is wrong, and
/// what to do instead. Never one without the other - a refusal that does not
/// say the way out is just a wall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub problem: String,
    pub fix: String,
}

impl Refusal {
    pub(crate) fn new(problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Refusal { problem: problem.into(), fix: fix.into() }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} - {}", self.problem, self.fix)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub name: String,
    pub note: String,
    pub created: String,
    /// Live entries. The count the listing shows is the count that exists.
    pub entries: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub shelf: String,
    /// One line. This is what a shelf listing shows, so it has to stand alone.
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    pub added: String,
    pub updated: String,
    pub retired: bool,
}

/// How a set of hits was found, so an answer can say which step reached it -
/// a prefix match is a weaker claim than an exact phrase and should read that
/// way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reached {
    Phrase,
    EveryWord,
    Prefix,
    /// Not every word was found, which is no reason to answer nothing: one
    /// absent word ("gym" in a five-word question) must not hide an entry
    /// that holds the other four.
    SomeWords { matched: usize, of: usize },
}

/// The answer to a search. There is no empty variant on purpose: a library
/// that says "nothing" when it holds the thing is the failure this replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Hits { reached: Reached, entries: Vec<Entry> },
    /// Nothing matched, but the search was aimed at one shelf, so here is that
    /// shelf to read.
    ShelfInstead { shelf: String, entries: Vec<Entry> },
    /// Nothing matched anywhere, so here is what the library holds at all.
    ShelvesInstead { shelves: Vec<Shelf> },
}

/// Where the library lives for a given event store: beside it, under its own
/// name. Derived in one place so no caller can invent a second location - and
/// deliberately a SEPARATE FILE, never a table inside the store.
pub fn default_path(store_db: &std::path::Path) -> std::path::PathBuf {
    store_db.parent().unwrap_or_else(|| std::path::Path::new(".")).join("library.db")
}
