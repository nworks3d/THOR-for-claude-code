use super::*;

impl<'a> Scanner<'a> {
    /// Every simple command of the text, and whether a nested command ran
    /// deeper than `MAX_NEST`.
    pub(crate) fn run(mut self) -> (Vec<Raw>, bool) {
        self.scan();
        let end = self.cs.len();
        self.cut(end, end, Sep::End);
        (self.out, self.too_deep)
    }

    /// The main loop; returns the char index it stopped at (the closing `)`
    /// in `stop_on_close` mode, the end of the text otherwise).
    pub(crate) fn scan(&mut self) -> usize {
        let sh = self.d == Dialect::Sh;
        let ps = self.d == Dialect::PowerShell;
        while let Some(c) = self.ch(self.i) {
            let i = self.i;
            match c {
                '\n' => {
                    self.cut(i, i + 1, Sep::Newline);
                    self.i += 1;
                    if !self.pending.is_empty() {
                        self.heredoc_bodies();
                    }
                }
                ' ' | '\t' | '\r' => {
                    self.end_word();
                    self.i += 1;
                }
                '#' if !self.word_open => {
                    while let Some(x) = self.ch(self.i) {
                        if x == '\n' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                '\\' if sh => {
                    match self.ch(i + 1) {
                        Some('\n') => {}
                        Some(n) => self.push(n),
                        None => {}
                    }
                    self.i += 2;
                }
                '`' if ps => {
                    match self.ch(i + 1) {
                        Some('\n') => {}
                        Some(n) => self.push(n),
                        None => {}
                    }
                    self.i += 2;
                }
                '`' => self.backtick(),
                '\'' => self.single_quoted(),
                '"' => self.double_quoted(),
                '@' if ps && matches!(self.ch(i + 1), Some('\'' | '"')) && matches!(self.ch(i + 2), Some('\n' | '\r')) => {
                    self.here_string()
                }
                '$' if sh && self.ch(i + 1) == Some('\'') => self.ansi_c_quoted(),
                '$' if self.ch(i + 1) == Some('(') => self.substitution(),
                '$' if sh && self.ch(i + 1) == Some('[') => self.substitution(),
                '<' | '>' if sh && self.ch(i + 1) == Some('(') => self.substitution(),
                '<' if ps && self.ch(i + 1) == Some('#') => {
                    let from = self.at(i);
                    match self.s[from..].find("#>") {
                        Some(off) => self.i = self.index_of_byte(from + off + 2),
                        None => self.i = self.cs.len(),
                    }
                }
                '<' if sh && self.ch(i + 1) == Some('<') && self.ch(i + 2) != Some('<') => self.heredoc_operator(),
                '<' => {
                    self.drop_fd_prefix();
                    self.end_word();
                    if self.ch(i + 1) == Some('<') && self.ch(i + 2) == Some('<') {
                        // A here-string: the text that follows is the
                        // command's input, kept as a word of it.
                        self.i += 3;
                    } else {
                        self.i += 1;
                        self.redirect = Some(Pending::In);
                    }
                }
                '>' => {
                    self.drop_fd_prefix();
                    self.end_word();
                    self.i += 1;
                    let mut append = false;
                    if self.ch(self.i) == Some('>') {
                        append = true;
                        self.i += 1;
                    }
                    match self.ch(self.i) {
                        Some('&') => {
                            self.i += 1;
                            self.redirect = Some(Pending::Dup);
                        }
                        Some('|') => {
                            self.i += 1;
                            self.redirect = Some(Pending::Out(append));
                        }
                        _ => self.redirect = Some(Pending::Out(append)),
                    }
                }
                '&' => {
                    if self.ch(i + 1) == Some('&') {
                        self.cut(i, i + 2, Sep::And);
                        self.i += 2;
                    } else if self.ch(i + 1) == Some('>') {
                        self.end_word();
                        self.i += 2;
                        let mut append = false;
                        if self.ch(self.i) == Some('>') {
                            append = true;
                            self.i += 1;
                        }
                        self.redirect = Some(Pending::Out(append));
                    } else {
                        self.cut(i, i + 1, Sep::Background);
                        self.i += 1;
                    }
                }
                '|' => {
                    if self.ch(i + 1) == Some('|') {
                        self.cut(i, i + 2, Sep::Or);
                        self.i += 2;
                    } else if self.ch(i + 1) == Some('&') {
                        self.cut(i, i + 2, Sep::Pipe);
                        self.i += 2;
                    } else {
                        self.cut(i, i + 1, Sep::Pipe);
                        self.i += 1;
                    }
                }
                ';' => {
                    self.cut(i, i + 1, Sep::Semi);
                    self.i += 1;
                }
                '(' if sh && !self.word_open && self.ch(i + 1) == Some('(') && self.arithmetic_command() => {}
                '(' if ps && self.word_open => self.paren_in_word(),
                // An argument expression (`-ArgumentList (@('a') + $b) -Wait`):
                // part of the command that already has words, so the flags
                // after it stay in that command.
                '(' if ps && self.is_argument_paren() => self.paren_in_word(),
                '(' if !self.word_open => {
                    self.paren_depth += 1;
                    self.cut(i, i + 1, Sep::Open);
                    self.i += 1;
                }
                ')' => {
                    if self.stop_on_close && self.paren_depth == 0 {
                        return i;
                    }
                    self.paren_depth = self.paren_depth.saturating_sub(1);
                    self.cut(i, i + 1, Sep::Close);
                    self.i += 1;
                }
                // A count glued to a word (`\x{2014}`, `a{2}`, `x{1,3}`) is
                // part of that word, not a block.
                '{' if ps && self.word_open && self.counted_brace_end(i).is_some() => {
                    let end = self.counted_brace_end(i).unwrap_or(i);
                    for k in i..=end {
                        if let Some(x) = self.ch(k) {
                            self.push(x);
                        }
                    }
                    self.i = end + 1;
                }
                '{' | '}' if ps => {
                    self.cur.closed_by = Some(c);
                    self.cut(i, i + 1, if c == '{' { Sep::OpenBrace } else { Sep::CloseBrace });
                    self.i += 1;
                }
                '{' | '}' if sh && !self.word_open && self.ch(i + 1).is_none_or(|n| n.is_whitespace() || n == ';') => {
                    self.cut(i, i + 1, if c == '{' { Sep::OpenBrace } else { Sep::CloseBrace });
                    self.i += 1;
                }
                _ => {
                    self.push(c);
                    self.i += 1;
                }
            }
        }
        self.cs.len()
    }
}
