//! Job control: stopping this process as Ctrl-Z does ([`stop`]), and a clock that leaves out
//! the time it was stopped ([`running_ns`]). Timeouts measured on that clock do not fire
//! because the user put dfdu in the background for a while.

use std::io;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Instant;

/// When the clock was first read.
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// Nanoseconds spent stopped by [`stop`], once each stop has ended.
static STOPPED: AtomicU64 = AtomicU64::new(0);
/// When the stop under way began, in nanoseconds after [`EPOCH`]; 0 when none is.
static STOPPING_SINCE: AtomicU64 = AtomicU64::new(0);
/// The largest value [`running_ns`] has returned.
static LAST: AtomicU64 = AtomicU64::new(0);

fn real_ns() -> u64 {
    let elapsed = EPOCH.get_or_init(Instant::now).elapsed().as_nanos();
    u64::try_from(elapsed).unwrap_or(u64::MAX)
}

/// Nanoseconds this process has run since the clock was first read, not counting the time it
/// spent stopped by [`stop`]. A stop under way counts as stopped from the moment it began, so
/// a thread that runs before [`stop`] returns sees no jump. Never decreases.
#[must_use]
pub fn running_ns() -> u64 {
    // `STOPPING_SINCE` first: [`stop`] adds to `STOPPED` before it clears `STOPPING_SINCE`,
    // so a stop that has just ended is subtracted once or twice, never left out.
    let since = STOPPING_SINCE.load(SeqCst);
    let stopped = STOPPED.load(SeqCst);
    let real = real_ns();
    let stopping = if since == 0 {
        0
    } else {
        real.saturating_sub(since)
    };
    let t = real.saturating_sub(stopped.saturating_add(stopping));
    LAST.fetch_max(t, SeqCst).max(t)
}

/// Whether [`stop`] would stop this process: there is job control, and a shell to continue
/// the job. A process whose parent is in another session (run by `ssh -t`, `docker run -it`
/// or a new tmux window) is in an orphaned process group, which the kernel does not stop.
#[must_use]
pub fn can_stop() -> bool {
    #[cfg(unix)]
    {
        use rustix::process::{getppid, getsid};
        let Some(parent) = getppid() else {
            return false;
        };
        // An error: the parent is gone or in a session this process may not look at.
        matches!((getsid(None), getsid(Some(parent))), (Ok(a), Ok(b)) if a == b)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Stops this process's group with `SIGTSTP`, as Ctrl-Z does in a terminal that is not in raw
/// mode, and returns once the group is continued (`fg` in the shell). The time stopped is left
/// out of [`running_ns`]. Returns `false`, sending nothing, when [`can_stop`] says the process
/// would not be stopped.
///
/// # Errors
///
/// When the signal cannot be sent.
pub fn stop() -> io::Result<bool> {
    if !can_stop() {
        return Ok(false);
    }
    let since = real_ns().max(1);
    STOPPING_SINCE.store(since, SeqCst);
    let sent = send_stop();
    STOPPED.fetch_add(real_ns().saturating_sub(since), SeqCst);
    STOPPING_SINCE.store(0, SeqCst);
    sent.map(|()| true)
}

#[cfg(unix)]
fn send_stop() -> io::Result<()> {
    rustix::process::kill_current_process_group(rustix::process::Signal::TSTP)?;
    Ok(())
}

#[cfg(not(unix))]
fn send_stop() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_clock_leaves_out_a_stop_under_way_and_ended() {
        let before = running_ns();
        // A stop under way that began 50 ms ago: the clock does not move while it lasts.
        let began = real_ns().saturating_sub(50_000_000).max(1);
        STOPPING_SINCE.store(began, SeqCst);
        let during = running_ns();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(running_ns(), during);
        // It ends: the time is added up, and the clock goes on from where it was.
        STOPPED.fetch_add(real_ns().saturating_sub(began), SeqCst);
        STOPPING_SINCE.store(0, SeqCst);
        let after = running_ns();
        assert!(
            after >= during && after - during < 10_000_000,
            "{during} {after}"
        );
        assert!(during >= before);
    }
}
