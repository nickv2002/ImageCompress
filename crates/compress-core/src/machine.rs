//! What the machine can spare right now, for the job queue (`queue`): memory, memory pressure and CPU use by other
//! programs. Every value is optional: one that cannot be read is `None`, and the queue then assumes something safe.
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Pressure {
    #[default]
    Normal,
    /// The system has started to compress, swap or stall.
    Warning,
    Critical,
}

/// Memory in bytes, CPUs in cores.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reading {
    /// RAM this process may use at all (a container's limit, if that is lower).
    pub total: Option<u64>,
    /// RAM this process could hold without hurting others: what is available now plus what it already holds. Counting our
    /// own share keeps running jobs from looking like somebody else's load.
    pub available: Option<u64>,
    pub pressure: Pressure,
    /// CPUs other programs left idle since the previous reading. Our own use does not count against it.
    pub free_cpus: Option<f64>,
}

/// CPU time used on the whole machine so far, in any unit: only shares of `all` are used.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Ticks {
    busy: f64,
    all: f64,
}

/// CPU load has to be measured over a stretch of time, so this remembers the previous totals.
#[derive(Default)]
pub struct Machine {
    last: Option<(Ticks, f64, Instant)>,
}

impl Machine {
    pub fn read(&mut self) -> Reading {
        let mut r = os::memory();
        if let Some((ticks, cpus)) = os::ticks() {
            let now = (ticks, own_cpu_seconds(), Instant::now());
            if let Some((t0, own0, at0)) = self.last.replace(now) {
                r.free_cpus = free_cpus(cpus, t0, ticks, (now.1 - own0) / (now.2 - at0).as_secs_f64().max(0.001));
            }
        }
        r
    }
}

/// `cpus` minus what others used between two totals; `own` is what this process used, in cores.
fn free_cpus(cpus: f64, a: Ticks, b: Ticks, own: f64) -> Option<f64> {
    let all = b.all - a.all;
    (all > 0.0).then(|| {
        let busy = ((b.busy - a.busy) / all * cpus).clamp(0.0, cpus);
        cpus - (busy - own).max(0.0)
    })
}

/// CPU seconds used by this process.
fn own_cpu_seconds() -> f64 {
    // SAFETY: getrusage only fills the struct, and all zeroes is a valid one.
    let u = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    [u.ru_utime, u.ru_stime].iter().map(|t| t.tv_sec as f64 + t.tv_usec as f64 / 1e6).sum()
}

#[cfg(target_os = "macos")]
mod os {
    use super::{Pressure, Reading, Ticks};
    use std::mem::{size_of, zeroed};

    fn sysctl<T: Copy>(name: &std::ffi::CStr) -> Option<T> {
        // SAFETY: the kernel writes at most `len` bytes, and only a full-size answer is used.
        unsafe {
            let (mut v, mut len) = (zeroed::<T>(), size_of::<T>());
            let ok = libc::sysctlbyname(name.as_ptr(), (&raw mut v).cast(), &mut len, std::ptr::null_mut(), 0) == 0;
            (ok && len == size_of::<T>()).then_some(v)
        }
    }

    #[allow(deprecated)] // libc points to the mach2 crate; not worth a dependency for one call
    fn host() -> libc::mach_port_t {
        // SAFETY: no arguments. Each call adds a reference to the same port, which is harmless at one reading a second.
        unsafe { libc::mach_host_self() }
    }

