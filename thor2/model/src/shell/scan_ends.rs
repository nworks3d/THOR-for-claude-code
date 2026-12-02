use super::*;

impl<'a> Scanner<'a> {
    /// Char index of the `)` closing a `$(` whose inside starts at `from`,
    /// found by scanning that inside with the full scanner, so a quote or a
    /// parenthesis inside a heredoc body there can never end it early or late.
    /// Nested `MAX_NEST` deep, it stops following them: the `)` is then
    /// found by counting parentheses outside quotes, and `too_deep` says so
    /// (the call is then also read flat - see this module's doc comment,
    /// "WHERE READING STOPS"). Without that stop, two thousand `$(` in a row
    /// overflowed the hook's stack, and a crashed hook lets the call through.
    /// Found once per text (`Memo`).
    pub(crate) fn closing_paren(&mut self, from: usize) -> usize {
        let known = self.memo.borrow().closes.get(&from).copied();
        let (close, deep) = match known {
            Some(found) => found,
            None if self.nest + 1 >= MAX_NEST => (self.balanced_close(from, ')'), true),
            None => {
                let mut inner = Scanner::over(self.s, Rc::clone(&self.cs), Rc::clone(&self.memo), self.d, self.nest + 1);
                inner.i = from;
                inner.cur.start = self.at(from);
                inner.stop_on_close = true;
                let close = inner.scan();
                (close, inner.too_deep)
            }
        };
        self.memo.borrow_mut().closes.insert(from, (close, deep));
        self.too_deep |= deep;
        close
    }

    /// Char index of the `closer` (`)` or `]`) that ends an arithmetic text
    /// whose inside starts at char index `from` - the end of the text when
    /// none does - read as bash reads `((...))`, `$((...))` and `$[...]`:
    /// parens (or brackets) counted, quotes and backslashes skipped, `${...}`
    /// skipped whole, and a `<<` a shift, never a heredoc. The commands in it
    /// still run: with `keep`, the inside of each `$(...)` and backtick
    /// command is kept there (as char indices). Past `MAX_NEST` levels it
    /// only counts, and says so in `too_deep`.
    pub(crate) fn arith_end(&mut self, from: usize, closer: char, mut keep: Option<&mut Vec<(usize, usize)>>) -> usize {
        if self.nest + 1 >= MAX_NEST {
            self.too_deep = true;
            return self.balanced_close(from, closer);
        }
        self.nest += 1;
        let opener = if closer == ']' { '[' } else { '(' };
        let mut opens: Vec<usize> = Vec::new();
        let mut j = from;
        let end = loop {
            let Some(c) = self.ch(j) else { break self.cs.len() };
            match c {
                '\\' => j += 2,
                '\'' => j = self.after_quote(j + 1),
                '"' => j = self.after_double_quote(j + 1, keep.as_deref_mut()),
                '`' => {
                    let close = self.backtick_close(j + 1);
                    if let Some(keep) = keep.as_deref_mut() {
                        keep.push((j + 1, close));
                    }
                    j = close + 1;
                }
                '$' if self.ch(j + 1) == Some('(') => j = self.dollar_paren_end(j, keep.as_deref_mut()),
                '$' if self.ch(j + 1) == Some('[') => j = self.arith_end(j + 2, ']', keep.as_deref_mut()) + 1,
                '$' if self.ch(j + 1) == Some('{') => j = self.balanced_close(j + 2, '}') + 1,
                c if c == opener => {
                    // A pair already matched is skipped whole - unless its
                    // commands are wanted.
                    let known = if keep.is_none() && closer == ')' { self.memo.borrow().parens.get(&j).copied() } else { None };
                    match known {
                        Some(close) => j = close + 1,
                        None => {
                            opens.push(j);
                            j += 1;
                        }
                    }
                }
                c if c == closer => match opens.pop() {
                    None => break j,
                    Some(open) => {
                        if closer == ')' {
                            self.memo.borrow_mut().parens.insert(open, j);
                        }
                        j += 1;
                    }
                },
                _ => j += 1,
            }
        };
        self.nest -= 1;
        end
    }

    /// Char index of the `)` matching the arithmetic `(` at char index
    /// `open` (`arith_end`), found once per text.
    pub(crate) fn arith_match(&mut self, open: usize) -> usize {
        let known = self.memo.borrow().parens.get(&open).copied();
        if let Some(close) = known {
            return close;
        }
        let close = self.arith_end(open + 1, ')', None);
        self.memo.borrow_mut().parens.insert(open, close);
        close
    }

