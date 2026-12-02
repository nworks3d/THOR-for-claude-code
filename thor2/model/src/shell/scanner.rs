use super::*;

// ------------------------------------------------------------------ scanner

/// One simple command as the scanner cut it, before it becomes a `Segment`.
pub(crate) struct Raw {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) words: Vec<String>,
    pub(crate) pipeline: usize,
    pub(crate) heredoc: String,
    pub(crate) subs: Vec<String>,
    /// `(target, append)` of every `>`/`>>` redirection.
    pub(crate) redirects: Vec<(String, bool)>,
    /// PowerShell only: the brace that ended this segment.
    pub(crate) closed_by: Option<char>,
    /// The separator this segment's text ended with.
    pub(crate) ended_by: Sep,
}

impl Raw {
    fn new(start: usize, pipeline: usize) -> Self {
        Raw {
            start,
            end: start,
            words: Vec::new(),
            pipeline,
            heredoc: String::new(),
            subs: Vec::new(),
            redirects: Vec::new(),
            closed_by: None,
            ended_by: Sep::End,
        }
    }
}

/// What the next word is, after a redirection operator.
#[derive(Clone, Copy)]
pub(crate) enum Pending {
    /// The file a `>`/`>>` writes.
    Out(bool),
    /// After `>&`: a file descriptor (dropped) or, rarely, a file.
    Dup,
    /// The file a `<` reads: not a word of the command.
    In,
}

pub(crate) struct Scanner<'a> {
    pub(crate) s: &'a str,
    /// The text's characters with their byte offsets, shared with every
    /// scanner nested inside this one: collected once per text, never once
    /// per `$(` (twenty thousand `$(:)` in a row would otherwise cost twenty
    /// thousand copies of the whole call).
    pub(crate) cs: Rc<[(usize, char)]>,
    pub(crate) d: Dialect,
    pub(crate) i: usize,
    pub(crate) out: Vec<Raw>,
    pipeline: usize,
    pub(crate) cur: Raw,
    word: String,
    pub(crate) word_open: bool,
    pub(crate) pending: Vec<(String, bool, usize)>,
    pub(crate) redirect: Option<Pending>,
    /// Scanning the inside of `$(`: stop at the `)` that closes it. Such a
    /// scanner only looks for that `)` and builds no text of its own.
    pub(crate) stop_on_close: bool,
    pub(crate) paren_depth: usize,
    /// How many `$(`/`<(`/`>(` and arithmetic levels deep this scanner sits
    /// (0: the text itself).
    pub(crate) nest: usize,
    /// A nested command ran deeper than `MAX_NEST`, so where it closes was
    /// not read in full.
    pub(crate) too_deep: bool,
    /// What reading this text has already found, shared with every scanner
    /// nested inside it.
    pub(crate) memo: Rc<RefCell<Memo>>,
}

/// Where a `$(` closes, and which `)` matches a `(` in arithmetic, found
/// once per text. Deciding whether `((` is arithmetic reads ahead to its
/// matching `)`, and a nested command read ahead is met again by the scanner
/// after it: without this, a run of `((` or a nest of `$((` would read the
/// same text again at every step, and the cost would double at every level.
#[derive(Default)]
pub(crate) struct Memo {
    /// Char index just after `$(` -> the char index of the `)` closing it,
    /// and whether reading it ran past `MAX_NEST`.
    pub(crate) closes: HashMap<usize, (usize, bool)>,
    /// Char index of a `(` in arithmetic -> the char index of its `)`.
    pub(crate) parens: HashMap<usize, usize>,
}

impl<'a> Scanner<'a> {
    pub(crate) fn new(s: &'a str, d: Dialect) -> Self {
        Scanner::over(s, s.char_indices().collect::<Vec<_>>().into(), Rc::default(), d, 0)
    }

    pub(crate) fn over(s: &'a str, cs: Rc<[(usize, char)]>, memo: Rc<RefCell<Memo>>, d: Dialect, nest: usize) -> Self {
        Scanner {
            s,
            cs,
            d,
            i: 0,
            out: Vec::new(),
            pipeline: 0,
            cur: Raw::new(0, 0),
            word: String::new(),
            word_open: false,
            pending: Vec::new(),
            redirect: None,
            stop_on_close: false,
            paren_depth: 0,
            nest,
            too_deep: false,
            memo,
        }
    }

    pub(crate) fn ch(&self, k: usize) -> Option<char> {
        self.cs.get(k).map(|x| x.1)
    }
    pub(crate) fn at(&self, k: usize) -> usize {
        self.cs.get(k).map(|x| x.0).unwrap_or(self.s.len())
    }
    /// The char index of the first character at or after byte `byte` (the
    /// end of the text when there is none): a binary search, never a walk
    /// from the start - a call of ten thousand heredocs would pay one walk
    /// per line of every body.
    pub(crate) fn index_of_byte(&self, byte: usize) -> usize {
        self.cs.partition_point(|x| x.0 < byte)
    }
    pub(crate) fn push(&mut self, c: char) {
        self.word.push(c);
        self.word_open = true;
    }
    pub(crate) fn push_str(&mut self, t: &str) {
        self.word.push_str(t);
        self.word_open = true;
    }
    pub(crate) fn end_word(&mut self) {
        if !self.word_open {
            return;
        }
        let w = std::mem::take(&mut self.word);
        self.word_open = false;
        match self.redirect.take() {
            None => self.cur.words.push(w),
            Some(Pending::Out(append)) => self.cur.redirects.push((w, append)),
            Some(Pending::Dup) => {
                if !(w == "-" || w.chars().all(|c| c.is_ascii_digit())) {
                    self.cur.redirects.push((w, false));
                }
            }
            Some(Pending::In) => {}
        }
    }
    /// A word that is only a file descriptor number (`2` in `2>`), or
    /// PowerShell's `*` stream, is part of the redirection, never a word.
    pub(crate) fn drop_fd_prefix(&mut self) {
        if self.word_open && (self.word == "*" || (!self.word.is_empty() && self.word.chars().all(|c| c.is_ascii_digit()))) {
            self.word.clear();
            self.word_open = false;
        }
    }
    /// End the current simple command at char index `here`, at separator
    /// `sep`; the next one starts at `next`. Only `|` and `|&` keep the next
    /// one in the same pipeline.
    pub(crate) fn cut(&mut self, here: usize, next: usize, sep: Sep) {
        self.end_word();
        self.redirect = None;
        self.cur.end = self.at(here);
        self.cur.ended_by = sep;
        if sep != Sep::Pipe {
            self.pipeline += 1;
        }
        let fresh = Raw::new(self.at(next), self.pipeline);
        let done = std::mem::replace(&mut self.cur, fresh);
        self.out.push(done);
    }
}
