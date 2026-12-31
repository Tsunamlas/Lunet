//! Read-only sensors. No service, driver installation or elevation.
use super::Sensors;
use windows::core::w;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::*;

/// WDDM reports tenths of a degree. Its Power field is a *percentage*,
/// never display it as watts. On multiple adapters show the warmest reading.
fn graphics_temp() -> Option<f32> {
    let mut data = [D3DKMT_ADAPTERINFO::default(); 32];
    let mut list = D3DKMT_ENUMADAPTERS2 { NumAdapters: data.len() as u32, pAdapters: data.as_mut_ptr() };
    if unsafe { D3DKMTEnumAdapters2(&mut list) }.0 < 0 {
        return None;
    }
    let mut warmest = 0;
    for dev in data.iter().take(list.NumAdapters as usize).filter(|d| d.hAdapter != 0) {
        let mut value = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: dev.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: std::ptr::from_mut(&mut value).cast(),
            PrivateDriverDataSize: size_of_val(&value) as u32,
        };
        unsafe {
            let ok = D3DKMTQueryAdapterInfo(&mut query).0 >= 0;
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: dev.hAdapter });
            if ok && (1..=1500).contains(&value.Temperature) {
                warmest = warmest.max(value.Temperature);
            }
        }
    }
    (warmest > 0).then_some(warmest as f32 / 10.)
}

const HEADER: usize = 48;
fn number(v: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(v.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn table(v: &[u8], now: u64) -> Option<(usize, usize, usize)> {
    if !matches!(v.get(..4)?, b"HWiS" | b"SiWH") || number(v, 4)? != 1 {
        return None;
    }
    // Both byte-packed and 8-byte-aligned headers exist. Accept a
    // candidate only if the timestamp and all table bounds are valid.
    [12, 16].into_iter().find_map(|off| descriptor(v, now, off))
}
fn descriptor(v: &[u8], now: u64, off: usize) -> Option<(usize, usize, usize)> {
    let time = u64::from_le_bytes(v.get(off..off + 8)?.try_into().ok()?);
    if time.abs_diff(now) > 60 {
        return None;
    }
    let start = number(v, off + 20)?;
    let stride = number(v, off + 24)?;
    let n = number(v, off + 28)?;
    if !(off + 32..=4_194_304).contains(&start) || !(316..=4096).contains(&stride) || !(1..=8192).contains(&n) {
        return None;
    }
    let end = start + stride * n;
    (end <= 8 * 1024 * 1024).then_some((start, stride, end))
}
fn name(v: &[u8]) -> String {
    String::from_utf8_lossy(v.split(|b| *b == 0).next().unwrap_or_default()).trim().to_ascii_lowercase()
}

fn readings(v: &[u8], now: u64) -> Option<Sensors> {
    let (first, step, end) = table(v, now)?;
    let mut measure = [(0u8, None); 4];
    for row in v.get(first..end)?.chunks_exact(step) {
        let typ = number(row, 0)?;
        if !matches!(typ, 1 | 5) {
            continue;
        }
        let mut value = f64::from_le_bytes(row[284..292].try_into().ok()?) as f32;
        let label = name(&row[12..140]);
        let unit = name(&row[268..284]);
        if !value.is_finite() {
            continue;
        }
        if typ == 1 {
            if unit.ends_with('f') {
                value = (value - 32.) / 1.8;
            } else if !unit.ends_with('c') {
                continue;
            }
            if !(-40.0..=160.).contains(&value) {
                continue;
            }
        } else if unit != "w" || !(0.0..=3000.).contains(&value) {
            continue;
        }
        let (i, score) = match (typ, label.as_str()) {
            (1, "cpu (tctl/tdie)" | "cpu package") => (0, 4),
            (1, "cpu die (average)" | "cpu (tdie)" | "cpu core" | "cpu temperature") => (0, 3),
            (1, "cpu") => (0, 1),
            (1, "gpu temperature" | "gpu core temperature") => (1, 4),
            (1, "gpu") => (1, 2),
            (5, "cpu package power" | "cpu package power (smu)" | "cpu ppt") => (2, 4),
            (5, "cpu power") => (2, 3),
            (5, "gpu total board power" | "gpu board power" | "gpu power") => (3, 4),
            (5, "gpu asic power" | "gpu chip power") => (3, 3),
            _ => continue,
        };
        if score > measure[i].0 || score == measure[i].0 && measure[i].1.is_none_or(|prev| prev < value) {
            measure[i] = (score, Some(value));
        }
    }
    Some(Sensors { cpu_c: measure[0].1, gpu_c: measure[1].1, cpu_w: measure[2].1, gpu_w: measure[3].1 })
}

struct Mapping(HANDLE);
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
impl Mapping {
    fn copy(&self, n: usize) -> Option<Vec<u8>> {
        let mut dst = vec![0u8; n];
        unsafe {
            // The requested byte count must fit the section. Parse only our private copy.
            let view = MapViewOfFile(self.0, FILE_MAP_READ, 0, 0, n);
            if view.Value.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(view.Value.cast::<u8>(), dst.as_mut_ptr(), n);
            let _ = UnmapViewOfFile(view);
        }
        Some(dst)
    }
}
fn shared() -> Option<Sensors> {
    let map = Mapping(unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, w!(r"Global\HWiNFO_SENS_SM2")) }.ok()?);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let header = map.copy(HEADER)?;
    let (_, _, end) = table(&header, now)?;
    let data = map.copy(end)?;
    if data.get(..HEADER)? != header || map.copy(HEADER)? != header {
        return None;
    }
    readings(&data, now)
}

