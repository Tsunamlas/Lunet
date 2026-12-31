//! Process-local CPU accounting. Labels are static component names, never OS
//! thread descriptions, document names, paths or command lines.
use super::ticks;
use std::collections::BTreeMap;
use std::sync::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};

type Totals = BTreeMap<&'static str, u64>;

#[derive(Default)]
struct Registry {
    live: BTreeMap<u32, (&'static str, u64)>,
    finished: Totals,
}

static THREADS: Mutex<Registry> = Mutex::new(Registry { live: BTreeMap::new(), finished: BTreeMap::new() });

pub struct Registration(u32, std::marker::PhantomData<std::rc::Rc<()>>);

/// Keep this guard on the registered thread until it exits.
pub fn register(name: &'static str) -> Registration {
    let id = unsafe { GetCurrentThreadId() };
    THREADS.lock().unwrap_or_else(|e| e.into_inner()).live.insert(id, (name, 0));
    Registration(id, std::marker::PhantomData)
}

fn cpu(thread: HANDLE) -> Option<u64> {
    let (mut a, mut b, mut k, mut u) = Default::default();
    unsafe { GetThreadTimes(thread, &mut a, &mut b, &mut k, &mut u) }.ok()?;
    Some(ticks(k).saturating_add(ticks(u)))
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut r = THREADS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((name, last)) = r.live.remove(&self.0) {
            let end = cpu(unsafe { GetCurrentThread() }).unwrap_or(last);
            *r.finished.entry(name).or_default() += end.max(last);
        }
    }
}

// At most one short-lived query handle at once. Never scan other processes.
fn snapshot() -> Totals {
    let mut r = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let mut total = r.finished.clone();
    for (&id, (name, t)) in &mut r.live {
        if let Ok(h) = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) } {
            *t = cpu(h).unwrap_or(*t).max(*t);
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        *total.entry(name).or_default() += *t;
    }
    total
}

#[derive(Default, Debug, Clone)]
pub struct Load {
    pub interval_ms: u64,
    pub capacity: usize,
    pub process_us: u64,
    pub groups_us: Vec<(&'static str, u64)>,
}

#[derive(Default)]
pub(super) struct Sampler(Option<Totals>);

impl Sampler {
    pub fn update(&mut self, delta: Option<(f64, usize, u64)>) -> Option<Load> {
        let current = snapshot();
        let previous = self.0.replace(current)?;
        let (secs, capacity, ticks) = delta?;
        let groups_us = self
            .0
            .as_ref()?
            .iter()
            .filter_map(|(&name, time)| {
                let us = time.saturating_sub(previous.get(name).copied().unwrap_or(0)) / 10;
                (us != 0).then_some((name, us))
            })
            .collect();
        Some(Load { interval_ms: (secs * 1000.).round() as u64, capacity, process_us: ticks / 10, groups_us })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accounts_for_completed_workers_once() {
        let mut s = Sampler::default();
        let delta = Some((1.5, 8, 4500000));
        assert!(s.update(None).is_none());
        let h = std::thread::spawn(|| {
            let _tag = register("cpu-meter-test");
            let now = std::time::Instant::now();
            while cpu(unsafe { GetCurrentThread() }).is_some_and(|t| t < 200000) && now.elapsed().as_secs() < 5 {
                for _ in 0..8000 {
                    std::hint::spin_loop();
                }
            }
        });
        h.join().unwrap();
        let sample = s.update(delta).unwrap();
        assert_eq!((sample.process_us, sample.capacity, sample.interval_ms), (450000, 8, 1500));
        assert!(sample.groups_us.iter().any(|(g, n)| *g == "cpu-meter-test" && *n > 0));
        assert!(!s.update(delta).unwrap().groups_us.iter().any(|(g, _)| *g == "cpu-meter-test"));
    }
}