    /// A `$(` at char index `at` (the `$`), read as bash reads it. In sh,
    /// `$((...))` is arithmetic when the paren after `$((` closes right before
    /// the last `)`; otherwise - `$((cmd) )` - it is a command substitution of
    /// its whole inside, which bash finds as a matched pair. Every other `$(`
    /// closes where `closing_paren` finds its `)`. Returns the char index
    /// just past it; with `keep`, the commands it runs are kept there.
    pub(crate) fn dollar_paren_end(&mut self, at: usize, keep: Option<&mut Vec<(usize, usize)>>) -> usize {
        if self.d == Dialect::Sh && self.ch(at + 2) == Some('(') {
            let inner = self.arith_match(at + 2);
            if self.ch(inner + 1) == Some(')') {
                if keep.is_some() {
                    self.arith_end(at + 3, ')', keep);
                }
                return inner + 2;
            }
            let close = self.arith_end(at + 2, ')', None);
            if let Some(keep) = keep {
                keep.push((at + 2, close));
            }
            return close + 1;
        }
        let close = self.closing_paren(at + 2);
        if let Some(keep) = keep {
            keep.push((at + 2, close));
        }
        close + 1
    }

    /// Char index just past the `'` closing a single-quoted text whose inside
    /// starts at `from` (the end of the text when none does).
    fn after_quote(&self, from: usize) -> usize {
        let mut j = from;
        while let Some(c) = self.ch(j) {
            j += 1;
            if c == '\'' {
                return j;
            }
        }
        self.cs.len()
    }

    /// Char index just past the `"` closing a double-quoted text in
    /// arithmetic whose inside starts at `from`. Its `$(...)` and backtick
    /// commands run: with `keep`, they are kept there.
    fn after_double_quote(&mut self, from: usize, mut keep: Option<&mut Vec<(usize, usize)>>) -> usize {
        let mut j = from;
        while let Some(c) = self.ch(j) {
            match c {
                '\\' => j += 2,
                '"' => return j + 1,
                '`' => {
                    let close = self.backtick_close(j + 1);
                    if let Some(keep) = keep.as_deref_mut() {
                        keep.push((j + 1, close));
                    }
                    j = close + 1;
                }
                '$' if self.ch(j + 1) == Some('(') => j = self.dollar_paren_end(j, keep.as_deref_mut()),
                _ => j += 1,
            }
        }
        self.cs.len()
    }
    /// PowerShell: whether a `(` with no word open is an argument of the
    /// command being read (it already has words, and the first is no
    /// keyword that takes a condition or parameter group) rather than a group
    /// of its own (`(a; b)`, `if (...)`, `foreach (...)`).
    pub(crate) fn is_argument_paren(&self) -> bool {
        const GROUP_KEYWORDS: &[&str] =
            &["if", "elseif", "while", "until", "for", "foreach", "switch", "catch", "trap", "function", "filter", "param", "using", "do"];
        match self.cur.words.first() {
            Some(first) => !GROUP_KEYWORDS.iter().any(|k| first.eq_ignore_ascii_case(k)),
            None => false,
        }
    }

    /// The index of the `}` closing the `{` at `open` when only digits and
    /// commas stand between them (`{2014}`, `{1,3}`); `None` for anything else.
    pub(crate) fn counted_brace_end(&self, open: usize) -> Option<usize> {
        let mut k = open + 1;
        while matches!(self.ch(k), Some('0'..='9' | ',')) {
            k += 1;
        }
        (k > open + 1 && self.ch(k) == Some('}')).then_some(k)
    }

    /// Char index of the `close` (`)`, `]` or `}`) that balances an already
    /// opened `(`, `[` or `{` whose inside starts at char index `from`,
    /// skipping quoted regions - or the end of the text when none does. Never
    /// nests: one pass.
    fn balanced_close(&self, from: usize, close: char) -> usize {
        let open = match close {
            ']' => '[',
            '}' => '{',
            _ => '(',
        };
        let mut depth = 1usize;
        let mut j = from;
        while let Some(c) = self.ch(j) {
            match c {
                '\'' => {
                    j += 1;
                    while let Some(q) = self.ch(j) {
                        j += 1;
                        if q == '\'' {
                            break;
                        }
                    }
                    continue;
                }
                '"' => {
                    j += 1;
                    while let Some(q) = self.ch(j) {
                        if q == '\\' && self.d == Dialect::Sh {
                            j += 2;
                            continue;
                        }
                        j += 1;
                        if q == '"' {
                            break;
                        }
                    }
                    continue;
                }
                '\\' if self.d == Dialect::Sh => {
                    j += 2;
                    continue;
                }
                c if c == open => depth += 1,
                c if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        return j;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        self.cs.len()
    }

    /// Char index of the backtick closing one whose inside starts at char
    /// index `from`, or the end of the text when none does.
    pub(crate) fn backtick_close(&self, from: usize) -> usize {
        let mut j = from;
        while let Some(c) = self.ch(j) {
            if c == '\\' {
                j += 2;
                continue;
            }
            if c == '`' {
                return j;
            }
            j += 1;
        }
        self.cs.len()
    }
}
