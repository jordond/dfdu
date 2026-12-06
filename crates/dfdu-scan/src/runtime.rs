//! Real-thread runtime: worker threads and the watchdog thread driving the step functions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::backend::Backend;
use crate::shared::{Clock, Shared, Sink, StepResult, Worker};
use crate::sync::Sleepers;

/// The scan's clock: time since it was made, not counting the time the process was stopped
/// (Ctrl-Z), so that a call is not reported as stalled because the user put dfdu in the
/// background ([`dfdu_sys::job::running_ns`]).
pub struct RealClock(u64);

impl RealClock {
    #[must_use]
    pub fn new() -> Self {
        RealClock(dfdu_sys::job::running_ns())
    }
}

impl Default for RealClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for RealClock {
    fn now(&self) -> u64 {
        dfdu_sys::job::running_ns()
            .saturating_sub(self.0)
            .min(u64::MAX - 1)
            + 1
    }
}

struct PoolState {
    stop: AtomicBool,
    target: usize,
    active: AtomicUsize,
    /// Workers allowed beyond `target`, from the last watchdog round.
    allowed_extra: AtomicUsize,
    idle_threads: Sleepers,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

/// Worker threads plus a watchdog thread.
pub struct Pool {
    state: Arc<PoolState>,
    watchdog: Option<JoinHandle<()>>,
}

impl Pool {
    /// Starts `workers` worker threads (at least one) and the watchdog.
    ///
    /// # Panics
    ///
    /// When a thread cannot be started.
    #[expect(
        clippy::expect_used,
        reason = "a scan cannot go on without its threads; `thread::spawn` panics the same way"
    )]
    pub fn start<B: Backend, S: Sink + Send + 'static>(
        shared: &Arc<Shared<B>>,
        sink: &Arc<S>,
        workers: usize,
    ) -> Pool {
        let workers = workers.max(1);
        let state = Arc::new(PoolState {
            stop: AtomicBool::new(false),
            target: workers,
            active: AtomicUsize::new(0),
            allowed_extra: AtomicUsize::new(0),
            idle_threads: Sleepers::default(),
            handles: Mutex::new(Vec::new()),
        });
        let st = state.clone();
        shared.set_waker(Box::new(move || st.idle_threads.wake_all()));
        let clock = Arc::new(RealClock::new());
        for _ in 0..workers {
            spawn_worker(&state, shared, sink, &clock);
        }
        let (st, sh, sk, ck) = (state.clone(), shared.clone(), sink.clone(), clock.clone());
        let watchdog = thread::Builder::new()
            .name("dfdu-watchdog".into())
            .spawn(move || {
                while !st.stop.load(SeqCst) {
                    let rep = sh.watchdog_round(&*sk, ck.now());
                    let allowed = sh.allowed_extra_workers(st.target, &rep);
                    st.allowed_extra.store(allowed, SeqCst);
                    // Workers for limited mounts are added at once; replacements for stuck
                    // workers one per round. Not once stopping: each new worker would leave at
                    // once, and be replaced, without end.
                    let stopping = || st.stop.load(SeqCst);
                    let mut want = st.target + sh.mount_workers();
                    while !stopping() && st.active.load(SeqCst) < want {
                        spawn_worker(&st, &sh, &sk, &ck);
                    }
                    want += allowed;
                    if !stopping() && st.active.load(SeqCst) < want {
                        spawn_worker(&st, &sh, &sk, &ck);
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            })
            .expect("spawn watchdog");
        Pool {
            state,
            watchdog: Some(watchdog),
        }
    }

    /// Stops all threads, waiting at most `wait` for the workers once the watchdog has stopped.
    /// Threads stuck in a filesystem call are left behind.
    pub fn stop(mut self, wait: Duration) {
        self.state.stop.store(true, SeqCst);
        self.state.idle_threads.wake_all();
        if let Some(w) = self.watchdog.take() {
            let _ = w.join();
        }
        let deadline = Instant::now() + wait;
        let handles: Vec<_> = self.state.handles.lock().drain(..).collect();
        for h in handles {
            while !h.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(1));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "a scan cannot go on without its threads; `thread::spawn` panics the same way"
)]
fn spawn_worker<B: Backend, S: Sink + Send + 'static>(
    state: &Arc<PoolState>,
    shared: &Arc<Shared<B>>,
    sink: &Arc<S>,
    clock: &Arc<RealClock>,
) {
    let (st, sh, sk, ck) = (state.clone(), shared.clone(), sink.clone(), clock.clone());
    st.active.fetch_add(1, SeqCst);
    let h = thread::Builder::new()
        .name("dfdu-worker".into())
        .spawn(move || {
            let mut w = Worker::new(&sh, true);
            let mut retired = false;
            loop {
                if st.stop.load(SeqCst) {
                    break;
                }
                // A replacement worker made the pool larger than allowed: a worker without a
                // task leaves. The compare-and-swap lets only as many leave as are surplus. A
                // worker holding a handed-over task stays to run it.
                if !w.is_running() {
                    let limit = st.target + sh.mount_workers() + st.allowed_extra.load(SeqCst);
                    let a = st.active.load(SeqCst);
                    if a > limit
                        && !w.has_handoff()
                        && st.active.compare_exchange(a, a - 1, SeqCst, SeqCst).is_ok()
                    {
                        retired = true;
                        break;
                    }
                }
                match w.step(&sh, &*sk, &*ck) {
                    StepResult::Progress => {}
                    StepResult::Idle => {
                        // Tasks published after `step` found none would otherwise wait for the
                        // timeout: `sleep` looks at the queues again once registered.
                        sh.idle.fetch_add(1, SeqCst);
                        st.idle_threads.sleep(
                            || st.stop.load(SeqCst) || sh.has_queued(),
                            Duration::from_millis(5),
                        );
                        sh.idle.fetch_sub(1, SeqCst);
                    }
                    StepResult::Blocked | StepResult::WaitingBudget => {
                        thread::sleep(Duration::from_millis(1));
                    }
                }
            }
            w.flush(&sh, &*sk);
            sh.remove_slot(&w.slot);
            if !retired {
                st.active.fetch_sub(1, SeqCst);
            }
        })
        .expect("spawn worker");
    state.handles.lock().push(h);
}
