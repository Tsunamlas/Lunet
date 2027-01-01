//! Fixed categories only. Never format a payload (it may contain a clipboard,
//! keystroke, location, notification, title, file name or application ID).
use crate::{app::Tick, jobs::Msg, state::What, win::Ev};
use serde_json::{json, Value};
use lunet_platform::metrics::workers::Load;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Task {
    Timer(Tick),
    Class(&'static str),
}

pub(crate) fn event(e: &Ev) -> Task {
    Task::Class(match e {
        Ev::Move(..) | Ev::Leave(..) => "pointer",
        Ev::Drag(..) | Ev::Drop(..) => "drag",
        Ev::Settings(..) | Ev::Display | Ev::Dpi | Ev::Power | Ev::Visible(..) | Ev::Resumed | Ev::Composition => "desktop-change",
        Ev::Shell(..) | Ev::Active(..) | Ev::Strip | Ev::Explorer => "shell",
        Ev::Ask(..) => "accessibility",
        _ => "other-input",
    })
}
pub(crate) fn message(m: &Msg) -> Task {
    Task::Class(match m {
        Msg::Windows(..) => "windows",
        Msg::BarTint(..) => "tint",
        Msg::Icon(..) => "icons",
        Msg::Wallpaper(..) | Msg::Wallpapers(..) => "wallpaper",
        Msg::Tray(..) => "tray",
        Msg::Notes(..) => "notifications",
        Msg::Sound(..) | Msg::SessionLevel(..) | Msg::Levels(..) => "audio",
        Msg::Track(..) | Msg::Players(..) => "media",
        Msg::Stats(..) => "statistics",
        Msg::Limits(..) | Msg::Lifetime(..) => "limits",
        Msg::Apps(..) | Msg::AppsChanged | Msg::Pins(..) => "app-list",
        Msg::Tool(..) => "tools",
        _ => "other-worker-reply",
    })
}
pub(crate) fn panel(p: Option<&What>) -> &'static str {
    match p {
        None => "bar",
        Some(What::Settings(crate::state::Page::About)) => "diagnostics",
        Some(What::Settings(_)) => "settings",
        Some(What::Start) => "start",
        Some(What::Quick(_)) => "quick",
        Some(What::Clips | What::Shot) => "clipboard",
        Some(What::Menu(_)) => "menu",
        Some(What::Windows(_)) => "window-preview",
        Some(What::Player) => "player",
        Some(What::Weather) => "weather",
        Some(_) => "other",
    }
}

#[derive(Debug, Clone)]
struct Span {
    task: Task,
    count: u64,
    elapsed_ns: u64,
    max_ns: u64,
}
#[derive(Default, Debug, Clone)]
pub(crate) struct Work {
    spans: Vec<Span>,
    pub passes: u64,
    pub messages: u64,
    pub no_wait: u64,
    pub late_us: u64,
}

impl Work {
    pub fn end(&mut self, task: Task, start: Instant) {
        let ns = start.elapsed().as_nanos() as u64;
        if let Some(c) = self.spans.iter_mut().find(|s| s.task == task) {
            c.count += 1;
            c.elapsed_ns += ns;
            c.max_ns = c.max_ns.max(ns);
        } else {
            self.spans.push(Span { task, count: 1, elapsed_ns: ns, max_ns: ns });
        }
    }
    pub fn data(&self) -> Value {
        let mut items: Vec<_> = self.spans.iter().collect();
        items.sort_unstable_by_key(|s| std::cmp::Reverse(s.elapsed_ns));
        let handlers: Vec<_> = items
            .into_iter()
            .map(|s| {
                let label = match s.task {
                    Task::Timer(t) => format!("timer/{t:?}"),
                    Task::Class(k) => k.into(),
                };
                json!({"stage": label, "calls":s.count, "total_us":s.elapsed_ns/1000, "max_us":s.max_ns/1000})
            })
            .collect();
        json!({"loop_passes": self.passes,"skip_wait":self.no_wait,"win32_messages":self.messages,
               "max_timer_lag_us":self.late_us,"handlers_by_wall_time":handlers})
    }
}

pub(super) fn cpu(load: &Load) -> Value {
    let mut rows = load.groups_us.clone();
    rows.sort_unstable_by_key(|r| std::cmp::Reverse(r.1));
    let sum: u64 = rows.iter().map(|r| r.1).sum();
    let rest = load.process_us.saturating_sub(sum);
    let percent = |us: u64| us as f64 / (load.capacity.max(1) as f64 * load.interval_ms.max(1) as f64 * 10.);
    let groups: Vec<_> = rows.iter().map(|(g, us)| json!({"worker":g,"cpu_us":us,"cpu_percent":percent(*us)})).collect();
    let lead = match rows.first() {
        Some(&(g, n)) if n > rest => g,
        _ if load.process_us == 0 && sum == 0 => "idle",
        _ => "unattributed",
    };
    json!({"interval_ms":load.interval_ms,"logical_processors":load.capacity,
        "process_cpu_us":load.process_us,"largest_group":lead,"workers":groups,
        "unattributed_us":rest,"unattributed_percent":percent(rest),
        "sampling_overlap_us":sum.saturating_sub(load.process_us)})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentages_use_the_same_machine_capacity_as_process_cpu() {
        let sample = Load { interval_ms: 1500, capacity: 8, process_us: 840000, groups_us: vec![("ui", 120000), ("pictures", 600000)] };
        let v = cpu(&sample);
        assert_eq!(v["workers"][0]["cpu_percent"], 5.);
        assert_eq!(v["unattributed_percent"], 1.);
        assert_eq!(v["largest_group"], "pictures");
        assert_eq!(cpu(&Load { process_us: 1000000, groups_us: vec![], ..sample.clone() })["largest_group"], "unattributed");
        assert_eq!(cpu(&Load { process_us: 715000, ..sample })["sampling_overlap_us"], 5000);
    }
    #[test]
    fn a_busy_timer_and_secret_input_have_only_numeric_costs_and_categories() {
        let mut w = Work::default();
        let e = Ev::Drop(123, vec!["SECRET".into()], Some("SECRET".into()),1,2,None);
        w.end(event(&e), Instant::now());
        for _ in 0..1000 {
            w.end(Task::Timer(Tick::BarTint), Instant::now());
        }
        assert_eq!(w.spans.len(), 2);
        let s = w.data().to_string();
        assert!(s.contains("timer/BarTint") && s.contains("1000") && !s.contains("SECRET"));
    }
}
