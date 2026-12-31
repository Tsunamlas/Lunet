//! Input for TinyASR. The system does device conversion and media decoding.
//! Only 16 kHz mono PCM is handed to the recognizer.
use super::*;
use windows::Win32::Media::{Audio::*, MediaFoundation::*};

fn pcm16(bytes: &[u8], output: &mut Vec<f32>) {
    output.extend(bytes.as_chunks::<2>().0.iter().map(|v| (i16::from_le_bytes(*v) as f32) / 32768.));
}

pub(super) fn record(flag: &AtomicU8, post: &Post<Event>, tx:std::sync::mpsc::Sender<Vec<f32>>) -> Outcome<()> {
    check(flag)?;
    let result = capture(flag, post,tx);
    check(flag)?;
    result.map_err(|_| Issue::Microphone)
}

fn capture(flag: &AtomicU8, post: &Post<Event>, tx:std::sync::mpsc::Sender<Vec<f32>>) -> windows::core::Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eCapture, eMultimedia)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 2_000_000, 0, &format, None)?;
        let reader: IAudioCaptureClient = client.GetService()?;
        let mut out = Vec::with_capacity(RATE/5);
        if flag.load(Relaxed) != RUN {
            return Ok(());
        }
        client.Start()?;
        let start = Instant::now();
        let mut last = start;
        let mut sent = 0;
        let limit = MAX_RECORD_SECS as usize * RATE;
        post(Event::Recording(0, 0));
        while flag.load(Relaxed) == RUN && sent + out.len() < limit && start.elapsed().as_secs() < MAX_RECORD_SECS as u64 {
            thread::sleep(Duration::from_millis(16));
            while flag.load(Relaxed) == RUN && sent + out.len() < limit && reader.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                reader.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = (frames as usize).min(limit - sent - out.len());
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    out.resize(out.len() + n, 0.);
                } else {
                    // WASAPI owns exactly 'frames' mono samples until ReleaseBuffer.
                    pcm16(std::slice::from_raw_parts(data, n * 2), &mut out);
                }
                reader.ReleaseBuffer(frames)?;
                if frames == 0 {
                    break;
                }
            }
            if last.elapsed() >= Duration::from_millis(125) {
                let peak = out.iter().fold(0f32, |peak, s| peak.max(s.abs()));
                post(Event::Recording(start.elapsed().as_secs() as u32, (100. * peak.sqrt()).round() as u8));
                sent+=out.len(); if tx.send(std::mem::take(&mut out)).is_err(){break;}
                last = Instant::now();
            }
        }
        client.Stop()?; let _=tx.send(out);
        Ok(())
    }
}

// Keep a reference to the same system modules as the delay loader. Run once,
// on the worker, before calling any of their functions.
fn media_available() -> bool {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READY.get_or_init(|| unsafe {
        let Ok(plat) = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return false };
        let Ok(rw) = LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return false };
        [s!("MFStartup"), s!("MFShutdown"), s!("MFCreateMediaType"), s!("MFCreateFile")].into_iter().all(|name| GetProcAddress(plat, name).is_some())
            && GetProcAddress(rw, s!("MFCreateSourceReaderFromByteStream")).is_some()
    })
}

struct Foundation;
impl Drop for Foundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

pub(super) fn file(path: &Path, mut accept: impl FnMut(&[f32]) -> Outcome<()>) -> Outcome<()> {
    if !path.is_absolute() || !path.is_file() || !media_available() {
        return Err(Issue::Format);
    }
    let name = windows::core::HSTRING::from(path.as_os_str());
    // A local read-only byte stream rather than an arbitrary URL or playlist.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE).map_err(|_| Issue::Format)?;
        let _shutdown = Foundation;
        let bytes = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &name).map_err(|_| Issue::Format)?;
        let reader = MFCreateSourceReaderFromByteStream(&bytes, None).map_err(|_| Issue::Format)?;
        let idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(|_| Issue::Format)?;
        reader.SetStreamSelection(idx, true).map_err(|_| Issue::Format)?;
        let target = MFCreateMediaType().map_err(|_| Issue::Format)?;
        target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|_| Issue::Format)?;
        target.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(|_| Issue::Format)?;
        for (key, v) in [
            (MF_MT_AUDIO_NUM_CHANNELS, 1),
            (MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32),
            (MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
            (MF_MT_AUDIO_BLOCK_ALIGNMENT, 2),
            (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 2 * RATE as u32),
        ] {
            target.SetUINT32(&key, v).map_err(|_| Issue::Format)?;
        }
        reader.SetCurrentMediaType(idx, None, &target).map_err(|_| Issue::Format)?;
        let validate = || -> windows::core::Result<bool> {
            let mt = reader.GetCurrentMediaType(idx)?;
            Ok(mt.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_PCM
                && mt.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)? == 16
                && mt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? == RATE as u32
                && mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? == 1)
        };
        if !validate().unwrap_or(false) {
            return Err(Issue::Format);
        }
        let mut audio = Vec::with_capacity(RATE);
        let mut empty = 0;
        loop {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(idx, 0, None, Some(&mut flags), None, Some(&mut sample)).map_err(|_| Issue::Format)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 || (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 && !validate().unwrap_or(false)) {
                return Err(Issue::Format);
            }
            if let Some(s) = sample {
                let buffer = s.ConvertToContiguousBuffer().map_err(|_| Issue::Format)?;
                let (mut src, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut src, None, Some(&mut len)).map_err(|_| Issue::Format)?;
                let good = !src.is_null() && len as usize <= RATE * 2 * 60 && len % 2 == 0;
                if good {
                    pcm16(std::slice::from_raw_parts(src, len as usize), &mut audio);
                }
                buffer.Unlock().map_err(|_| Issue::Format)?;
                if !good {
                    return Err(Issue::Format);
                }
                if len > 0 {
                    empty = 0;
                }
            }
            empty += 1;
            if empty > 1024 {
                return Err(Issue::Format);
            }
            let eof = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            if (audio.len() >= RATE || eof) && !audio.is_empty() {
                for chunk in audio.chunks(RATE) {
                    accept(chunk)?;
                }
                audio.clear();
            }
            if eof {
                break;
            }
        }
    }
    Ok(())
}

#[test]
fn signed_pcm_is_normalized_without_alignment_assumptions() {
    let mut out = Vec::new();
    pcm16(&[0, 0, 0x80, 0, 0, 0, 0x40, 0xff, 0x7f][1..], &mut out);
    assert_eq!(out, [-1., 0., 0.5, 32767. / 32768.]);
}
