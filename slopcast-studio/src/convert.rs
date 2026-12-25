//! Long songs to WAV, with Windows' own decoder (Media Foundation), a
//! piece at a time from file to file.
//!
//! The window decodes songs itself, but it holds the whole song while it
//! does: an hour takes gigabytes, and on a PC without them the window goes
//! black (report SC-JNMS). Here an hour takes no more memory than a minute.
//!
//! Media Foundation is loaded when it is first used: Windows' N editions
//! come without it, and Studio has to start there too.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use windows::Win32::Media::MediaFoundation as mf;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR, PCWSTR, s, w};

/// The rate songs are saved at (`RATE` in ui/media.js).
const RATE: u32 = 44_100;
/// Bytes per frame: 16-bit stereo.
const FRAME: u32 = 4;
/// The longest song: a WAV file's sizes are 32-bit (4 GB is 6.7 hours).
const MOST: u64 = 6 * 3600 * (RATE * FRAME) as u64;

/// A function as `GetProcAddress` gives it.
type Proc = unsafe extern "system" fn() -> isize;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;
type MediaType = unsafe extern "system" fn(*mut *mut core::ffi::c_void) -> HRESULT;
type Reader = unsafe extern "system" fn(PCWSTR, *mut core::ffi::c_void, *mut *mut core::ffi::c_void) -> HRESULT;

/// The functions that make the decoder; the rest are methods.
struct Api {
    startup: Startup,
    shutdown: Shutdown,
    media_type: MediaType,
    reader: Reader,
}

impl Api {
    fn load() -> Option<Api> {
        let get = |dll: PCWSTR, name: PCSTR| {
            // SAFETY: loads a Windows DLL from System32, and looks a name up in it.
            unsafe { GetProcAddress(LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, name) }
        };
        // SAFETY: each function as mfapi.h and mfreadwrite.h declare it.
        unsafe {
            Some(Api {
                startup: std::mem::transmute::<Proc, Startup>(get(w!("mfplat.dll"), s!("MFStartup"))?),
                shutdown: std::mem::transmute::<Proc, Shutdown>(get(w!("mfplat.dll"), s!("MFShutdown"))?),
                media_type: std::mem::transmute::<Proc, MediaType>(get(w!("mfplat.dll"), s!("MFCreateMediaType"))?),
                reader: std::mem::transmute::<Proc, Reader>(get(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromURL"))?),
            })
        }
    }
}

/// Why Windows could not, for the player.
fn said(e: windows::core::Error) -> String {
    if e.code() == mf::MF_E_UNSUPPORTED_BYTESTREAM_TYPE {
        return "Windows cannot convert this kind of file".into();
    }
    format!("Windows cannot convert it ({})", e.message().trim_end_matches('.'))
}

/// Writes the song in `from` to `to` as a 16-bit stereo WAV at [`RATE`].
/// Returns its length in seconds. A failure leaves no `to`.
pub fn to_wav(from: &Path, to: &Path) -> Result<f64, String> {
    // A thread of its own: COM is set up for the whole thread.
    let done = std::thread::scope(|s| s.spawn(|| on_this_thread(from, to)).join()).unwrap_or_else(|_| Err("the conversion stopped".into()));
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}

fn on_this_thread(from: &Path, to: &Path) -> Result<f64, String> {
    let api = Api::load().ok_or("this Windows has no media decoder (the Media Feature Pack adds it)")?;
    // SAFETY: COM and Media Foundation, started and stopped on this thread;
    // everything made from them is dropped inside `decode`.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(said)?;
        let started = (api.startup)(mf::MF_VERSION, mf::MFSTARTUP_LITE).ok().map_err(said);
        let done = match started {
            Ok(()) => {
                let done = decode(&api, from, to);
                let _ = (api.shutdown)();
                done
            }
            Err(e) => Err(e),
        };
        CoUninitialize();
        done
    }
}

fn decode(api: &Api, from: &Path, to: &Path) -> Result<f64, String> {
    const AUDIO: u32 = mf::MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let io = |e: std::io::Error| format!("the song cannot be written: {e}");
    // SAFETY: Media Foundation's calls as documented; every pointer handed
    // out is to a local that outlives the call.
    let reader = unsafe {
        let mut p = std::ptr::null_mut();
        (api.reader)(PCWSTR(HSTRING::from(from).as_ptr()), std::ptr::null_mut(), &mut p).ok().map_err(said)?;
        let reader = mf::IMFSourceReader::from_raw(p);
        let mut p = std::ptr::null_mut();
        (api.media_type)(&mut p).ok().map_err(said)?;
        let want = mf::IMFMediaType::from_raw(p);
        want.SetGUID(&mf::MF_MT_MAJOR_TYPE, &mf::MFMediaType_Audio).map_err(said)?;
        want.SetGUID(&mf::MF_MT_SUBTYPE, &mf::MFAudioFormat_PCM).map_err(said)?;
        for (key, value) in [
            (&mf::MF_MT_AUDIO_NUM_CHANNELS, 2),
            (&mf::MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE),
            (&mf::MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
            (&mf::MF_MT_AUDIO_BLOCK_ALIGNMENT, FRAME),
            (&mf::MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * FRAME),
        ] {
            want.SetUINT32(key, value).map_err(said)?;
        }
        // Cover pictures are streams too: only the sound is read.
        reader.SetStreamSelection(mf::MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(said)?;
        reader.SetStreamSelection(AUDIO, true).map_err(said)?;
        reader.SetCurrentMediaType(AUDIO, None, &want).map_err(said)?;
        reader
    };
    let mut out = BufWriter::with_capacity(1 << 20, File::create(to).map_err(io)?);
    out.write_all(&header(0)).map_err(io)?;
    let mut data = 0u64;
    loop {
        let (mut flags, mut sample) = (0u32, None);
        // SAFETY: as above.
        unsafe { reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample)) }.map_err(said)?;
        if flags & mf::MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err("Windows cannot convert all of it: the file is damaged".into());
        }
        if let Some(sample) = sample {
            // SAFETY: the buffer's bytes are read only while it is locked.
            unsafe {
                let buffer = sample.ConvertToContiguousBuffer().map_err(said)?;
                let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut at, None, Some(&mut len)).map_err(said)?;
                let written = if len == 0 { Ok(()) } else { out.write_all(std::slice::from_raw_parts(at, len as usize)) };
                let _ = buffer.Unlock();
                written.map_err(io)?;
                data += u64::from(len);
            }
            if data > MOST {
                return Err(format!("it is longer than {} hours: split it into shorter songs", MOST / 3600 / u64::from(RATE * FRAME)));
            }
        }
        if flags & mf::MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    if data == 0 {
        return Err("there is no sound in it".into());
    }
    out.seek(SeekFrom::Start(0)).map_err(io)?;
    out.write_all(&header(data as u32)).map_err(io)?;
    out.flush().map_err(io)?;
    Ok(data as f64 / f64::from(RATE * FRAME))
}

