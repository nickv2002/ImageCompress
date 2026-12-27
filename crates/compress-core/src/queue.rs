//! The job queue: workers take files off the top of one list, in order. A file starts only when its estimated memory fits
//! what the machine can spare, and fewer start while other programs are busy.
//!
//! `Policy` decides and knows nothing of threads or the system; `run` supplies both. Workers are plain threads, never
//! rayon's: one that waits for memory holds up nothing, and a file that uses rayon inside (oxipng, the two JPEG searches)
//! shares rayon's global pool, whose threads only ever run pieces of files that have started.
use crate::machine::{Pressure, Reading};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MB: u64 = 1 << 20;
/// The memory budget when the system does not say how much it has.
const BLIND_BUDGET: u64 = 2048 * MB;
/// How many files behind one that does not fit are considered in its place, and how many may start before it: after that
/// it is next, so a big file is delayed but never starved.
const LOOK_AHEAD: usize = 16;
/// How often the machine is read. The first reading comes sooner: until then half the workers run.
const EVERY: Duration = Duration::from_secs(1);
const FIRST: Duration = Duration::from_millis(30);

/// What one file is expected to take (`cost`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Need {
    /// Peak memory in bytes.
    pub bytes: u64,
    /// The work runs in another process (gifsicle, libheif's tools), whose CPU use looks like another program's.
    pub helper: bool,
}

/// How much may run at once.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Limits {
    workers: usize,
    memory: u64,
}

/// `ceiling` is `--jobs`, or the number of CPUs. Memory: up to two thirds of the RAM and three quarters of what is
/// available. CPU: other programs keep what they use, except that a quarter of the CPUs' worth of background work is
/// ignored and we always claim half, which is the fair share against something that would take them all. `helpers` of our
/// own files run in another process; each is taken to use one CPU.
fn limits(r: &Reading, helpers: usize, cpus: usize, ceiling: usize) -> Limits {
    let memory = match (r.total, r.available) {
        (Some(t), Some(a)) => (t / 3 * 2).min(a / 4 * 3),
        (Some(t), None) => (t / 4).min(BLIND_BUDGET),
        _ => BLIND_BUDGET,
    };
    let n = cpus as f64;
    let room = r.free_cpus.map_or(n, |free| (free + helpers as f64 + n / 4.0).clamp(n / 2.0, n));
    let workers = if room >= n { ceiling } else { ceiling.min(room.round() as usize) };
    let workers = match r.pressure {
        Pressure::Normal => workers,
        Pressure::Warning => workers.div_ceil(2),
        Pressure::Critical => 1,
    };
    Limits { workers: workers.max(1), memory }
}

#[derive(Debug, PartialEq)]
enum Next {
    Start(usize),
    /// The need of this file has to be known first.
    Measure(usize),
    /// Nothing may start now; ask again when a file finishes or the limits change.
    Wait,
    /// Every file has started.
    Done,
}

struct Policy {
    queue: VecDeque<usize>,
    needs: Vec<Option<Need>>,
    limits: Limits,
    /// Workers to expect: more than `limits` allows until the first reading of the CPU load.
    expected: usize,
    running: usize,
    reserved: u64,
    /// Files started ahead of the one at the front.
    passed: usize,
    /// The last answer was `Wait` for want of memory.
    short: bool,
}

impl Policy {
    fn new(files: usize, limits: Limits, expected: usize) -> Policy {
        Policy { queue: (0..files).collect(), needs: vec![None; files], limits, expected, running: 0, reserved: 0, passed: 0, short: false }
    }

    fn next(&mut self) -> Next {
        if self.queue.is_empty() {
            return Next::Done;
        }
        if self.running >= self.limits.workers {
            return Next::Wait;
        }
        let behind = if self.passed < LOOK_AHEAD { LOOK_AHEAD } else { 0 };
        for at in 0..self.queue.len().min(1 + behind) {
            let i = self.queue[at];
            let Some(need) = self.needs[i] else { return Next::Measure(i) };
            // With nothing running the first file starts whatever it needs, so a file over the budget runs alone.
            if self.running == 0 || self.reserved + need.bytes <= self.limits.memory {
                self.queue.remove(at);
                self.passed = if at == 0 { 0 } else { self.passed + 1 };
                self.running += 1;
                self.reserved += need.bytes;
                self.short = false;
                return Next::Start(i);
            }
        }
        self.short = true;
        Next::Wait
    }

