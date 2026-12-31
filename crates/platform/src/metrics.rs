//! Optional resource counters. Created, polled and destroyed on the same
//! worker, never on the UI thread. Values are absent until actually measured.
mod sensors;
pub mod workers;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

#[derive(Default, Clone, Debug)]
pub struct Vitals {
    pub cpu: Option<f32>,
    /// All resident pages, including DLLs and other shareable mappings.
    pub memory: Option<u64>,
    /// Resident private pages. Never substitute commit or the total working set.
    pub private_memory: Option<u64>,
    pub private_commit: Option<u64>,
    pub gpu: Option<f32>,
    pub vram: Option<u64>,
    pub system_gpu: Option<f32>,
    pub system_vram: Option<u64>,
    pub fps: Option<f32>,
    pub sensors: Sensors,
    pub sampled_ms: f32,
    pub threads: Option<workers::Load>,
}
#[derive(Default, Clone, Debug)]
pub struct Sensors {
    pub cpu_c: Option<f32>,
    pub gpu_c: Option<f32>,
    pub cpu_w: Option<f32>,
    pub gpu_w: Option<f32>,
}

struct Counters {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    adapter: PDH_HCOUNTER,
    process: PDH_HCOUNTER,
}
impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
impl Counters {
    fn open() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |name: PCWSTR| {
                let mut h = PDH_HCOUNTER::default();
                if PdhAddEnglishCounterW(query, name, 0, &mut h) == 0 {
                    h
                } else {
                    PDH_HCOUNTER::default()
                }
            };
            Some(Counters {
                query,
                engine: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
                adapter: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                process: add(w!(r"\GPU Process Memory(*)\Dedicated Usage")),
            })
        }
    }
    fn values(h: PDH_HCOUNTER, mut add: impl FnMut(&str, f64)) -> bool {
        if h.0.is_null() {
            return false;
        }
        unsafe {
            let (mut size, mut count) = (0, 0);
            if PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut size, &mut count, None) != PDH_MORE_DATA || size == 0 || size > 8 << 20 {
                return false;
            }
            let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // PDH stores the name strings after the array, in the same buffer.
            let mut data = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(item)];
            if PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut size, &mut count, Some(data.as_mut_ptr())) != 0 || count as usize > data.len() {
                return false;
            }
            let mut ok = false;
            for v in &data[..count as usize] {
                let name = v.szName;
                if name.is_null() || v.FmtValue.CStatus > 1 {
                    continue;
                }
                let n = v.FmtValue.Anonymous.doubleValue;
                if !n.is_finite() || n < 0. {
                    continue;
                }
                if let Ok(label) = name.to_string() {
                    add(&label, n);
                    ok = true;
                }
            }
            ok
        }
    }
    fn sample(&self, out: &mut Vitals) {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return;
        }
        let tag = format!("pid_{}_", std::process::id());
        let mut engines = std::collections::HashMap::<String, f64>::new();
        let mut own = std::collections::HashMap::<String, f64>::new();
        if Self::values(self.engine, |name, v| {
            if let Some((_, engine)) = name.split_once("_luid_") {
                *engines.entry(engine.into()).or_default() += v;
                if name.starts_with(&tag) {
                    *own.entry(engine.into()).or_default() += v;
                }
            }
        }) && !engines.is_empty()
        {
            let peak = |map: std::collections::HashMap<String, f64>| map.values().copied().fold(0., f64::max).min(100.) as f32;
            out.system_gpu = Some(peak(engines));
            out.gpu = Some(peak(own));
        }
        let mut bytes = 0.;
        if Self::values(self.adapter, |_, v| bytes += v) {
            out.system_vram = Some(bytes as u64);
        }
        let mut bytes = 0.;
        if Self::values(self.process, |name, v| {
            if name.starts_with(&tag) {
                bytes += v
            }
        }) {
            out.vram = Some(bytes as u64);
        }
    }
}
#[derive(Default)]
pub struct Probe {
    counters: Option<Counters>,
    last: Option<(u64, Instant)>,
    tried: bool,
    workers: workers::Sampler,
}
/// EX2 provides all three numbers in one snapshot without walking page tables.
/// Older Windows versions may accept only EX or leave the extra fields zero.
pub(crate) fn memory_counters(proc: windows::Win32::Foundation::HANDLE) -> Option<PROCESS_MEMORY_COUNTERS_EX2> {
    let mut mem = PROCESS_MEMORY_COUNTERS_EX2::default();
    for len in [size_of::<PROCESS_MEMORY_COUNTERS_EX2>(), size_of::<PROCESS_MEMORY_COUNTERS_EX>()] {
        mem.cb = len as u32;
        // Both versions share the same prefix. Windows writes at most cb bytes.
        if unsafe { GetProcessMemoryInfo(proc, std::ptr::from_mut(&mut mem).cast(), mem.cb) }.is_ok() {
            if len < size_of::<PROCESS_MEMORY_COUNTERS_EX2>() { mem.PrivateWorkingSetSize = 0; }
            return Some(mem);
        }
    }
    None
}

