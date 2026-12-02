//! Text helpers the sidecars and commands share.

/// The longest failure reason kept in a state file, as one line.
pub const REASON_MAX_CHARS: usize = 300;

/// `text` on one line: every run of white space, a newline included, becomes one space.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `one_line`, cut at `REASON_MAX_CHARS` characters; a cut reason ends in three dots.
pub fn one_line_reason(text: &str) -> String {
    let joined = one_line(text);
    if joined.chars().count() <= REASON_MAX_CHARS {
        return joined;
    }
    let cut: String = joined.chars().take(REASON_MAX_CHARS).collect();
    format!("{cut}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_space_runs_become_one_space() {
        assert_eq!(one_line("a\n  b\t\tc "), "a b c");
    }

    #[test]
    fn a_long_reason_is_cut_with_three_dots() {
        let cut = one_line_reason(&"x".repeat(900));
        assert_eq!(cut.chars().count(), REASON_MAX_CHARS + 3);
        assert!(cut.ends_with("..."));
        assert_eq!(one_line_reason("short\nreason"), "short reason");
    }
}
