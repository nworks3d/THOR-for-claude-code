use super::*;

/// A rule/orientation whose text is unreadable at a glance is not readable
/// at the moment of action either. Measured on the real 301-line corpus:
/// median 146 chars, longest 197 - this limit refuses zero of them.
pub const MAX_TEXT_CHARS: usize = 300;

/// Which ground of the gate refused a write, as a stable code. A caller that
/// counts or routes refusals matches on this, never on the wording of
/// `problem`, which may be reworded freely. The order is the order in which a
/// refusal that carries several grounds reports its first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum RefusalKind {
    RuleWithNoBinding,
    ExpiresOnAKindThatNeverExpires,
    ArchiveKindWithABinding,
    TextOverCharLimit,
    LookupWithoutKey,
    RuleOrOrientationWithoutFalsifier,
    TargetEmptyValue,
    TargetGlobWildcard,
    TargetDotOrDotdot,
    TargetBareRoleName,
    TargetBareHostName,
    TargetRootRoute,
    CheckLiteralNotNamedInText,
    CheckTriggerNotNamedInText,
    NoteCarriesACheck,
    WeightedItemBoundOnlyToAProject,
    TextCarriesASecret,
    /// Every ground that has no code of its own.
    #[default]
    Other,
}

impl RefusalKind {
    /// The private-data-free label a count or a log line uses for this ground.
    pub fn label(self) -> &'static str {
        match self {
            RefusalKind::RuleWithNoBinding => "rule_with_no_binding",
            RefusalKind::ExpiresOnAKindThatNeverExpires => "expires_on_a_kind_that_never_expires",
            RefusalKind::ArchiveKindWithABinding => "archive_kind_with_a_binding",
            RefusalKind::TextOverCharLimit => "text_over_char_limit",
            RefusalKind::LookupWithoutKey => "lookup_without_key",
            RefusalKind::RuleOrOrientationWithoutFalsifier => "rule_or_orientation_without_falsifier",
            RefusalKind::TargetEmptyValue => "target_empty_value",
            RefusalKind::TargetGlobWildcard => "target_glob_wildcard",
            RefusalKind::TargetDotOrDotdot => "target_dot_or_dotdot",
            RefusalKind::TargetBareRoleName => "target_bare_role_name",
            RefusalKind::TargetBareHostName => "target_bare_host_name",
            RefusalKind::TargetRootRoute => "target_root_route",
            RefusalKind::CheckLiteralNotNamedInText => "check_literal_not_named_in_text",
            RefusalKind::CheckTriggerNotNamedInText => "check_trigger_not_named_in_text",
            RefusalKind::NoteCarriesACheck => "note_carries_a_check",
            RefusalKind::WeightedItemBoundOnlyToAProject => "weighted_item_bound_only_to_a_project",
            RefusalKind::TextCarriesASecret => "text_carries_a_secret",
            RefusalKind::Other => "unclassified_refusal",
        }
    }
}

/// A declaration or revise that the gate rejects. `problem` names what is
/// wrong; `fix` names what the writer should do instead. A refusal that only
/// says "invalid" is itself a defect (see the workspace design note) - every
/// refusal below carries both halves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The ground that refused, for callers that must not read `problem`.
    pub kind: RefusalKind,
    pub problem: String,
    pub fix: String,
}

impl Refusal {
    pub(crate) fn new(problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { kind: RefusalKind::Other, problem: problem.into(), fix: fix.into() }
    }

    /// The same refusal, labelled with the ground that produced it.
    pub(crate) fn of_kind(mut self, kind: RefusalKind) -> Self {
        self.kind = kind;
        self
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} - {}", self.problem, self.fix)
    }
}

impl std::error::Error for Refusal {}