    fn resident() -> u64 {
        // SAFETY: the buffer is the struct that this flavour fills.
        unsafe {
            let mut u: libc::rusage_info_v2 = zeroed();
            let ok = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, (&raw mut u).cast()) == 0;
            if ok { u.ri_resident_size } else { 0 }
        }
    }

    fn available() -> Option<u64> {
        // SAFETY: `count` is the size of the struct in the unit the call expects.
        let v = unsafe {
            let mut v: libc::vm_statistics64 = zeroed();
            let mut count = libc::HOST_VM_INFO64_COUNT;
            (libc::host_statistics64(host(), libc::HOST_VM_INFO64, (&raw mut v).cast(), &mut count) == 0).then_some(v)?
        };
        // Files in the cache, or pages nobody touched lately: the two overlap, so the larger one counts.
        let idle = v.external_page_count.max(v.inactive_count) as u64;
        // "Speculative" pages are in both the free and the file-backed count.
        let pages = (v.free_count as u64 + idle + v.purgeable_count as u64).saturating_sub(v.speculative_count as u64);
        Some(pages * sysctl::<u64>(c"hw.pagesize")?)
    }

    pub fn memory() -> Reading {
        Reading {
            total: sysctl(c"hw.memsize"),
            available: available().map(|a| a + resident()),
            pressure: match sysctl::<u32>(c"kern.memorystatus_vm_pressure_level") {
                Some(4..) => Pressure::Critical,
                Some(2..) => Pressure::Warning,
                _ => Pressure::Normal,
            },
            free_cpus: None,
        }
    }

    /// CPU time so far, and the number of CPUs.
    pub fn ticks() -> Option<(Ticks, f64)> {
        // SAFETY: as in `available`. The four counters are user, system, idle and nice.
        let t = unsafe {
            let mut t = [0u32; 4];
            let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
            (libc::host_statistics(host(), libc::HOST_CPU_LOAD_INFO, t.as_mut_ptr().cast(), &mut count) == 0).then_some(t.map(f64::from))?
        };
        let all: f64 = t.iter().sum();
        Some((Ticks { busy: all - t[2], all }, sysctl::<u32>(c"hw.logicalcpu")? as f64))
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::{text, Reading, Ticks};
    use std::fs::read_to_string;

    /// What this process holds in RAM: the second number of statm, in pages.
    fn resident() -> u64 {
        let pages = read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok());
        // SAFETY: no pointers involved.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
        pages.unwrap_or(0) * page
    }

    pub fn memory() -> Reading {
        let (mut total, mut available) = read_to_string("/proc/meminfo").map_or((None, None), |s| text::meminfo(&s));
        // ZFS keeps its file cache outside MemAvailable.
        if let (Some(a), Ok(s)) = (&mut available, read_to_string("/proc/spl/kstat/zfs/arcstats")) {
            *a += text::zfs_reclaimable(&s);
        }
        // A container or a systemd slice may allow less, at any level above us.
        for dir in read_to_string("/proc/self/cgroup").map_or(vec![], |s| text::cgroup_dirs(&s)) {
            let file = |names: [&str; 2]| names.iter().find_map(|n| read_to_string(format!("{dir}/{n}")).ok());
            let limit = file(["memory.max", "memory.limit_in_bytes"]);
            let (Some(limit), Some(used)) = (limit, file(["memory.current", "memory.usage_in_bytes"])) else { continue };
            if let Some((limit, room)) = text::cgroup_room(&limit, &used, &read_to_string(format!("{dir}/memory.stat")).unwrap_or_default()) {
                total = Some(total.map_or(limit, |t| t.min(limit)));
                available = Some(available.map_or(room, |a| a.min(room)));
            }
        }
        Reading {
            total,
            available: available.map(|a| a + resident()),
            pressure: read_to_string("/proc/pressure/memory").map_or_else(|_| Default::default(), |s| text::pressure(&s)),
            free_cpus: None,
        }
    }

    pub fn ticks() -> Option<(Ticks, f64)> {
        // SAFETY: no pointers involved. The cast is because the C libraries disagree about the first argument's type.
        let own_nice = unsafe { libc::getpriority(libc::PRIO_PROCESS as _, 0) };
        text::cpu_ticks(&read_to_string("/proc/stat").ok()?, own_nice > 0)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod os {
    pub fn memory() -> super::Reading {
        super::Reading::default()
    }

    pub fn ticks() -> Option<(super::Ticks, f64)> {
        None
    }
}

/// The formats of Linux's /proc and cgroup files, apart from reading them so that they are tested on every system.
#[cfg(any(target_os = "linux", test))]
mod text {
    use super::{Pressure, Ticks};

    /// The number after `key`, for lines like `MemTotal: 123 kB` or `inactive_file 123`.
    fn field(s: &str, key: &str) -> Option<u64> {
        s.lines().find_map(|l| {
            let mut words = l.split_whitespace();
            (words.next()?.trim_end_matches(':') == key).then(|| words.next()?.parse().ok())?
        })
    }

    /// Total and available memory. `MemAvailable` counts reclaimable caches, unlike `MemFree`.
    pub fn meminfo(s: &str) -> (Option<u64>, Option<u64>) {
        let kb = |key| field(s, key).map(|v| v * 1024);
        (kb("MemTotal"), kb("MemAvailable"))
    }

    /// Half of what ZFS's cache holds above its minimum: it gives memory back, but not at once. Lines are `name type value`.
    pub fn zfs_reclaimable(s: &str) -> u64 {
        let get = |key| s.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')?.split_whitespace().nth(1)?.parse::<u64>().ok());
        match (get("size"), get("c_min")) {
            (Some(size), Some(min)) => size.saturating_sub(min) / 2,
            _ => 0,
        }
    }

    /// The directories of this process's memory cgroup and all its parents, from /proc/self/cgroup (v2, then v1).
    pub fn cgroup_dirs(s: &str) -> Vec<String> {
        let mut out = vec![];
        for l in s.lines() {
            let mut parts = l.splitn(3, ':').skip(1);
            let (Some(controllers), Some(path)) = (parts.next(), parts.next()) else { continue };
            let root = match controllers {
                "" => "/sys/fs/cgroup",
                c if c.split(',').any(|c| c == "memory") => "/sys/fs/cgroup/memory",
                _ => continue,
            };
            let mut path = path.trim_end_matches('/');
            loop {
                out.push(format!("{root}{path}"));
                let Some(i) = path.rfind('/') else { break };
                path = &path[..i];
            }
        }
        out
    }

    /// A cgroup's limit and what is left of it; `None` without a limit. Its file cache can be dropped, so it is not "used".
    pub fn cgroup_room(limit: &str, used: &str, stat: &str) -> Option<(u64, u64)> {
        let limit = limit.trim().parse::<u64>().ok()?; // "max": no limit
        let cache = field(stat, "total_inactive_file").or_else(|| field(stat, "inactive_file")).unwrap_or(0);
        let used = used.trim().parse::<u64>().ok()?.saturating_sub(cache);
        Some((limit, limit.saturating_sub(used)))
    }

    /// Pressure stall information: the share of the last 10 seconds in which tasks waited for memory.
    pub fn pressure(s: &str) -> Pressure {
        let avg10 = |kind| {
            let l = s.lines().find(|l| l.starts_with(kind))?;
            l.split_whitespace().find_map(|w| w.strip_prefix("avg10=")?.parse::<f64>().ok())
        };
        if avg10("full").is_some_and(|v| v >= 10.0) {
            Pressure::Critical
        } else if avg10("some").is_some_and(|v| v >= 10.0) {
            Pressure::Warning
        } else {
            Pressure::Normal
        }
    }

    /// CPU time so far and the number of CPUs, from /proc/stat. Low-priority (nice) work makes way for ours, so it counts
    /// for a quarter, unless we are low-priority too. Waiting for a disk (iowait) is idle time: load average counts it.
    pub fn cpu_ticks(s: &str, we_are_nice: bool) -> Option<(Ticks, f64)> {
        let cpus = s.lines().filter(|l| l.strip_prefix("cpu").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))).count();
        let v: Vec<f64> = s.lines().find_map(|l| l.strip_prefix("cpu "))?.split_whitespace().filter_map(|w| w.parse().ok()).collect();
        // The guest columns after `steal` are already part of user and nice.
        let [user, nice, system, idle, iowait, irq, softirq, steal] = *v.first_chunk::<8>()?;
        let weight = if we_are_nice { 1.0 } else { 0.25 };
        let busy = user + nice * weight + system + irq + softirq + steal;
        (cpus > 0).then_some((Ticks { busy, all: user + nice + system + idle + iowait + irq + softirq + steal }, cpus as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn meminfo_uses_available_not_free() {
        let s = "MemTotal:       30408704 kB\nMemFree:         5242880 kB\nMemAvailable:    6291456 kB\nBuffers: 0 kB\n";
        assert_eq!(text::meminfo(s), (Some(29 * GB), Some(6 * GB)));
        assert_eq!(text::meminfo("nonsense"), (None, None));
    }

    #[test]
    fn zfs_cache_counts_at_half_above_its_minimum() {
        let s = "13 1 0x01 147 39984 5 9\nname                            type data\nhits                            4    99\n\
                 c                               4    7\nc_min                           4    1073741824\nsize                            4    9663676416\n\
                 compressed_size                 4    5\n";
        assert_eq!(text::zfs_reclaimable(s), 4 * GB);
        assert_eq!(text::zfs_reclaimable(""), 0);
        assert_eq!(text::zfs_reclaimable("size 4 10\nc_min 4 20\n"), 0);
    }

    #[test]
    fn cgroups_list_every_parent() {
        assert_eq!(text::cgroup_dirs("0::/user.slice/job.scope\n"), ["/sys/fs/cgroup/user.slice/job.scope", "/sys/fs/cgroup/user.slice", "/sys/fs/cgroup"]);
        assert_eq!(text::cgroup_dirs("0::/\n"), ["/sys/fs/cgroup"]);
        assert_eq!(text::cgroup_dirs("12:cpu,cpuacct:/a\n5:memory:/docker/x\n"), ["/sys/fs/cgroup/memory/docker/x", "/sys/fs/cgroup/memory/docker", "/sys/fs/cgroup/memory"]);
        assert!(text::cgroup_dirs("").is_empty());
    }

    #[test]
    fn cgroup_file_cache_is_not_used_memory() {
        assert_eq!(text::cgroup_room("4000\n", "3000\n", "anon 1\ninactive_file 1000\n"), Some((4000, 2000)));
        assert_eq!(text::cgroup_room("4000", "3000", "inactive_file 1\ntotal_inactive_file 500\n"), Some((4000, 1500)));
        assert_eq!(text::cgroup_room("max\n", "3000\n", ""), None);
        assert_eq!(text::cgroup_room("100", "300", ""), Some((100, 0)));
    }

    #[test]
    fn pressure_levels() {
        let s = |some, full| format!("some avg10={some} avg60=0.00 avg300=0.00 total=1\nfull avg10={full} avg60=0.00 avg300=0.00 total=1\n");
        assert_eq!(text::pressure(&s("0.00", "0.00")), Pressure::Normal);
        assert_eq!(text::pressure(&s("25.10", "3.00")), Pressure::Warning);
        assert_eq!(text::pressure(&s("60.00", "40.00")), Pressure::Critical);
        assert_eq!(text::pressure(""), Pressure::Normal);
    }

    #[test]
    fn nice_work_and_disk_waits_leave_the_cpus_free() {
        let stat = |user: u32, nice: u32, idle: u32, iowait: u32| {
            let cores: String = (0..16).map(|i| format!("cpu{i} 0 0 0 0 0 0 0 0 0 0\n")).collect();
            format!("cpu  {user} {nice} 0 {idle} {iowait} 0 0 0 0 0\n{cores}intr 1 2 3\n")
        };
        let free = |s: String, we_are_nice, own| {
            let (a, cpus) = text::cpu_ticks(&stat(0, 0, 0, 0), we_are_nice).unwrap();
            free_cpus(cpus, a, text::cpu_ticks(&s, we_are_nice).unwrap().0, own).unwrap()
        };
        assert_eq!(free(stat(0, 1300, 300, 0), false, 0.0), 16.0 - 3.25); // a 13-core transcode at nice 10
        assert_eq!(free(stat(0, 1300, 300, 0), true, 0.0), 3.0); // we are nice too: it is an equal
        assert_eq!(free(stat(1300, 0, 300, 0), false, 0.0), 3.0);
        assert_eq!(free(stat(0, 0, 100, 1500), false, 0.0), 16.0);
        assert_eq!(free(stat(1600, 0, 0, 0), false, 12.0), 12.0); // 12 of the 16 busy cores are ours
        assert!(text::cpu_ticks("cpu 1 2\n", false).is_none());
        assert_eq!(free_cpus(8.0, Ticks::default(), Ticks::default(), 0.0), None); // no time has passed
    }

    /// The real thing on whatever runs the tests.
    #[test]
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn this_machine_can_be_read() {
        let mut m = Machine::default();
        let first = m.read();
        assert_eq!(first.free_cpus, None, "one reading says nothing about load");
        std::thread::sleep(std::time::Duration::from_millis(200));
        let r = m.read();
        let (total, available) = (r.total.unwrap(), r.available.unwrap());
        assert!(total > GB / 4 && available > 0 && available < 2 * total, "{r:?}");
        assert!(r.free_cpus.unwrap() >= 0.0, "{r:?}");
    }
}