    fn finished(&mut self, i: usize) {
        self.running -= 1;
        self.reserved -= self.needs[i].map_or(0, |n| n.bytes);
    }

    /// How many files share the CPUs: those running, and those about to join them.
    fn sharing(&self) -> usize {
        let soon = if self.short { 0 } else { self.queue.len() };
        (self.running + soon).min(self.expected).max(self.running).max(1)
    }
}

struct State<'a> {
    policy: Policy,
    read: &'a mut (dyn FnMut() -> Reading + Send),
    due: Instant,
    /// Running files with a helper process.
    helpers: usize,
    cpus: usize,
    ceiling: usize,
}

impl State<'_> {
    fn refresh(&mut self) {
        if Instant::now() < self.due {
            return;
        }
        let r = (self.read)();
        self.policy.limits = with_override(limits(&r, self.helpers, self.cpus, self.ceiling));
        self.policy.expected = self.policy.limits.workers;
        self.due = Instant::now() + EVERY;
        if debug() {
            let l = self.policy.limits;
            eprintln!("queue: {} running, {} MB of {} MB reserved, {} waiting, up to {} workers ({r:?})", self.policy.running, self.policy.reserved / MB, l.memory / MB, self.policy.queue.len(), l.workers);
        }
    }
}

fn debug() -> bool {
    std::env::var_os("IMGCOMPRESS_QUEUE_DEBUG").is_some()
}

/// For tests on a real machine: IMGCOMPRESS_MEMORY_BUDGET (in MB) replaces the memory budget.
fn with_override(l: Limits) -> Limits {
    let mb = std::env::var("IMGCOMPRESS_MEMORY_BUDGET").ok().and_then(|v| v.parse::<u64>().ok());
    Limits { memory: mb.map_or(l.memory, |v| v.saturating_mul(MB)), ..l }
}

/// Gives a file's reservation back however its work ends, a panic included.
struct Running<'a, 'b> {
    file: usize,
    need: Need,
    state: &'a Mutex<State<'b>>,
    wake: &'a Condvar,
    sharing: &'a AtomicUsize,
}

impl Drop for Running<'_, '_> {
    fn drop(&mut self) {
        let mut s = lock(self.state);
        s.policy.finished(self.file);
        s.helpers -= self.need.helper as usize;
        self.sharing.store(s.policy.sharing(), Ordering::Relaxed);
        drop(s);
        self.wake.notify_all();
    }
}

