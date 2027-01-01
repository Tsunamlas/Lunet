//! The worker exists only while a feature needs it. Never queue two probes.
use crate::{
    app::{App, Tick},
    jobs::Msg,
    state::{State, What},
    views::topic,
};
use lunet_core::tools::Feature as F;
use lunet_platform::{
    metrics::{Probe, Vitals},
    util,
};
use std::cell::Cell;
use std::sync::mpsc::{channel, Sender};
use std::time::Instant;

#[derive(Default)]
pub struct Meter {
    calls: Cell<u32>,
    ns: Cell<u64>,
}
pub struct Interval<'a> {
    m: &'a Meter,
    start: Instant,
}
impl Meter {
    fn start(&self) -> Interval<'_> {
        Interval { m: self, start: Instant::now() }
    }
    fn take(&self, secs: f32) -> (f32, f32) {
        let n = self.calls.take();
        let ns = self.ns.take();
        (n as f32 / secs.max(0.1), ns as f32 / 1_000_000. / n.max(1) as f32)
    }
}
impl Drop for Interval<'_> {
    fn drop(&mut self) {
        self.m.calls.set(self.m.calls.get().saturating_add(1));
        self.m.ns.set(self.m.ns.get().saturating_add(self.start.elapsed().as_nanos() as u64));
    }
}
pub struct Ask {
    pub hardware:bool,
    pub graphics:bool,
    pub trace:bool,
    pub http: bool,
    pub csv: String,
    pub pid: u32,
}
#[derive(Default)]
pub struct Performance {
    tx: Option<Sender<Ask>>,
    pending: bool,
    epoch: u64,
    last: Option<Instant>,
    pub sample: Vitals,
    meters: [Meter; 7],
    pub recent: [(f32, f32); 7],
}
impl State {
    pub fn slow_mode(&self) -> bool {
        self.on(F::Game) && self.extra.fullscreen
    }
    pub fn sample_interval(&self) -> u64 {
        if self.battery_layout() {
            u64::from(self.cfg.tools.battery_period) * 1000
        } else {
            0
        }
    }
    pub fn measure(&self, what: Option<&What>) -> Option<Interval<'_>> {
        use lunet_core::config::Island;
        if !self.profiling() {
            return None;
        }
        let i = match what {
            None => 0,
            Some(What::Island(Island::Status | Island::Tray)) => 1,
            Some(What::Island(Island::Apps)) => 2,
            Some(What::Island(Island::Pill) | What::Player) => 3,
            Some(What::Start) => 4,
            Some(What::Settings(_)) => 5,
            _ => 6,
        };
        Some(self.extra.perf.meters[i].start())
    }
}
impl App {
    pub fn performance_demand(&mut self) {
        if !self.st.profiling() {self.st.extra.history.stop();}
        let want = (self.st.on(F::Sensors) || self.st.profiling()) && !self.st.slow_mode() && self.visible;
        if !want {
            self.cancel(Tick::Metrics);
            if self.st.extra.perf.tx.is_some() {
                let epoch = self.st.extra.perf.epoch.wrapping_add(1);
                self.st.extra.perf = Performance { epoch, ..Default::default() };
            }
        } else if !self.st.extra.perf.pending && !self.waiting(Tick::Metrics) {
            self.after(Tick::Metrics, if self.st.extra.perf.tx.is_none() { 10 } else { self.st.sample_interval().max(1500) });
        }
    }
    pub fn sample_performance(&mut self) {
        if self.st.slow_mode() || !self.visible {
            return;
        }
        let hw = self.st.on(F::Sensors);
        let cfg = &self.st.cfg.tools;
        let graphics = self.st.on(F::Diagnostics) && matches!(self.panel(), Some(What::Settings(crate::state::Page::About)));
        let ask = Ask { hardware: hw, graphics, trace:self.st.profiling(), pid: self.st.wins.iter().find(|w| w.hwnd == self.st.active).map_or(0, |w| w.pid), http: hw && cfg.sensors_http, csv: if hw { cfg.fps_file.clone() } else { String::new() } };
        let perf = &mut self.st.extra.perf;
        if perf.pending {
            return;
        }
        let link = self.link.clone();
        let epoch = perf.epoch;
        let tx = perf.tx.get_or_insert_with(|| {
            let (tx, rx) = channel::<Ask>();
            util::thread("optional sensors", move || {
                let mut probe = Probe::default();
                while let Ok(a) = rx.recv() {
                    let sample=probe.collect(a.hardware,a.graphics,a.trace,a.http,&a.csv,a.pid);
                    link.send(Msg::Tool(crate::tools::ResultMsg::Metrics(epoch, Box::new(sample))));
                }
            });
            tx
        });
        perf.pending = tx.send(ask).is_ok();
        if self.st.cfg.on(F::Diagnostics) || self.st.cfg.on(F::Peaks) { self.st.extra.history.requested=Some(Instant::now()); }
        if !perf.pending {
            perf.tx = None;
            self.after(Tick::Metrics, 5000);
        }
    }
    pub fn metrics_ready(&mut self, epoch: u64, result: Vitals) {
        let perf = &mut self.st.extra.perf;
        if epoch != perf.epoch {
            return;
        }
        perf.pending = false;
        let now = Instant::now();
        let secs = perf.last.map_or(1., |p| now.saturating_duration_since(p).as_secs_f32());
        for (meter, item) in perf.meters.iter().zip(&mut perf.recent) {
            *item = meter.take(secs);
        }
        perf.last = Some(now);
        perf.sample = result;
        if self.st.cfg.on(F::Diagnostics) || self.st.cfg.on(F::Peaks){
            let cache=crate::diagnostics::bitmap_bytes(&self.st);
            self.st.extra.history.view=crate::diagnostics::activity::panel(self.panel());
            let perf=&self.st.extra.perf;
            self.st.extra.history.record(&perf.sample,perf.recent,cache);
        }
        self.dirty |= topic::METRICS;
    }
}