pub(super) fn complete(s: &mut Sensors) {
    if [s.cpu_c, s.gpu_c, s.cpu_w, s.gpu_w].contains(&None) {
        if let Some(v) = shared() {
            s.cpu_c = s.cpu_c.or(v.cpu_c);
            s.gpu_c = s.gpu_c.or(v.gpu_c);
            s.cpu_w = s.cpu_w.or(v.cpu_w);
            s.gpu_w = s.gpu_w.or(v.gpu_w);
        }
    }
    if s.gpu_c.is_none() {
        s.gpu_c = graphics_temp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_sensor_offsets_and_skips_stale_or_unrelated_channels() {
        let mut mem = vec![0u8; 56 + 4 * 344];
        mem[..4].copy_from_slice(b"HWiS");
        for (at, v) in [(4, 1u32), (12, 123), (32, 56), (36, 344), (40, 4)] {
            mem[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, (kind, label, units, val)) in
            [(1, "CPU (Tctl/Tdie)", "C", 51.5f64), (5, "GPU Total Board Power", "W", 165.), (1, "GPU Memory Junction", "C", 90.), (1, "GPU Temperature", "F", 104.)].into_iter().enumerate()
        {
            let p = 56 + 344 * i;
            mem[p] = kind;
            mem[p + 12..p + 12 + label.len()].copy_from_slice(label.as_bytes());
            mem[p + 268] = units.as_bytes()[0];
            mem[p + 284..p + 292].copy_from_slice(&val.to_le_bytes());
        }
        let v = readings(&mem, 125).unwrap();
        assert_eq!((v.cpu_c, v.gpu_c, v.cpu_w, v.gpu_w), (Some(51.5), Some(40.), None, Some(165.)));
        assert!(readings(&mem, 200).is_none());
        assert!(readings(&mem[..400], 123).is_none());
        let mut aligned = mem.clone();
        aligned.copy_within(12..44, 16);
        aligned[..4].copy_from_slice(b"SiWH");
        assert_eq!(readings(&aligned, 125).unwrap().cpu_c, Some(51.5));
        aligned[..4].copy_from_slice(b"DEAD");
        assert!(readings(&aligned, 125).is_none());
        mem[40..44].fill(255);
        assert!(readings(&mem, 123).is_none());
    }
    #[test]
    #[ignore = "read sensors on a Windows PC"]
    fn inspect_physical_sensors() {
        let mut sensors = Sensors::default();
        complete(&mut sensors);
        println!("Sensor values {sensors:?}");
    }
}