/// A panic never happens halfway through a change of the state, so a poisoned lock is still good.
fn lock<'a, 'b>(m: &'a Mutex<State<'b>>) -> MutexGuard<'a, State<'b>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `work` for files `0..files` on up to `jobs` threads (0: one per CPU) and returns when all are done, or, once
/// `cancel` is set, when those already running are. `need` may be slow (it opens the file). `sharing` always holds the
/// number of files that share the CPUs, for codecs that start their own threads.
#[allow(clippy::too_many_arguments)]
pub fn run(files: usize, jobs: usize, cpus: usize, cancel: &AtomicBool, sharing: &AtomicUsize, read: &mut (dyn FnMut() -> Reading + Send), need: &(dyn Fn(usize) -> Need + Sync), work: &(dyn Fn(usize) + Sync)) {
    let ceiling = if jobs == 0 { cpus } else { jobs };
    let start = with_override(limits(&read(), 0, cpus, ceiling));
    // How busy the CPUs are is not known yet.
    let half = Limits { workers: start.workers.div_ceil(2), ..start };
    let policy = Policy::new(files, half, start.workers);
    let state = Mutex::new(State { policy, read, due: Instant::now() + FIRST, helpers: 0, cpus, ceiling });
    let wake = Condvar::new();
    let worker = || loop {
        let mut s = lock(&state);
        let file = loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            s.refresh();
            match s.policy.next() {
                Next::Start(i) => break i,
                Next::Done => return,
                Next::Measure(i) => {
                    drop(s);
                    let n = need(i);
                    s = lock(&state);
                    // Two workers may measure the same file; only the first answer counts, as it may be reserved by now.
                    s.policy.needs[i].get_or_insert(n);
                }
                Next::Wait => {
                    sharing.store(s.policy.sharing(), Ordering::Relaxed);
                    let left = s.due.saturating_duration_since(Instant::now());
                    s = wake.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
        };
        let need = s.policy.needs[file].unwrap_or_default();
        s.helpers += need.helper as usize;
        sharing.store(s.policy.sharing(), Ordering::Relaxed);
        let _running = Running { file, need, state: &state, wake: &wake, sharing };
        drop(s);
        work(file);
    };
    std::thread::scope(|scope| {
        for _ in 0..ceiling.min(files).min(256) {
            scope.spawn(worker);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn policy(needs: &[u64], workers: usize, memory: u64) -> Policy {
        let mut p = Policy::new(needs.len(), Limits { workers, memory }, workers);
        p.needs = needs.iter().map(|&bytes| Some(Need { bytes, helper: false })).collect();
        p
    }

    /// Starts all that may start now.
    fn start(p: &mut Policy) -> Vec<usize> {
        std::iter::from_fn(|| match p.next() { Next::Start(i) => Some(i), _ => None }).collect()
    }

    #[test]
    fn files_start_in_order_up_to_the_worker_limit() {
        let mut p = policy(&[1; 5], 3, 100);
        assert_eq!(start(&mut p), [0, 1, 2]);
        assert_eq!(p.next(), Next::Wait);
        p.finished(1);
        assert_eq!(start(&mut p), [3]);
        [0, 2, 3].into_iter().for_each(|i| p.finished(i));
        assert_eq!(start(&mut p), [4]);
        assert_eq!(p.next(), Next::Done);
    }

    #[test]
    fn a_file_is_measured_before_it_starts() {
        let mut p = Policy::new(2, Limits { workers: 4, memory: 10 }, 4);
        assert_eq!(p.next(), Next::Measure(0));
        p.needs[0] = Some(Need { bytes: 9, helper: false });
        assert_eq!((p.next(), p.next()), (Next::Start(0), Next::Measure(1)));
        p.needs[1] = Some(Need { bytes: 2, helper: false });
        assert_eq!(p.next(), Next::Wait);
    }

    /// Every order of finishing: the budget holds, unless one file alone is over it, and everything gets its turn.
    #[test]
    fn the_budget_is_never_exceeded_and_all_files_run() {
        let mut seed = 7u64;
        let mut random = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
        for _ in 0..200 {
            let needs: Vec<u64> = (0..40).map(|_| if random(10) == 0 { 50 + random(150) } else { 1 + random(30) }).collect();
            let mut p = policy(&needs, 1 + random(8) as usize, 100);
            let (mut running, mut seen) = (vec![], 0);
            while seen < needs.len() || !running.is_empty() {
                let new = start(&mut p);
                seen += new.len();
                running.extend(new);
                let sum: u64 = running.iter().map(|&i| needs[i]).sum();
                assert!(sum <= 100 || running.len() == 1, "{sum} by {running:?}");
                assert!(running.len() <= p.limits.workers && !running.is_empty());
                assert_eq!(sum, p.reserved);
                let done = running.swap_remove(random(running.len() as u64) as usize);
                p.finished(done);
                // the limits move while files run
                p.limits.workers = 1 + random(8) as usize;
                if running.len() > p.limits.workers { p.limits.workers = running.len() }
            }
        }
    }

    /// 48 MP on a machine with 6 GB to spare.
    #[test]
    fn a_file_over_the_budget_runs_alone() {
        let mut p = policy(&[1, 8 * GB, 1], 4, 4 * GB);
        assert_eq!(start(&mut p), [0, 2], "the small ones first");
        p.finished(0);
        assert_eq!(p.next(), Next::Wait, "not while anything runs");
        p.finished(2);
        assert_eq!(start(&mut p), [1]);
        let mut p = policy(&[8 * GB, 1, 1], 4, 4 * GB);
        assert_eq!(start(&mut p), [0], "and nothing next to it");
        assert_eq!(p.sharing(), 1, "so it gets every CPU");
        p.finished(0);
        assert_eq!(start(&mut p), [1, 2]);
    }

    #[test]
    fn a_big_file_is_not_starved_by_small_ones() {
        let mut needs = vec![1; 200];
        needs[0] = 10; // keeps the big one out at first
        needs[1] = 95;
        let mut p = policy(&needs, 50, 100);
        let mut started = start(&mut p);
        assert_eq!(started.len(), 1 + LOOK_AHEAD);
        // One leaves at a time, and small files would always fit.
        while !started.contains(&1) {
            let done = started.remove(0);
            p.finished(done);
            started.extend(start(&mut p));
        }
        assert!(p.queue.iter().all(|&i| i > 1 + LOOK_AHEAD));
    }

    #[test]
    fn codecs_share_the_cpus_among_files_that_run() {
        let mut p = policy(&[1; 3], 8, 100);
        assert!(matches!(p.next(), Next::Start(0)));
        assert_eq!(p.sharing(), 3, "two more are about to start");
        start(&mut p);
        [0, 1].into_iter().for_each(|i| p.finished(i));
        assert_eq!(p.sharing(), 1, "the last one gets every CPU");
        let mut p = policy(&[60, 60, 60], 8, 100);
        start(&mut p);
        assert_eq!(p.sharing(), 1, "the others wait for memory, so they need no CPU");
    }

    fn reading(total: u64, available: u64, free_cpus: f64) -> Reading {
        Reading { total: Some(total * GB), available: Some(available * GB), pressure: Pressure::Normal, free_cpus: Some(free_cpus) }
    }

    #[test]
    fn workers_follow_load_pressure_and_jobs() {
        let workers = |free, ceiling| limits(&reading(32, 16, free), 0, 16, ceiling).workers;
        assert_eq!(workers(16.0, 16), 16);
        assert_eq!(workers(12.75, 16), 16, "a low-priority transcode");
        assert_eq!(workers(8.0, 16), 12);
        assert_eq!(workers(0.0, 16), 8, "half is our fair share");
        assert_eq!(limits(&reading(32, 16, 0.0), 16, 16, 16).workers, 16, "all that load is our own gifsicles");
        assert_eq!(workers(0.0, 3), 3, "3 jobs fit in that half");
        assert_eq!((workers(16.0, 40), workers(8.0, 40)), (40, 12), "more jobs than CPUs only while they are free");
        assert_eq!((workers(16.0, 1), workers(0.0, 1)), (1, 1));
        let under = |pressure, ceiling| limits(&Reading { pressure, ..reading(32, 16, 16.0) }, 0, 16, ceiling).workers;
        assert_eq!((under(Pressure::Warning, 16), under(Pressure::Critical, 16), under(Pressure::Warning, 1)), (8, 1, 1));
        assert_eq!(limits(&Reading::default(), 0, 16, 16), Limits { workers: 16, memory: BLIND_BUDGET });
    }

    #[test]
    fn memory_budget_follows_what_is_available() {
        let memory = |r: Reading| limits(&r, 0, 8, 8).memory;
        assert_eq!(memory(reading(30, 29, 8.0)), 20 * GB);
        assert_eq!(memory(reading(30, 8, 8.0)), 6 * GB);
        assert_eq!(memory(Reading { available: None, ..reading(4, 0, 8.0) }), GB);
        assert_eq!(memory(Reading { total: None, ..reading(0, 9, 8.0) }), BLIND_BUDGET);
    }

    /// Runs `needs` on real threads. Returns the order of the starts, the most files and the most memory at once.
    fn simulate(needs: &[u64], jobs: usize, r: Reading, work: impl Fn(usize) + Sync) -> (Vec<usize>, usize, u64) {
        let seen = Mutex::new((vec![], 0usize, 0u64, 0usize, 0u64));
        run(needs.len(), jobs, 8, &AtomicBool::new(false), &AtomicUsize::new(0), &mut || r, &|i| Need { bytes: needs[i], helper: false }, &|i| {
            let mut s = seen.lock().unwrap();
            s.0.push(i);
            s.1 += 1;
            s.2 += needs[i];
            (s.3, s.4) = (s.3.max(s.1), s.4.max(s.2));
            drop(s);
            work(i);
            let mut s = seen.lock().unwrap();
            s.1 -= 1;
            s.2 -= needs[i];
        });
        let s = seen.into_inner().unwrap();
        (s.0, s.3, s.4)
    }

    #[test]
    fn threads_respect_jobs_and_budget() {
        let nap = |_| std::thread::sleep(Duration::from_millis(5));
        // available 8 GB: a budget of 6
        let (order, most, memory) = simulate(&[2 * GB; 60], 0, reading(64, 8, 8.0), nap);
        assert_eq!((order.len(), most, memory), (60, 3, 6 * GB));
        let (order, most, _) = simulate(&[1; 60], 2, reading(64, 8, 8.0), nap);
        assert_eq!((order.len(), most), (60, 2));
        assert_eq!(simulate(&[1; 20], 1, reading(64, 8, 8.0), nap).0, (0..20).collect::<Vec<_>>());
        // more than the first reading allows: all 8 after it
        assert_eq!(simulate(&[1; 60], 0, reading(64, 8, 8.0), |_| std::thread::sleep(Duration::from_millis(40))).1, 8);
        assert_eq!(simulate(&[1; 60], 0, reading(64, 8, 0.0), nap).1, 4, "a busy machine");
        assert_eq!(simulate(&[9 * GB, 9 * GB, 1], 0, reading(64, 8, 8.0), nap).0.len(), 3, "over the budget, one by one");
        assert!(simulate(&[], 0, reading(64, 8, 8.0), nap).0.is_empty());
    }

    /// Work that uses rayon inside: were the workers rayon's own threads, one waiting for its pieces could start a second
    /// file, or all of them could wait for memory with nobody left to finish.
    #[test]
    fn rayon_inside_a_file_neither_deadlocks_nor_starts_another() {
        fn deep(n: u32) -> u32 { if n == 0 { std::thread::sleep(Duration::from_micros(50)); 1 } else { let (a, b) = rayon::join(|| deep(n - 1), || deep(n - 1)); a + b } }
        let (order, most, memory) = simulate(&[4 * GB; 40], 0, reading(64, 8, 8.0), |_| assert_eq!(deep(5), 32));
        assert_eq!((order.len(), most, memory), (40, 1, 4 * GB));
    }

    #[test]
    fn a_panic_gives_its_memory_back() {
        let r = std::panic::catch_unwind(|| simulate(&[5 * GB; 6], 0, reading(64, 8, 8.0), |i| if i == 0 { panic!("first file") }));
        assert!(r.is_err(), "reported once the other files are done");
        let done = AtomicUsize::new(0);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(6, 2, 8, &AtomicBool::new(false), &AtomicUsize::new(0), &mut || reading(64, 8, 8.0), &|_| Need { bytes: 5 * GB, helper: true }, &|i| {
            done.fetch_add(1, Ordering::Relaxed);
            if i == 0 { panic!("first file") }
        })));
        assert_eq!(done.into_inner(), 6);
    }

    #[test]
    fn cancel_starts_nothing_more() {
        let (cancel, done) = (AtomicBool::new(false), AtomicUsize::new(0));
        run(50, 2, 8, &cancel, &AtomicUsize::new(0), &mut || reading(64, 8, 8.0), &|_| Need::default(), &|_| {
            done.fetch_add(1, Ordering::Relaxed);
            cancel.store(true, Ordering::Relaxed);
        });
        assert!(done.into_inner() <= 2);
    }
}