pub fn unit(n: Option<f32>, unit: &str) -> String {
    n.map_or_else(|| "–".into(), |v| format!("{v:.0}{unit}"))
}
pub fn memory(n: Option<u64>) -> String {
    n.map_or_else(|| "–".into(), crate::ui::bytes)
}
pub fn hardware(ui: &mut crate::ui::Ui) {
    use lunet_core::i18n::tr;
    let (st, c) = (ui.st, ui.c);
    let v = &st.extra.perf.sample;
    let d = &v.sensors;
    let mut a = ui.p.area();
    for (label, val) in [
        (tr("Processor"), unit(Some(st.stats.cpu * 100.), "%")),
        ("GPU", unit(v.system_gpu, "%")),
        ("VRAM", memory(v.system_vram)),
        ("FPS · PresentMon", if v.fps.is_none() && st.cfg.tools.fps_file.is_empty(){tr("Choose file").to_owned()}else{unit(v.fps,"")}),
        ("CPU · °C", unit(d.cpu_c, " °C")),
        ("GPU · °C", unit(d.gpu_c, " °C")),
        ("CPU · W", unit(d.cpu_w, " W")),
        ("GPU · W", unit(d.gpu_w, " W")),
    ] {
        let mut line = a.cut_top(34.).inset(6., 0.);
        ui.right(&val, line.cut_right(120.), 13., 600, if val == "–" { c.faint } else { c.text });
        ui.text(label, line, 13., 500, c.dim);
    }
    if [d.cpu_c,d.gpu_c,d.cpu_w,d.gpu_w].contains(&None) {
        ui.para(tr("For missing sensors, enable shared memory in HWiNFO or the LibreHardwareMonitor web server."),a.cut_top(60.).inset(6.,3.),11.5,c.dim);
    }
    ui.button(a.cut_top(38.).inset(1., 1.), None, tr("Settings"), crate::ui::Kind::Normal, crate::state::Act::Open(What::Settings(crate::state::Page::Apps)));
}
