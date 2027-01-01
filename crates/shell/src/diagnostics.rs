//! Opt-in, bounded, numeric diagnostics for support. Never serialize State,
//! Config, the contents of notifications, paths, usernames or input events.
pub(crate) mod activity;
mod peak;
use crate::{app::App, state::State, tools::ResultMsg};
use serde_json::{json, Value};
use lunet_core::{i18n::tr, tools::Feature};
use lunet_platform::{metrics::Vitals, util};
use std::{collections::VecDeque, io::Write, path::Path, time::Instant};

#[derive(Debug, Clone)]
struct Point {
    work: activity::Work,
    view: &'static str,
    at: i64,
    sample: Vitals,
    redraw: [(f32, f32); 7],
    delay_ms: u64,
    max_redraw_us: u64,
    max_dispatch_us: u64,
    cache_bytes: usize,
}
impl Point {
    fn data(&self) -> Value {
        let v = &self.sample;
        json!({
            "unix_s":self.at,"view":self.view,
            "cpu_breakdown":v.threads.as_ref().map(activity::cpu),"ui":self.work.data(),
            "cpu_percent":v.cpu,"working_set_bytes":v.memory,
            "private_working_set_bytes":v.private_memory,"private_commit_bytes":v.private_commit,
            "gpu_percent":v.gpu,"vram_bytes":v.vram,
            "sensor_read_ms":v.sampled_ms,"delivery_ms":self.delay_ms,
            "slowest_frame_us":self.max_redraw_us,"slowest_dispatch_us":self.max_dispatch_us,
            "cached_image_bytes":self.cache_bytes,"redraw_hz_mean_ms":self.redraw
        })
    }
}
#[derive(Default)]
pub struct History {
    recent: VecDeque<Point>,
    spikes: Vec<Point>,
    pub(crate) work: activity::Work,
    pub(crate) view: &'static str,
    slowest_frame: u64,
    slowest_dispatch: u64,
    pub requested: Option<Instant>,
    pub saving: bool,
}
impl History {
    pub fn duration(&mut self, start: Instant, redraw: bool) {
        let peak = if redraw { &mut self.slowest_frame } else { &mut self.slowest_dispatch };
        *peak = (*peak).max(start.elapsed().as_micros() as u64);
    }
    pub fn record(&mut self, sample: &Vitals, redraw: [(f32, f32); 7], cache_bytes: usize) {
        if self.recent.len() >= 80 {
            self.recent.pop_front();
        }
        let point = Point {
            work: std::mem::take(&mut self.work),
            view: self.view,
            at: util::now(),
            sample: sample.clone(),
            redraw,
            delay_ms: self.requested.take().map_or(0, |v| v.elapsed().as_millis() as u64),
            max_redraw_us: std::mem::take(&mut self.slowest_frame),
            max_dispatch_us: std::mem::take(&mut self.slowest_dispatch),
            cache_bytes,
        };
        // Retain the eight busiest samples even if the user opens Settings
        // several minutes after the original spike.
        if let Some(cpu) = sample.cpu.filter(|c| c.is_finite() && *c > 0.) {
            let rank = self.spikes.partition_point(|p| p.sample.cpu.unwrap_or_default() > cpu);
            if rank < 8 {
                if self.spikes.len() == 8 {
                    self.spikes.pop();
                }
                self.spikes.insert(rank, point.clone());
            }
        }
        self.recent.push_back(point);
    }
    pub fn stop(&mut self) {
        let saving = self.saving;
        *self = Self { saving, ..Default::default() };
    }
}

