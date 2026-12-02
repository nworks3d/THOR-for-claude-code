//! A hand trace of one hook call: with `THOR_HOOK_TRACE` set, every point the call passes is
//! printed on stderr with the time since the program started. For measuring a slow hook by
//! hand, a Stop included (each upkeep step of `stop_budget` is a point); without the variable
//! it costs one environment lookup per point and prints nothing.

/// The call has reached `label`.
pub fn point(label: &str) {
    static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let started = STARTED.get_or_init(std::time::Instant::now);
    if *ON.get_or_init(|| std::env::var_os("THOR_HOOK_TRACE").is_some()) {
        eprintln!("hook-trace: {} ms, {label}", started.elapsed().as_millis());
    }
}