fn ticks(v: FILETIME) -> u64 {
    (v.dwHighDateTime as u64) << 32 | v.dwLowDateTime as u64
}
impl Probe {
    pub fn sample(&mut self, http: bool, csv: &str, pid: u32) -> Vitals {
        self.collect(true,true,true,http,csv,pid)
    }
    pub fn collect(&mut self, hardware:bool, graphics:bool, trace:bool, http: bool, csv: &str, pid: u32) -> Vitals {
        let start = Instant::now();
        let mut out = Vitals::default();
        let mut delta = None;
        unsafe {
            let proc = GetCurrentProcess();
            if let Some(mem) = memory_counters(proc) {
                out.memory = Some(mem.WorkingSetSize as u64);
                out.private_memory = (mem.PrivateWorkingSetSize > 0).then_some(mem.PrivateWorkingSetSize as u64);
                out.private_commit = Some(mem.PrivateUsage as u64);
            }
            let (mut created, mut exited, mut kernel, mut user) = Default::default();
            if GetProcessTimes(proc, &mut created, &mut exited, &mut kernel, &mut user).is_ok() {
                let t = ticks(kernel) + ticks(user);
                if let Some((before, at)) = self.last {
                    let secs = start.saturating_duration_since(at).as_secs_f64();
                    let threads = std::thread::available_parallelism().map_or(1, usize::from);
                    if secs > 0.01 {
                        let used = t.saturating_sub(before);
                        out.cpu = Some((used as f64 / (100_000. * secs * threads as f64)).min(100.) as f32);
                        delta = Some((secs, threads, used));
                    }
                }
                self.last = Some((t, start));
            }
        }
        if trace {
            out.threads = self.workers.update(delta);
        } else {
            self.workers = workers::Sampler::default();
        }
        // The wildcard PDH query covers every GPU engine of every process.
        // Keep it only while a consumer actually needs graphics counters.
        if !graphics && !hardware {
            self.counters = None;
            self.tried = false;
        } else if !self.tried {
            self.counters = Counters::open();
            self.tried = true;
        }
        if let Some(c) = &self.counters {
            c.sample(&mut out);
        }
        if http {
            out.sensors = local_sensors().unwrap_or_default();
        }
        if hardware {sensors::complete(&mut out.sensors);}
        if !csv.is_empty() {
            out.fps = read_fps(csv, pid);
        }
        out.sampled_ms = start.elapsed().as_secs_f32() * 1000.;
        out
    }
}

