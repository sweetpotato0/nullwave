//! Per-open libproc samples. Only resolve executable names for visible leaders.
use std::{
    collections::HashMap,
    mem::{size_of_val, zeroed},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Copy)]
struct Usage {
    start: u64,
    ticks: u64,
    bytes: u64,
}
#[derive(Default)]
pub(super) struct Sampler {
    time: u64,
    previous: HashMap<i32, Usage>,
}
#[derive(Default)]
pub(crate) struct Rankings {
    pub cpu: Vec<Process>,
    pub memory: Vec<Process>,
    pub restricted: usize,
}
#[derive(Clone)]
pub(crate) struct Process {
    pub pid: i32,
    pub name: String,
    pub bytes: u64,
    pub cpu: Option<f64>,
}
fn process_name(pid: i32) -> String {
    let mut buf = [0u8; 4096];
    // SAFETY: both functions write at most the supplied buffer capacity.
    let n = unsafe {
        let n = libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32);
        if n > 0 {
            n
        } else {
            libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32)
        }
    };
    if n <= 0 {
        return format!("PID {pid}");
    }
    let path = String::from_utf8_lossy(&buf[..(n as usize).min(buf.len())]);
    let path = path.trim_end_matches('\0');
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some((prefix, _)) = path.split_once(".app/")
        && let Some(owner) = prefix.rsplit('/').next()
        && !name.starts_with(owner)
        && !name.eq_ignore_ascii_case(owner)
    {
        return format!("{owner} · {name}");
    }
    name.to_owned()
}
impl Sampler {
    pub(super) fn sample(&mut self, cancel: &AtomicBool) -> Rankings {
        // SAFETY: libproc returns the count of i32 PIDs written to the buffer.
        let now = unsafe { mach2::mach_time::mach_absolute_time() };
        let capacity = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }
            .saturating_add(128)
            .clamp(128, 65536);
        let mut ids = vec![0i32; capacity as usize];
        let n = unsafe {
            libc::proc_listallpids(ids.as_mut_ptr().cast(), size_of_val(ids.as_slice()) as i32)
        };
        let mut current = HashMap::new();
        let mut restricted = 0;
        for pid in ids
            .into_iter()
            .take(n.max(0) as usize)
            .filter(|pid| *pid > 0)
        {
            if cancel.load(Ordering::Acquire) {
                return Rankings::default();
            }
            // SAFETY: RUSAGE_INFO_V0 writes this concrete C struct through its opaque output argument.
            let mut info: libc::rusage_info_v0 = unsafe { zeroed() };
            if unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, (&raw mut info).cast()) }
                == 0
            {
                current.insert(
                    pid,
                    Usage {
                        start: info.ri_proc_start_abstime,
                        ticks: info.ri_user_time.saturating_add(info.ri_system_time),
                        bytes: info.ri_phys_footprint,
                    },
                );
            } else if matches!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::EPERM | libc::EACCES)
            ) {
                restricted += 1;
            }
        }
        self.rank(now, current, restricted, process_name)
    }
    fn rank(
        &mut self,
        now: u64,
        current: HashMap<i32, Usage>,
        restricted: usize,
        name: impl Fn(i32) -> String,
    ) -> Rankings {
        let elapsed = now.saturating_sub(self.time);
        let mut rows: Vec<_> = current
            .iter()
            .map(|(&pid, u)| {
                let cpu = self
                    .previous
                    .get(&pid)
                    .filter(|v| v.start == u.start && elapsed > 0)
                    .and_then(|v| u.ticks.checked_sub(v.ticks))
                    .map(|n| 100. * n as f64 / elapsed as f64);
                Process {
                    pid,
                    name: String::new(),
                    cpu,
                    bytes: u.bytes,
                }
            })
            .collect();
        self.time = now;
        self.previous = current;
        let mut names = HashMap::new();
        let mut top = |rows: &[Process]| {
            rows.iter()
                .take(10)
                .map(|row| Process {
                    name: names
                        .entry(row.pid)
                        .or_insert_with(|| name(row.pid))
                        .clone(),
                    ..row.clone()
                })
                .collect::<Vec<_>>()
        };
        let by_memory = |a: &Process, b: &Process| b.bytes.cmp(&a.bytes).then(a.pid.cmp(&b.pid));
        rows.sort_unstable_by(by_memory);
        let memory = top(&rows);
        rows.sort_unstable_by(|a, b| {
            b.cpu
                .unwrap_or(-1.)
                .total_cmp(&a.cpu.unwrap_or(-1.))
                .then_with(|| by_memory(a, b))
        });
        Rankings {
            memory,
            cpu: top(&rows),
            restricted,
        }
    }
}
#[test]
fn cpu_intervals_exclude_reused_pids_and_do_not_clamp_multicore() {
    let mut sampler = Sampler::default();
    let init = |pid| Usage {
        start: pid,
        ticks: 5,
        bytes: 100,
    };
    let first = sampler.rank(
        20,
        (1..=12).map(|p| (p, init(p as u64))).collect(),
        0,
        |p| p.to_string(),
    );
    assert_eq!(first.memory.len(), 10);
    assert!(first.cpu.iter().all(|p| p.cpu.is_none()));
    let next = sampler.rank(
        30,
        [
            (1, init(25)),
            (
                2,
                Usage {
                    ticks: 30,
                    ..init(2)
                },
            ),
            (
                3,
                Usage {
                    ticks: 3,
                    ..init(3)
                },
            ),
        ]
        .into(),
        2,
        |p| p.to_string(),
    );
    assert_eq!(next.cpu[0].cpu, Some(250.));
    assert_eq!(next.cpu[1].cpu, None);
    assert_eq!(next.cpu[2].cpu, None);
    assert_eq!(next.memory[0].pid, 1);
}