pub fn bitmap_bytes(st: &State) -> usize {
    st.icons.borrow().values().flatten().map(|icon| icon.bgra.len()).sum()
}
fn report(st: &State, displays: Vec<[i32; 3]>) -> Value {
    let h = &st.extra.history;
    let max = |f: fn(&Point) -> u64| h.recent.iter().map(f).max().unwrap_or(0);
    let mut cpu: Vec<_> = h.recent.iter().filter_map(|p| p.sample.cpu.filter(|v| v.is_finite())).collect();
    cpu.sort_by(f32::total_cmp);
    let mean = (!cpu.is_empty()).then(|| cpu.iter().sum::<f32>() / cpu.len() as f32);
    let p95 = cpu.get((cpu.len() * 95).div_ceil(100).saturating_sub(1));
    json!({
        "schema":"Lunet.Diagnostics.2",
        "summary":{"recent_samples":cpu.len(),"recent_mean_cpu_percent":mean,"recent_p95_cpu_percent":p95,
            "recent_max_cpu_percent":cpu.last(),"recent_samples_at_least_6_percent":cpu.iter().filter(|n|**n>=6.).count(),
            "peak_since_diagnostics_enabled":h.spikes.first().and_then(|r|r.sample.cpu)},
        "busiest_intervals":h.spikes.iter().map(Point::data).collect::<Vec<_>>(),
        "interpretation":"Workers are sorted by measured CPU time of Lunet threads. Unattributed includes OS threads and sampling skew. Percentages are shares of all logical processors. Handler times are elapsed wall time, not CPU. Busiest intervals may also appear in recent. A missing first delta is normal.",
        "version":env!("CARGO_PKG_VERSION"),
        "portable":cfg!(feature="portable"),
        "win11":util::win11(),
        "displays_width_height_scale_percent":displays,
        "taskbar":{"continuous":st.cfg.bar.continuous,"stable_blur":st.cfg.bar.stable_blur,
            "reserve_space":st.cfg.bar.reserves_space(),"task_progress":st.cfg.bar.task_progress,
            "all_displays":st.cfg.bar.all_screens,"animations":st.look.animations,
            "size":st.cfg.general.size, "background":st.cfg.look.glass},
        "features":st.cfg.tools.enabled,
        "cache":{"icon_count":st.icons.borrow().len(),"icon_bytes":bitmap_bytes(st)},
        "worker":{"alt_snap_active":st.extra.alt.is_some(),"sensors_http":st.cfg.tools.sensors_http},
        "peaks":{"frame_us":max(|p|p.max_redraw_us).max(h.slowest_frame),"event_dispatch_us":max(|p|p.max_dispatch_us).max(h.slowest_dispatch),
            "probe_delivery_ms":max(|p|p.delay_ms),"working_set_bytes":max(|p|p.sample.memory.unwrap_or_default()),
            "private_working_set_bytes":h.recent.iter().filter_map(|p|p.sample.private_memory).max(),
            "private_commit_bytes":h.recent.iter().filter_map(|p|p.sample.private_commit).max()},
        "notes":"working_set_bytes includes shareable pages. private_working_set_bytes is resident private RAM. Commit is a separate metric. GPU counters are active on the About page or with the hardware monitor enabled. UI timings exclude idle waits. Probe delivery includes sampling and queue time. Pairs per panel are redraws/second and mean draw time in milliseconds. Null means unavailable.",
        "panel_order":["all","tray","apps","player","start","settings","other"],
        "recent":h.recent.iter().map(Point::data).collect::<Vec<_>>()
    })
}

fn write_report(path: &Path, data: &Value) -> Result<(), ()> {
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        return Err(());
    }
    let folder = path.parent().ok_or(())?.canonicalize().map_err(|_| ())?;
    if folder.starts_with(util::data_dir().canonicalize().map_err(|_| ())?) {
        return Err(());
    }
    let tmp = folder.join(format!(".lunet-diag-{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&tmp).map_err(|_| ())?;
    let result = serde_json::to_writer_pretty(&mut file, data).map_err(|_| ()).and_then(|_| file.write_all(b"\n").and_then(|_| file.sync_all()).map_err(|_| ()));
    drop(file);
    if result.is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(tmp);
        return Err(());
    }
    Ok(())
}