/// Explicit opt-in only. Loopback, fixed path, no credentials, no redirects.
fn local_sensors() -> Option<Sensors> {
    use std::net::{SocketAddr, TcpStream};
    let addr = SocketAddr::from(([127, 0, 0, 1], 8085));
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_millis(170)).ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(370))).ok()?;
    socket.set_write_timeout(Some(Duration::from_millis(370))).ok()?;
    socket.write_all(b"GET /data.json HTTP/1.0\r\nHost: 127.0.0.1:8085\r\nAccept: application/json\r\nConnection: close\r\n\r\n").ok()?;
    let mut raw = String::new();
    socket.take(2 << 20).read_to_string(&mut raw).ok()?;
    let (head, data) = raw.split_once("\r\n\r\n")?;
    if head.lines().next()?.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    let json: serde_json::Value = serde_json::from_str(data).ok()?;
    let mut s = Sensors::default();
    parse(&json, &mut s, 0);
    Some(s)
}
fn parse(json: &serde_json::Value, s: &mut Sensors, level: usize) {
    if level > 18 {
        return;
    }
    if let Some(c) = json["Children"].as_array() {
        for v in c {
            parse(v, s, level + 1);
        }
    }
    let Some(id) = json["SensorId"].as_str() else { return };
    let id = id.to_ascii_lowercase();
    let cpu = id.contains("cpu");
    if !cpu && !id.contains("gpu") {
        return;
    }
    let raw = json["Value"].as_str().unwrap_or("");
    let value = json["Value"].as_f64().map(|n| n as f32).or_else(|| raw.split_whitespace().next()?.replace(',', ".").parse::<f32>().ok());
    let Some(mut value) = value.filter(|v| v.is_finite()) else { return };
    let name = json["Text"].as_str().unwrap_or("").to_ascii_lowercase();
    let t = if id.contains("/temperature/") {
        if raw.contains("°F") {
            value = (value - 32.) * 5. / 9.;
        }
        if !(-40.0..=180.).contains(&value) || name.contains("memory") {
            return;
        }
        if cpu {
            &mut s.cpu_c
        } else {
            &mut s.gpu_c
        }
    } else if id.contains("/power/") && (0.0..=3000.).contains(&value) {
        if cpu {
            &mut s.cpu_w
        } else {
            &mut s.gpu_w
        }
    } else {
        return;
    };
    *t = Some(t.map_or(value, |v| v.max(value)));
}
fn read_fps(path: &str, pid: u32) -> Option<f32> {
    if !path.to_ascii_lowercase().ends_with(".csv") || path.starts_with("\\\\") || path.starts_with("//") {
        return None;
    }
    let f = std::fs::File::open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.modified().ok()?.elapsed().ok()?.as_secs() > 6 {
        return None;
    }
    let mut reader = BufReader::new(f);
    let mut head = String::new();
    reader.by_ref().take(4096).read_line(&mut head).ok()?;
    let mut body = String::new();
    if meta.len() > 131072 {
        reader.seek(SeekFrom::End(-131072)).ok()?;
        reader.read_line(&mut body).ok()?;
        body.clear();
    }
    reader.take(131072).read_to_string(&mut body).ok()?;
    frames(&head, &body, pid)
}
fn frames(head: &str, data: &str, pid: u32) -> Option<f32> {
    let headers = head.trim().split(',').map(|v| v.trim().trim_matches('"')).collect::<Vec<_>>();
    let index = |key: &str| headers.iter().position(|v| v.eq_ignore_ascii_case(key));
    let col = index("MsBetweenPresents").or_else(|| index("FrameTime"))?;
    let process = index("ProcessID");
    let mut last = None;
    let mut sum = 0.;
    let mut n = 0;
    for row in data.lines().rev().take(500) {
        let field = |i: usize| row.split(',').nth(i).map(|s| s.trim().trim_matches('"'));
        if let Some(i) = process {
            let Some(p) = field(i).and_then(|s| s.parse::<u32>().ok()) else { continue };
            let k = *last.get_or_insert(p);
            if pid != 0 && p != pid || pid == 0 && p != k {
                continue;
            }
        }
        if let Some(ms) = field(col).and_then(|s| s.parse::<f32>().ok()).filter(|v| (0.05..=5000.).contains(v)) {
            sum += ms;
            n += 1;
            if n == 120 {
                break;
            }
        }
    }
    (n >= 3).then(|| n as f32 * 1000. / sum)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_fake_frame_rate_or_unrelated_process() {
        let text = "a,8,10\nb,9,200\na,8,10\na,8,10\n";
        assert_eq!(frames("Application,ProcessID,FrameTime", text, 8), Some(100.));
        assert_eq!(frames("Application,ProcessID,MsBetweenPresents", text, 9), None);
        assert_eq!(frames("Application,ProcessID,CPUStartTime", text, 8), None);
    }
    #[test]
    fn read_localised_sensors() {
        let raw = serde_json::json!({"Children":[{"SensorId":"/amdcpu/0/temperature/1","Value":"42,5 °C"},
            {"SensorId":"/gpu-nvidia/0/power/0","Value":"156.4 W"},{"SensorId":"/ram/0/temperature/0","Value":"66 °C"}]});
        let mut s = Sensors::default();
        parse(&raw, &mut s, 0);
        assert_eq!(s.cpu_c, Some(42.5));
        assert_eq!(s.gpu_w, Some(156.4));
        assert_eq!(s.gpu_c, None);
    }
    #[test]
    fn own_process_metrics_are_finite_after_warmup() {
        let mut p = Probe::default();
        let start = p.sample(false, "", 0);
        assert!(start.cpu.is_none() && start.memory.unwrap() > 0);
        assert!(start.private_commit.is_some_and(|n| n > 0));
        assert!(start.private_memory.is_none_or(|n| n > 0 && n <= start.memory.unwrap()));
        std::thread::sleep(Duration::from_millis(120));
        let current = p.sample(false, "", 0);
        assert!(current.cpu.is_some_and(|v| (0.0..=100.).contains(&v)));
        eprintln!("Lunet performance sample {current:?}");
        assert!(current.threads.is_some());
        let idle = p.collect(false, false, false, false, "", 0);
        assert!(idle.memory.is_some() && idle.threads.is_none());
        assert!(idle.gpu.is_none() && idle.vram.is_none() && p.counters.is_none() && !p.tried);
    }
}
