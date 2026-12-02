use super::*;

impl<'a> Scanner<'a> {
    /// An expansion from char index `at` up to `next` (a command
    /// substitution, a backtick command, arithmetic): text of the current
    /// word, then skipped, with the commands it runs (`keep`, the char
    /// indices of each one's inside) kept to be read. A scanner that only
    /// looks for a `)` keeps nothing - it only notes that a word is open - so
    /// a deep nest costs no copy per level.
    fn expansion(&mut self, at: usize, next: usize, keep: Vec<(usize, usize)>) {
        let next = next.min(self.cs.len());
        if self.stop_on_close {
            self.word_open = true;
        } else {
            for (from, to) in keep {
                let end = self.at(to).min(self.s.len());
                let begin = self.at(from).min(end);
                self.cur.subs.push(self.s[begin..end].to_string());
            }
            let start = self.at(at);
            let raw = self.s[start..self.at(next).max(start)].to_string();
            self.push_str(&raw);
        }
        self.i = next;
    }

    /// A backtick command substitution at `i`.
    pub(crate) fn backtick(&mut self) {
        let at = self.i;
        let close = self.backtick_close(at + 1);
        self.expansion(at, close + 1, vec![(at + 1, close)]);
    }

    /// PowerShell only: a `(` that follows a character of the current word
    /// (`@(...)`, `$x.Add(1)`, `f(x)`), at `i`. Like `$(`, the group is part
    /// of the word and its commands are kept to be read, so the `)` that
    /// closes it never ends the command: `Start-Process p -ArgumentList
    /// @('-File','x.ps1') -WindowStyle Hidden -Wait` is one command, with the
    /// two flags after the array still its own. A `(` with no word open
    /// (`(cmd1; cmd2)`, `if (...)`) still opens a group of its own.
    pub(crate) fn paren_in_word(&mut self) {
        let at = self.i;
        let close = self.closing_paren(at + 1);
        let keep = if self.stop_on_close { Vec::new() } else { vec![(at + 1, close)] };
        self.expansion(at, close + 1, keep);
    }

    /// sh `$'...'` at `i`: a quoted word in which a backslash escapes any
    /// character, a quote included. Read as two plain quotes, `$'a\'b'` would
    /// open a string that is not there and hide the commands after it.
    pub(crate) fn ansi_c_quoted(&mut self) {
        let mut j = self.i + 2;
        let mut text = String::new();
        while let Some(c) = self.ch(j) {
            match c {
                '\\' => {
                    match self.ch(j + 1) {
                        Some('\'') => text.push('\''),
                        Some(n) => {
                            text.push('\\');
                            text.push(n);
                        }
                        None => text.push('\\'),
                    }
                    j += 2;
                }
                '\'' => {
                    j += 1;
                    break;
                }
                _ => {
                    text.push(c);
                    j += 1;
                }
            }
        }
        self.push_str(&text);
        self.i = j;
    }

    /// `$(`, `$((`, `<(`, `>(` and sh's `$[` at `i` (pointing at the
    /// `$`/`<`/`>`): one word of the current command, whose commands are kept
    /// to be read (see `dollar_paren_end` and `arith_end`).
    pub(crate) fn substitution(&mut self) {
        let at = self.i;
        let mut keep = Vec::new();
        let wanted = (!self.stop_on_close).then_some(&mut keep);
        let next = match (self.ch(at), self.ch(at + 1)) {
            (Some('$'), Some('[')) => self.arith_end(at + 2, ']', wanted) + 1,
            (Some('$'), _) => self.dollar_paren_end(at, wanted),
            _ => {
                let close = self.closing_paren(at + 2);
                if let Some(keep) = wanted {
                    keep.push((at + 2, close));
                }
                close + 1
            }
        };
        self.expansion(at, next, keep);
    }

    /// sh's arithmetic command `((...))` at `i`, when bash reads it as one:
    /// the paren after `((` closes right before a second `)`. Then it is one
    /// word, whose `<<` is a shift and never a heredoc, and whose own
    /// commands are kept; `true`. Otherwise - `((cmd) )` is two nested
    /// subshells, as bash runs it - `false`, and nothing is read.
    pub(crate) fn arithmetic_command(&mut self) -> bool {
        let at = self.i;
        let inner = self.arith_match(at + 1);
        if self.ch(inner + 1) != Some(')') {
            return false;
        }
        let mut keep = Vec::new();
        if !self.stop_on_close {
            self.arith_end(at + 2, ')', Some(&mut keep));
        }
        self.expansion(at, inner + 2, keep);
        true
    }