impl App {
    pub fn export_diagnostic(&mut self) {
        if !self.st.on(Feature::Diagnostics) || self.st.extra.history.saving {
            return;
        }
        let displays = self.screens.iter().map(|s| [s.m.w, s.m.h, (s.m.scale * 100.).round() as i32]).collect();
        let state = report(&self.st, displays);
        let parent = self.settings_owner();
        let link = self.link.clone();
        self.st.extra.history.saving = true;
        if std::thread::Builder::new()
            .name("Lunet diagnostics".into())
            .spawn(move || {
                let outcome = match crate::profiles::diagnostics_file(parent) {
                    Ok(Some(path)) => Some(write_report(&path, &state).is_ok()),
                    Ok(None) => None,
                    Err(_) => Some(false),
                };
                link.send(crate::jobs::Msg::Tool(ResultMsg::Diagnostics(outcome)));
            })
            .is_err()
        {
            self.st.extra.history.saving = false;
            self.say(tr("Diagnostics"), tr("That did not work"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_busy_intervals_after_ring_wrap_and_discards_on_stop() {
        let mut h = History::default();
        for n in (0..110).rev() {
            h.record(&Vitals { cpu: Some(n as f32 / 10.), ..Default::default() }, [(0., 0.); 7], 0);
        }
        assert_eq!(h.recent.len(), 80);
        assert_eq!(h.spikes.len(), 8);
        assert_eq!(h.spikes[0].sample.cpu, Some(10.9));
        assert_eq!(h.spikes[7].sample.cpu, Some(10.2));
        h.stop();
        assert!(h.spikes.is_empty() && h.recent.is_empty());
    }
    #[test]
    fn both_history_and_retained_peaks_round_trip_as_json() {
        use lunet_platform::metrics::workers::Load;
        let look = util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let h = &mut st.extra.history;
        h.view = "bar";
        h.work.end(activity::Task::Class("settle"), Instant::now());
        let load = Load { interval_ms: 1500, capacity: 8, process_us: 840000, groups_us: vec![("ui", 120000), ("pictures", 600000)] };
        h.record(&Vitals { cpu: Some(7.), memory: Some(1024 * 1024 * 80), private_memory: Some(1024 * 1024 * 31), threads: Some(load), ..Default::default() }, [(0., 0.); 7], 0);
        h.record(&Vitals { cpu: Some(1.), ..Default::default() }, [(0., 0.); 7], 0);
        let encoded = serde_json::to_vec_pretty(&report(&st, vec![[1920, 1080, 125]])).unwrap();
        let v: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(v["schema"], "Lunet.Diagnostics.2");
        assert_eq!(v["summary"]["recent_mean_cpu_percent"], 4.);
        assert_eq!(v["summary"]["recent_samples_at_least_6_percent"], 1);
        assert_eq!(v["busiest_intervals"][0], v["recent"][0]);
        assert_eq!(v["recent"][0]["cpu_breakdown"]["largest_group"], "pictures");
        assert_eq!(v["recent"][0]["ui"]["handlers_by_wall_time"][0]["stage"], "settle");
        assert_eq!(v["recent"][1]["ui"]["handlers_by_wall_time"], json!([]));
    }
    #[test]
    fn never_serialize_personal_data_or_paths() {
        let look = util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.cfg.general.name = "PRIVATE_name".into();
        st.cfg.tools.fps_file = r"C:\Users\PRIVATE_account\Desktop\monitor.csv".into();
        st.cfg.tools.icon_order.push("pin:PRIVATE_icon".into());
        st.cfg.tools.progress_hidden.insert("PRIVATE_app".into());
        st.cfg.bar.pins = Some(vec!["PRIVATE_program".into()]);
        for n in 0..110 {
            st.extra.history.record(&Vitals { memory: Some(n), private_memory: Some(n / 2), private_commit: Some(n * 2), ..Default::default() }, [(0., 0.); 7], 0);
        }
        let r = report(&st, vec![[2560, 1440, 125]]);
        assert_eq!(r["recent"].as_array().unwrap().len(), 80);
        assert_eq!(r["peaks"]["working_set_bytes"], 109);
        assert!(r["summary"]["recent_mean_cpu_percent"].is_null());
        assert_eq!(r["peaks"]["private_working_set_bytes"], 54);
        assert_eq!(r["peaks"]["private_commit_bytes"], 218);
        assert_eq!(r["recent"][79]["private_working_set_bytes"], 54);
        assert!(!r.to_string().contains("PRIVATE"));
        st.extra.history.stop();
        assert!(st.extra.history.recent.is_empty());
    }
}
