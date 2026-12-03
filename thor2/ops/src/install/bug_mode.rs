use super::*;

/// How `settle_mode` came to its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeHow {
    /// The owner said so (`install --set-mode`).
    Told,
    /// A mode was written by an earlier run; this run leaves it alone.
    Kept,
    /// Nobody said anything: the default, `release`, on every build.
    Default,
    /// The user switched bug reporting off. The mode returned beside this is a
    /// placeholder and means nothing; nothing is offered and nothing is sent.
    Off,
}

/// Settle which mode the bug nudge runs in (`serve::thor_bugs`), and write it
/// beside the store at `db`. `told`: the owner's own choice, always written.
/// Otherwise a mode already on disk is kept (a second run never flips what
/// the owner set), else the default is `release` on EVERY build, a source
/// build included: only an explicit `install --set-mode test` makes the test
/// mode, so a friend who builds from source is a co-tester like anyone else.
pub fn settle_mode(db: &Path, told: Option<serve::bug_report::Mode>) -> anyhow::Result<(serve::bug_report::Mode, ModeHow)> {
    use serve::bug_report::Mode;
    if told.is_none() && serve::thor_bugs::bug_reports_off(db) {
        return Ok((Mode::Release, ModeHow::Off));
    }
    let (mode, how) = match (told, serve::thor_bugs::read_mode(db)) {
        (Some(mode), _) => (mode, ModeHow::Told),
        (None, Some(mode)) => return Ok((mode, ModeHow::Kept)),
        (None, None) => (Mode::Release, ModeHow::Default),
    };
    serve::thor_bugs::write_mode(db, mode)?;
    Ok((mode, how))
}
