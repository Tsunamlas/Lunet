//! Compare one short interval with nearby quiet intervals, in memory only.
use super::{History, Point};
pub struct Comparison {
    pub at: i64,
    pub cpu: f32,
    pub baseline: f32,
    pub timeline: Vec<(i64, f32)>,
    pub panel: Option<(usize, f32)>,
    pub worker: Option<(&'static str, f32)>,
    pub wait_ms: u64,
}
fn share(p: &Point, name: &str) -> Option<f32> {
    let load = p.sample.threads.as_ref()?;
    if load.capacity == 0 || load.interval_ms == 0 {
        return None;
    }
    let us = load.groups_us.iter().filter(|x| x.0 == name).map(|x| x.1).sum::<u64>();
    Some(us as f32 / (load.capacity as f32 * load.interval_ms as f32 * 10.))
}
fn paint(p: &Point, i: usize) -> f32 {
    let (hz, ms) = p.redraw[i];
    hz * ms
}
impl History {
    pub fn compare(&self) -> Option<Comparison> {
        let valid = |p: &Point| p.sample.cpu.filter(|n| n.is_finite() && *n >= 0.);
        let (at, cpu) = self.recent.iter().enumerate().filter_map(|(i, p)| Some((i, valid(p)?))).max_by(|a, b| a.1.total_cmp(&b.1))?;
        let p = &self.recent[at];
        let near: Vec<_> = self.recent.iter().enumerate().skip(at.saturating_sub(4)).take(at.min(4) + 5).filter_map(|(i, q)| (p.at.abs_diff(q.at) <= 60).then_some((i, q, valid(q)?))).collect();
        let mut others: Vec<_> = near.iter().copied().filter(|x| x.0 != at).collect();
        if others.len() < 2 {
            return None;
        }
        others.sort_by(|a, b| a.2.total_cmp(&b.2));
        // Use one actual sample close to the local median, not a fictional mix of minima.
        let (_, base, baseline) = others[(others.len() - 1) / 2];
        let panel = (1..7).map(|i| (i, paint(p, i) - paint(base, i))).filter(|x| x.1.is_finite() && x.1 > 0.1).max_by(|a, b| a.1.total_cmp(&b.1));
        let worker = p
            .sample
            .threads
            .as_ref()
            .and_then(|t| t.groups_us.iter().filter_map(|&(name, _)| Some((name, share(p, name)? - share(base, name)?))).filter(|x| x.1 > 0.01).max_by(|a, b| a.1.total_cmp(&b.1)));
        Some(Comparison { at: p.at, cpu, baseline, timeline: near.into_iter().map(|(_, q, v)| (q.at, v)).collect(), panel, worker, wait_ms: p.max_dispatch_us / 1000 })
    }
}
#[test]
fn compare_excludes_stale_and_unknown_samples_and_distinguishes_wall_time() {
    use lunet_platform::metrics::{workers::Load, Vitals};
    let mut h = History::default();
    for cpu in [None, Some(0.1), Some(6.4), Some(0.2)] {
        let mut redraw = [(0., 0.); 7];
        let peak = cpu == Some(6.4);
        if peak {
            redraw[3] = (20., 0.5);
        }
        h.record(
            &Vitals { cpu, threads: Some(Load { interval_ms: 1000, capacity: 4, process_us: 260000, groups_us: vec![("ui", if peak { 250000 } else { 10000 })] }), ..Default::default() },
            redraw,
            0,
        );
    }
    let p = h.compare().unwrap();
    assert_eq!(p.panel, Some((3, 10.)));
    assert_eq!(p.worker, Some(("ui", 6.)));
    assert_eq!(p.timeline.len(), 3);
    h.recent[1].at -= 500;
    assert!(h.compare().is_none());
    h.stop();
    assert!(h.compare().is_none());
}