/// The WAV header before `data` bytes of samples.
fn header(data: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let mut at = 0;
    for part in [
        &b"RIFF"[..],
        &(36 + data).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &2u16.to_le_bytes(),
        &RATE.to_le_bytes(),
        &(RATE * FRAME).to_le_bytes(),
        &(FRAME as u16).to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &data.to_le_bytes(),
    ] {
        h[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_at_another_rate_comes_out_as_studio_saves_them() {
        let dir = std::env::temp_dir().join(format!("slopcast-convert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Three seconds of a 440 Hz sine at half scale, 48 kHz mono.
        let data: Vec<u8> = (0..144_000).flat_map(|i| ((0.5 * (std::f64::consts::TAU * 440.0 * f64::from(i) / 48_000.0).sin() * 32767.0) as i16).to_le_bytes()).collect();
        let (from, to) = (dir.join("source.wav"), dir.join("001.wav"));
        std::fs::write(&from, radiopack::wav::make(1, 1, 48_000, 16, &data)).unwrap();
        let seconds = to_wav(&from, &to).unwrap();
        assert!((seconds - 3.0).abs() < 0.05, "{seconds}");
        let mut r = radiopack::wav::Reader::open(&to).unwrap();
        let h = *r.header();
        assert_eq!((h.channels, h.rate, h.bits, h.float, h.data_offset), (2, RATE, 16, false, 44));
        assert!((h.seconds() - seconds).abs() < 1e-6);
        let mut frames = Vec::new();
        r.read(h.frames() as usize, &mut frames).unwrap();
        // The same tone (440 rises a second), as loud, on both sides.
        let mid = &frames[RATE as usize..2 * RATE as usize];
        let rises = mid.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
        assert!((439..=441).contains(&rises), "{rises}");
        let peak = mid.iter().fold(0f32, |m, f| m.max(f[0].abs()));
        assert!((peak - 0.5).abs() < 0.02, "{peak}");
        assert!(mid.iter().all(|f| (f[0] - f[1]).abs() < 0.001));
        // What is not a song is refused, and leaves nothing behind.
        std::fs::remove_file(&to).unwrap();
        std::fs::write(&from, b"not a song at all").unwrap();
        assert!(to_wav(&from, &to).is_err());
        assert!(!to.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