    pub(crate) fn single_quoted(&mut self) {
        let mut j = self.i + 1;
        let mut text = String::new();
        while let Some(c) = self.ch(j) {
            if c == '\'' {
                if self.d == Dialect::PowerShell && self.ch(j + 1) == Some('\'') {
                    text.push('\'');
                    j += 2;
                    continue;
                }
                j += 1;
                break;
            }
            text.push(c);
            j += 1;
        }
        self.push_str(&text);
        self.i = j;
    }

    pub(crate) fn double_quoted(&mut self) {
        self.i += 1;
        self.word_open = true;
        while let Some(c) = self.ch(self.i) {
            match c {
                '"' => {
                    if self.d == Dialect::PowerShell && self.ch(self.i + 1) == Some('"') {
                        self.push('"');
                        self.i += 2;
                        continue;
                    }
                    self.i += 1;
                    return;
                }
                '\\' if self.d == Dialect::Sh => {
                    match self.ch(self.i + 1) {
                        Some(n @ ('"' | '\\' | '$' | '`')) => self.push(n),
                        Some('\n') => {}
                        Some(n) => {
                            self.push('\\');
                            self.push(n);
                        }
                        None => self.push('\\'),
                    }
                    self.i += 2;
                }
                '`' if self.d == Dialect::PowerShell => {
                    if let Some(n) = self.ch(self.i + 1) {
                        self.push(n);
                    }
                    self.i += 2;
                }
                '`' => self.backtick(),
                '$' if self.ch(self.i + 1) == Some('(') => self.substitution(),
                _ => {
                    self.push(c);
                    self.i += 1;
                }
            }
        }
    }

    /// PowerShell here-string `@'...'@` / `@"..."@`: data up to a line that
    /// starts with the closing pair.
    pub(crate) fn here_string(&mut self) {
        let quote = self.ch(self.i + 1).unwrap_or('\'');
        let close = format!("\n{quote}@");
        let body_start = self.at(self.i + 2);
        match self.s[body_start..].find(&close) {
            Some(off) => {
                let body = self.s[body_start..body_start + off].to_string();
                self.push_str(&body);
                let end_byte = body_start + off + close.len();
                self.i = self.index_of_byte(end_byte);
            }
            None => {
                let body = self.s[body_start..].to_string();
                self.push_str(&body);
                self.i = self.cs.len();
            }
        }
    }

    pub(crate) fn heredoc_operator(&mut self) {
        // at `<<`, not `<<<`
        self.end_word();
        self.i += 2;
        let strip_tabs = self.ch(self.i) == Some('-');
        if strip_tabs {
            self.i += 1;
        }
        while matches!(self.ch(self.i), Some(' ' | '\t')) {
            self.i += 1;
        }
        let mut delim = String::new();
        while let Some(c) = self.ch(self.i) {
            match c {
                '\'' | '"' => {
                    let q = c;
                    self.i += 1;
                    while let Some(x) = self.ch(self.i) {
                        self.i += 1;
                        if x == q {
                            break;
                        }
                        delim.push(x);
                    }
                }
                '\\' => {
                    if let Some(x) = self.ch(self.i + 1) {
                        delim.push(x);
                    }
                    self.i += 2;
                }
                c if c.is_whitespace() || ";|&<>()".contains(c) => break,
                _ => {
                    delim.push(c);
                    self.i += 1;
                }
            }
        }
        if !delim.is_empty() {
            let idx = self.out.len();
            self.pending.push((delim, strip_tabs, idx));
        }
    }

    /// Called right after a newline was consumed: read every pending heredoc
    /// body, in order, and hand each to the segment that declared it.
    pub(crate) fn heredoc_bodies(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        for (delim, strip_tabs, idx) in pending {
            let mut body = String::new();
            loop {
                if self.i >= self.cs.len() {
                    break;
                }
                let line_start = self.at(self.i);
                let nl = self.s[line_start..].find('\n').map(|o| line_start + o);
                let line_end = nl.unwrap_or(self.s.len());
                let line = self.s[line_start..line_end].trim_end_matches('\r');
                let cmp = if strip_tabs { line.trim_start_matches('\t') } else { line };
                let next_byte = nl.map(|b| b + 1).unwrap_or(self.s.len());
                self.i = self.index_of_byte(next_byte);
                if cmp == delim {
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
            if let Some(r) = self.out.get_mut(idx) {
                r.heredoc.push_str(&body);
            } else {
                self.cur.heredoc.push_str(&body);
            }
        }
        self.cur.start = self.at(self.i);
    }
}
