use super::*;

/// A rule/orientation whose text is unreadable at a glance is not readable
/// at the moment of action either. Measured on the real 301-line corpus:
/// median 146 chars, longest 197 - this limit refuses zero of them.
pub const MAX_TEXT_CHARS: usize = 300;

/// A declaration or revise that the gate rejects. `problem` names what is
/// wrong; `fix` names what the writer should do instead. A refusal that only
/// says "invalid" is itself a defect (see the workspace design note) - every
/// refusal below carries both halves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub problem: String,
    pub fix: String,
}

impl Refusal {
    pub(crate) fn new(problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { problem: problem.into(), fix: fix.into() }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} - {}", self.problem, self.fix)
    }
}

impl std::error::Error for Refusal {}
