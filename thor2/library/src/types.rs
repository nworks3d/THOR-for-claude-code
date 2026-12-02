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
    /// Not every word was found, and that is not a reason to answer nothing.
    ///
    /// Why: "eiwit training spier
    /// creatine gym" returned nothing at all, on a library holding an entry
    /// about protein and creatine - because one word of the five ("gym") was
    /// absent, and every step before this one demands ALL of them. A search
    /// that only answers a perfect question is a search you have to guess
    /// your way into.
    SomeWords { matched: usize, of: usize },
}

impl Reached {
    pub fn as_str(self) -> &'static str {
        match self {
            Reached::Phrase => "on the exact phrase",
            Reached::EveryWord => "on every word you used",
            Reached::Prefix => "on the start of your words, so these are near misses on wording",
            Reached::SomeWords { matched, of } => {
                // Leaked as a leading number by `render_found`, because a
                // &'static str cannot carry a count.
                let _ = (matched, of);
                "on some of your words - the rest of what you typed is not in here"
            }
        }
    }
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
