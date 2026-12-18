//! Our stations' audio through the game's own audio engine
//! (RADIO-FEATURES.md "In-engine audio path", hook D; runs 26-28).
//!
//! The game decodes a station's current song with one stereo Opus decoder
//! per track, 20 ms (960 frames, 48 kHz, interleaved float) per call, then
//! mixes it itself: volume sliders, ducking, muffling, the car radio in
//! the world. This replaces what our stations' decoders produce, right
//! after decoding, so the game mixes our audio as its own:
//!
//! * on the script tick ([`tick`], every [`WALK_EVERY_MS`]): for each of our
//!   stations, station object +0x20 (current track) -> +0x340 sound handle
//!   -> sound -> its child sounds -> channel sounds -> pcm source id ->
//!   pcm source -> its decoder (+0x60); every step checked against its
//!   class. The current track's decoders are published to [`FEED`], the
//!   next track's (+0x28) and the current track's second sound (+0x348) to
//!   [`MUTE`];
//! * in the decoder's output step ([`OPUS_OUTPUT`], hook D): a fed decoder
//!   of the station being fed gets our next 20 ms from [`RING`], a muted
//!   one (or a fed one of another of our stations) gets silence, then the
//!   step goes on as the game's. Only atomics and the decoder's own output
//!   buffer; an empty ring gives silence, never the hidden station's song;
//! * a feeder thread ([`feeder`]) decodes the station's songs (WAV, any
//!   rate, to 48 kHz stereo, with the station's volume and each song's
//!   gain, brought to the game's stations' loudness and limited:
//!   radiolevel.rs) about two seconds ahead into the ring. Tuning in starts at the
//!   live broadcast's position (`radioplay::live_position`); from then on
//!   the songs play on back to back, across the game's own track changes;
//!   the next song is read on its own thread 20 s before the current one
//!   ends. A walk that briefly finds no decoder of ours (the game swapping
//!   the station's sounds) keeps the station for 1.5 s, so the feeder does
//!   not drop its buffer and tune in again (a short cut, then the song).
//!   With `SLOPCAST_ENGINE_TONE=1` a test tone is written instead
//!   (440 Hz, then 660 Hz each other second; runs 26-27).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::addr::Addr;

/// The Opus decoder's output step, `output(decoder)`: reads the decoded
/// floats of the decoder's stream into its ring. Its first bytes (`push
/// rbp; push rsi; push rdi; mov rbp,rsp`).
pub(crate) const OPUS_OUTPUT: Addr = Addr(0x4e6_4b10);
const OPUS_OUTPUT_ENTRY: [u8; 6] = [0x55, 0x56, 0x57, 0x48, 0x89, 0xe5];
/// The decoder's stream table (entries of 12 bytes from +0x330: +4 output
/// bytes, +8 buffer slot) and the decode memory's pointer (buffers at
/// +0x14000, 0x1e00 each).
pub(crate) const DECODE_TABLE: Addr = Addr(0x9ae_8960);
pub(crate) const DECODE_MEMORY: Addr = Addr(0x9ae_98a8);
/// The pcm sources (wave players): pointer, u32 count, u32 stride.
pub(crate) const PCM_SOURCES: Addr = Addr(0x9af_29f8);
pub(crate) const PCM_SOURCE_COUNT: Addr = Addr(0x9af_2a00);
pub(crate) const PCM_SOURCE_STRIDE: Addr = Addr(0x9af_2a04);
/// The sound pool's pointer and its sounds' stride.
pub(crate) const SOUND_POOL: Addr = Addr(0xab7_3aa0);
pub(crate) const SOUND_STRIDE: Addr = Addr(0xab7_3a88);
/// The classes along the chain.
pub(crate) const VT_RADIO_TRACK: Addr = Addr(0x61d_a120);
pub(crate) const VT_RADIO_SOUND: Addr = Addr(0x65f_9580);
pub(crate) const VT_STREAM_SOUND: Addr = Addr(0x65f_9010);
pub(crate) const VT_CHANNEL_SOUND: Addr = Addr(0x65f_7e20);
pub(crate) const VT_WAVE_PLAYER: Addr = Addr(0x65f_4e20);
pub(crate) const VT_OPUS_DECODER: Addr = Addr(0x65f_4730);

/// Every address the engine audio needs, by name (radio.rs checks them).
pub(crate) const ADDRESSES: [(&str, Addr); 14] = [
    ("the Opus output step", OPUS_OUTPUT),
    ("the decode table", DECODE_TABLE),
    ("the decode memory", DECODE_MEMORY),
    ("the pcm sources", PCM_SOURCES),
    ("the pcm source count", PCM_SOURCE_COUNT),
    ("the pcm source stride", PCM_SOURCE_STRIDE),
    ("the sound pool", SOUND_POOL),
    ("the sound stride", SOUND_STRIDE),
    ("the radio track class", VT_RADIO_TRACK),
    ("the radio sound class", VT_RADIO_SOUND),
    ("the stream sound class", VT_STREAM_SOUND),
    ("the channel sound class", VT_CHANNEL_SOUND),
    ("the wave player class", VT_WAVE_PLAYER),
    ("the Opus decoder class", VT_OPUS_DECODER),
];

const WALK_EVERY_MS: u64 = 50;
const SLOTS: usize = 16;
/// Decoders to feed with our audio, and to silence.
static FEED: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static MUTE: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
/// The station (index into `radio::stations()` + 1) each fed decoder plays.
static FEED_STATION: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
/// The station the feeder streams (+ 1; 0: none): the first fed decoder's.
static WANT: AtomicUsize = AtomicUsize::new(0);
/// Frames written per feed slot (the tone's phase).
static FED_FRAMES: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
/// The song being heard: (station + 1) << 32 | its index in the station's
/// tracks; 0: none. The feeder notes where in the ring a song starts
/// ([`PENDING_AT`], in samples, and [`PENDING`]); the hook moves it here
/// when it reads past that point, so the menu's song text changes when the
/// listener hears the change, not when the feeder (two seconds ahead)
/// reaches it, and a pause holds it as it holds the audio.
static PLAYING: AtomicU64 = AtomicU64::new(0);
static PENDING: AtomicU64 = AtomicU64::new(0);
static PENDING_AT: AtomicUsize = AtomicUsize::new(usize::MAX);

/// The song being heard on `station` (index into its tracks), if it is the
/// station the engine plays.
pub(crate) fn playing(station: usize) -> Option<usize> {
    let v = PLAYING.load(Ordering::Relaxed);
    (v != 0 && (v >> 32) as usize == station + 1).then_some((v & 0xffff_ffff) as usize)
}

/// The feeder: `track` of `station` starts at ring sample `at`.
fn starts_at(station: usize, track: usize, at: usize) {
    PENDING.store(((station as u64 + 1) << 32) | track as u64, Ordering::Relaxed);
    PENDING_AT.store(at, Ordering::Release);
}

/// Packets that found the ring empty (silence written instead).
static STARVED: AtomicU64 = AtomicU64::new(0);

/// The game's output rate and the frames per decoder call.
const RATE: u32 = 48_000;
/// The ring: interleaved stereo f32 (as bits), two seconds.
const RING_SAMPLES: usize = RATE as usize * 2 * 2;

/// One producer (the feeder), one consumer (the hook, on the game's audio
/// thread): `head` and `tail` count samples written and read; `epoch`
/// changes when the feeder starts another station, and the consumer then
/// drops what is left.
struct Ring {
    buf: Box<[std::sync::atomic::AtomicU32]>,
    head: AtomicUsize,
    tail: AtomicUsize,
    epoch: AtomicU64,
}

static RING: OnceLock<Ring> = OnceLock::new();

fn ring() -> &'static Ring {
    RING.get_or_init(|| Ring {
        buf: (0..RING_SAMPLES).map(|_| std::sync::atomic::AtomicU32::new(0)).collect(),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        epoch: AtomicU64::new(0),
    })
}

fn tone() -> bool {
    std::env::var("SLOPCAST_ENGINE_TONE").as_deref() == Ok("1")
}
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static IMAGE: AtomicUsize = AtomicUsize::new(0);
/// Counters for the log: calls fed, muted, passed; walks that failed.
static FED: AtomicU64 = AtomicU64::new(0);
static MUTED: AtomicU64 = AtomicU64::new(0);
static PASSED: AtomicU64 = AtomicU64::new(0);
static WALK_FAILS: AtomicU64 = AtomicU64::new(0);

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    (at != 0 && crate::radiotable::read_into(at, &mut b)).then_some(b)
}

fn u64_at(at: usize) -> Option<u64> {
    read::<8>(at).map(u64::from_le_bytes)
}

fn u32_at(at: usize) -> Option<u32> {
    read::<4>(at).map(u32::from_le_bytes)
}

fn u16_at(at: usize) -> Option<u16> {
    read::<2>(at).map(u16::from_le_bytes)
}

/// Whether the object at `at` is of the class at `class`.
fn is(image: usize, at: usize, class: Addr) -> bool {
    let c = image + class;
    c != 0 && u64_at(at) == Some(c as u64)
}

/// The sound a handle names (`t+0x4da31b0`'s resolution), and its bucket's
/// sound array and stride, for its children.
fn sound(image: usize, handle: u64) -> Option<(usize, usize, usize)> {
    let pool = u64_at(image + SOUND_POOL)? as usize;
    let stride = u32_at(image + SOUND_STRIDE)? as usize;
    if pool == 0 || stride == 0 || handle == 0 {
        return None;
    }
    let generation = handle as u32;
    let idx = ((handle >> 32) & 0x7ff) as usize;
    let b = ((handle >> 48) & 0xff) as usize;
    let bucket = pool + (b & 0xf) * 0x8ad0;
    let gens = bucket + if b & 0x10 != 0 { 0x7608 } else { 0x6208 };
    if u32_at(gens + idx * 4)? != generation {
        return None;
    }
    let array = u64_at(bucket + 0x8ab8)? as usize;
    (array != 0).then_some((array + idx * stride, array, stride))
}

/// The child indices of a sound (u16s from +0xb4, 0xffff ends).
fn children(sound: usize) -> Vec<usize> {
    (0..8).map_while(|i| u16_at(sound + 0xb4 + i * 2).filter(|&c| c != 0xffff)).map(usize::from).collect()
}

/// The decoders a radio sound plays through.
fn decoders(image: usize, handle: u64, out: &mut Vec<usize>) -> bool {
    let Some((sound, array, stride)) = sound(image, handle) else { return false };
    if !is(image, sound, VT_RADIO_SOUND) {
        return false;
    }
    let sources = u64_at(image + PCM_SOURCES).unwrap_or(0) as usize;
    let count = u32_at(image + PCM_SOURCE_COUNT).unwrap_or(0) as usize;
    let source_stride = u32_at(image + PCM_SOURCE_STRIDE).unwrap_or(0) as usize;
    if sources == 0 || source_stride == 0 {
        return false;
    }
    let mut found = false;
    for child in children(sound) {
        let stream = array + child * stride;
        if !is(image, stream, VT_STREAM_SOUND) {
            continue;
        }
        for ch in children(stream) {
            let channel = array + ch * stride;
            if !is(image, channel, VT_CHANNEL_SOUND) {
                continue;
            }
            let Some(id) = u16_at(channel + 0x21c).map(usize::from) else { continue };
            if id >= count {
                continue;
            }
            let source = sources + id * source_stride;
            if !is(image, source, VT_WAVE_PLAYER) {
                continue;
            }
            let decoder = u64_at(source + 0x60).unwrap_or(0) as usize;
            if decoder != 0 && is(image, decoder, VT_OPUS_DECODER) && !out.contains(&decoder) {
                out.push(decoder);
                found = true;
            }
        }
    }
    found
}

/// Our stations' objects, with the station's index in `radio::stations()`.
fn station_objects(image: usize) -> Vec<(usize, usize)> {
    let ours: Vec<u32> = crate::radio::stations().iter().map(|s| s.object).collect();
    let Some(owner) = u64_at(image + crate::radioslot::OWNER_GLOBAL).map(|o| o as usize) else { return Vec::new() };
    let n = u32_at(owner + 0x840).unwrap_or(0).min(256) as usize;
    (0..n)
        .filter_map(|i| {
            let object = u64_at(owner + 0x40 + i * 8)? as usize;
            let record = u64_at(object + 0x360)? as usize;
            let id = u32_at(record + 8)?;
            ours.iter().position(|&o| o == id).map(|s| (object, s))
        })
        .collect()
}

/// For the level meter: every station's current track's decoders (the
/// game's and ours), each with its station's id; every fifth walk.
fn meter_walk(image: usize) {
    static WALKS: AtomicU64 = AtomicU64::new(0);
    if !WALKS.fetch_add(1, Ordering::Relaxed).is_multiple_of(5) {
        return;
    }
    let Some(owner) = u64_at(image + crate::radioslot::OWNER_GLOBAL).map(|o| o as usize) else { return };
    let n = u32_at(owner + 0x840).unwrap_or(0).min(256) as usize;
    let mut out = Vec::new();
    for i in 0..n {
        let Some(object) = u64_at(owner + 0x40 + i * 8).map(|o| o as usize) else { continue };
        let Some(id) = u64_at(object + 0x360).and_then(|r| u32_at(r as usize + 8)) else { continue };
        let Some(t) = u64_at(object + 0x20).map(|t| t as usize).filter(|&t| is(image, t, VT_RADIO_TRACK)) else { continue };
        let mut found = Vec::new();
        for off in [0x340, 0x348] {
            if let Some(h) = u64_at(t + off) {
                decoders(image, h, &mut found);
            }
        }
        out.extend(found.into_iter().enumerate().map(|(k, d)| (d, id, k == 0)));
    }
    crate::radiometer::publish(&out);
}

fn publish(slots: &[AtomicUsize; SLOTS], list: &[usize]) {
    for (i, s) in slots.iter().enumerate() {
        let v = list.get(i).copied().unwrap_or(0);
        if s.load(Ordering::Relaxed) != v {
            s.store(v, Ordering::Relaxed);
            if std::ptr::eq(slots, &FEED) {
                FED_FRAMES[i].store(0, Ordering::Relaxed);
            }
        }
    }
}

/// On the mod's script tick: finds our stations' decoders.
pub fn tick(image: usize) {
    if IMAGE.load(Ordering::Relaxed) == 0 {
        return;
    }
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    if now < NEXT.load(Ordering::Relaxed) {
        return;
    }
    NEXT.store(now + WALK_EVERY_MS, Ordering::Relaxed);
    if crate::radiometer::on() {
        meter_walk(image);
    }
    let (mut feed, mut mute, mut stations) = (Vec::new(), Vec::new(), Vec::new());
    for (object, station) in station_objects(image) {
        let track = |off: usize| u64_at(object + off).map(|t| t as usize).filter(|&t| is(image, t, VT_RADIO_TRACK));
        if let Some(t) = track(0x20) {
            if let Some(h) = u64_at(t + 0x340) {
                let before = feed.len();
                decoders(image, h, &mut feed);
                stations.extend(std::iter::repeat_n(station + 1, feed.len() - before));
            }
            if let Some(h) = u64_at(t + 0x348) {
                decoders(image, h, &mut mute);
            }
        }
        if let Some(t) = track(0x28) {
            for off in [0x340, 0x348] {
                if let Some(h) = u64_at(t + off) {
                    decoders(image, h, &mut mute);
                }
            }
        }
    }
    mute.retain(|d| !feed.contains(d));
    if feed.len() > SLOTS || mute.len() > SLOTS {
        WALK_FAILS.fetch_add(1, Ordering::Relaxed);
    }
    // Station first, so a decoder is never fed another station's audio.
    for (i, s) in FEED_STATION.iter().enumerate() {
        s.store(stations.get(i).copied().unwrap_or(0), Ordering::Relaxed);
    }
    publish(&FEED, &feed);
    publish(&MUTE, &mute);
    // The walk can come up empty for a moment while the game swaps the
    // station's sounds (its own track change under ours): keep the station
    // streamed through that, so the feeder keeps its buffer and position
    // instead of tuning in again (a cut of up to a second, then the song
    // goes on). Another of our stations is taken at once.
    static SEEN_AT: AtomicU64 = AtomicU64::new(0);
    static LOST_AT: AtomicU64 = AtomicU64::new(0);
    let found = stations.first().copied().unwrap_or(0);
    let current = WANT.load(Ordering::Relaxed);
    if found != 0 {
        let lost = LOST_AT.swap(0, Ordering::Relaxed);
        if lost != 0 && found == current {
            tracing::info!("radio engine: our station's decoder was gone for {} ms; kept playing", now.saturating_sub(lost));
        }
        SEEN_AT.store(now, Ordering::Relaxed);
        WANT.store(found, Ordering::Relaxed);
    } else if current != 0 {
        if LOST_AT.load(Ordering::Relaxed) == 0 {
            LOST_AT.store(now, Ordering::Relaxed);
        }
        if now.saturating_sub(SEEN_AT.load(Ordering::Relaxed)) >= KEEP_STATION_MS {
            LOST_AT.store(0, Ordering::Relaxed);
            WANT.store(0, Ordering::Relaxed);
        }
    }
}

/// How long the station stays streamed after its decoder was last found.
const KEEP_STATION_MS: u64 = 1500;

/// In place of the decoder's output step.
extern "C" fn opus_output(decoder: usize) -> usize {
    let feed = FEED.iter().position(|s| decoder != 0 && s.load(Ordering::Relaxed) == decoder);
    let mute = feed.is_none() && MUTE.iter().any(|s| decoder != 0 && s.load(Ordering::Relaxed) == decoder);
    if feed.is_some() || mute {
        write(decoder, feed);
    } else {
        PASSED.fetch_add(1, Ordering::Relaxed);
    }
    // The level meter: what the game is about to read, ours included.
    if crate::radiometer::on()
        && let Some((dst, frames, ch)) = output_buffer(decoder)
    {
        // SAFETY: the decoder's output buffer for this step, as
        // `output_buffer` checked it.
        crate::radiometer::measure(decoder, unsafe { std::slice::from_raw_parts(dst, frames * ch) }, ch);
    }
    // SAFETY: the function as it was (the detour's trampoline).
    let original: extern "C" fn(usize) -> usize = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(decoder)
}

/// The decoder's output buffer for this step: (floats, frames, channels).
/// Only for a decoder the game is about to read out (in the hook).
fn output_buffer(decoder: usize) -> Option<(*mut f32, usize, usize)> {
    let image = IMAGE.load(Ordering::Relaxed);
    let table = image + DECODE_TABLE;
    let memory_at = image + DECODE_MEMORY;
    if table == 0 || memory_at == 0 || decoder == 0 {
        return None;
    }
    // SAFETY: the decoder the game is about to read out; its stream number,
    // the stream's table entry, and the decode memory are the game's, read
    // as the original reads them.
    unsafe {
        let s = std::ptr::read_unaligned((decoder + 0x5b58) as *const i32);
        if !(0..256).contains(&s) {
            return None;
        }
        let e = table + 0x330 + s as usize * 12;
        let bytes = std::ptr::read_unaligned((e + 4) as *const u32) as usize;
        let slot = std::ptr::read_unaligned((e + 8) as *const i32);
        let ch = usize::from(*((decoder + 0xe0) as *const u8));
        let memory = std::ptr::read_unaligned(memory_at as *const u64) as usize;
        if slot < 0 || bytes == 0 || bytes > 0x1e00 || !(1..=2).contains(&ch) || memory == 0 {
            return None;
        }
        Some(((memory + 0x14000 + slot as usize * 0x1e00) as *mut f32, bytes / (4 * ch), ch))
    }
}

/// Our 20 ms (or silence) into the decoder's output buffer.
fn write(decoder: usize, feed: Option<usize>) {
    let Some((dst, frames, ch)) = output_buffer(decoder) else { return };
    // SAFETY: the decoder's output buffer for this step (its class checked
    // when published), as `output_buffer` found it.
    unsafe {
        // A fed decoder of another of our stations than the one streamed.
        let feed = feed.filter(|&i| tone() || FEED_STATION[i].load(Ordering::Relaxed) == WANT.load(Ordering::Relaxed));
        match feed {
            Some(_) if !tone() => {
                let r = ring();
                // The feeder started another station: drop what is left.
                static SEEN: AtomicU64 = AtomicU64::new(0);
                let epoch = r.epoch.load(Ordering::Acquire);
                if SEEN.swap(epoch, Ordering::Relaxed) != epoch {
                    r.tail.store(r.head.load(Ordering::Acquire), Ordering::Release);
                }
                let tail = r.tail.load(Ordering::Relaxed);
                let have = r.head.load(Ordering::Acquire) - tail;
                let want = frames * 2;
                if have < want {
                    STARVED.fetch_add(1, Ordering::Relaxed);
                }
                for f in 0..frames {
                    let at = f * 2;
                    let (l, rt) = if at + 1 < have {
                        (f32::from_bits(r.buf[(tail + at) % RING_SAMPLES].load(Ordering::Relaxed)), f32::from_bits(r.buf[(tail + at + 1) % RING_SAMPLES].load(Ordering::Relaxed)))
                    } else {
                        (0.0, 0.0)
                    };
                    if ch == 2 {
                        *dst.add(f * 2) = l;
                        *dst.add(f * 2 + 1) = rt;
                    } else {
                        *dst.add(f) = (l + rt) * 0.5;
                    }
                }
                let read_to = tail + want.min(have);
                r.tail.store(read_to, Ordering::Release);
                // The listener now hears the song the feeder started there.
                if read_to >= PENDING_AT.load(Ordering::Acquire) {
                    PENDING_AT.store(usize::MAX, Ordering::Relaxed);
                    PLAYING.store(PENDING.load(Ordering::Relaxed), Ordering::Relaxed);
                }
                FED.fetch_add(1, Ordering::Relaxed);
            }
            Some(i) => {
                let start = FED_FRAMES[i].fetch_add(frames as u64, Ordering::Relaxed);
                for f in 0..frames {
                    let n = start + f as u64;
                    // 440 Hz, then 660 Hz each other second.
                    let hz = if (n / 48_000) % 2 == 0 { 440.0 } else { 660.0 };
                    let v = 0.2 * (std::f64::consts::TAU * hz * (n as f64) / 48_000.0).sin() as f32;
                    for c in 0..ch {
                        *dst.add(f * ch + c) = v;
                    }
                }
                FED.fetch_add(1, Ordering::Relaxed);
            }
            None => {
                std::ptr::write_bytes(dst, 0, frames * ch);
                MUTED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// A line with the counters, when they changed.
pub fn report() -> Option<String> {
    static LAST: std::sync::Mutex<[u64; 3]> = std::sync::Mutex::new([0; 3]);
    let now = [FED.load(Ordering::Relaxed), MUTED.load(Ordering::Relaxed), WALK_FAILS.load(Ordering::Relaxed)];
    let logos = crate::radiologohook::counters();
    let now = [now[0], now[1], now[2] + (logos.0 << 32) + (logos.3 << 48)];
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == now {
        return None;
    }
    *last = now;
    let feeding: Vec<String> = FEED.iter().map(|s| s.load(Ordering::Relaxed)).filter(|&d| d != 0).map(|d| format!("{d:#x}")).collect();
    let muting = MUTE.iter().filter(|s| s.load(Ordering::Relaxed) != 0).count();
    Some(format!(
        "radio engine: {} packets of ours ({} found the feed empty), {} silenced, {} of other sounds passed; feeding [{}], muting {muting}; {} walks too long; our logos asked {}, drawn {}, refused {}, requested as the template {}",
        now[0],
        STARVED.load(Ordering::Relaxed),
        now[1],
        PASSED.load(Ordering::Relaxed),
        feeding.join(" "),
        now[2] & 0xffff_ffff,
        logos.0,
        logos.1,
        logos.2,
        logos.3
    ))
}

/// Where the feeder is: the station, its playlist position, the song.
struct Feed {
    station: usize,
    /// Index into the station's playlist (`radioplay::playlist_of`).
    entry: usize,
    audio: crate::radioplay::Audio,
    /// In the song's own frames.
    at: f64,
    level: f32,
}

fn open(station: usize, entry: usize, at_seconds: f64) -> Option<Feed> {
    let list = crate::radioplay::playlist_of(station)?;
    let s = &crate::radio::stations()[station];
    let t = s.tracks.get(list.get(entry)?.0)?;
    let bytes = std::fs::read(&t.path).ok()?;
    let audio = match crate::radioplay::decode(&bytes) {
        Ok(a) if !a.frames.is_empty() => a,
        Ok(_) => return None,
        Err(e) => {
            tracing::warn!("radio engine: {}: {e}", t.path.display());
            return None;
        }
    };
    let at = at_seconds * f64::from(audio.rate);
    // Level: the song brought to about the game's stations' loudness
    // (radiolevel.rs; the limiter in the feeder keeps its peaks under the
    // ceiling), times the station's volume (0.8, the packs' default, is
    // the game's level) and the song's own gain. With the level stage off:
    // the volume times the song's gain, as before (run 28: songs at full
    // level were a bit louder than the game's stations; 0.8 sat between).
    let level = if crate::radiolevel::on() {
        let loudness = crate::radiolevel::loudness(&audio.frames, audio.rate);
        let gain = crate::radiolevel::song_gain(loudness);
        tracing::info!(
            "radio level: {:?}: {} LUFS, {:+.1} dB to {} LUFS",
            t.title,
            loudness.map_or_else(|| "silent".to_owned(), |l| format!("{l:.1}")),
            20.0 * gain.log10(),
            crate::radiolevel::TARGET_LUFS
        );
        gain * s.volume / crate::radiolevel::DEFAULT_VOLUME * t.gain
    } else {
        s.volume * t.gain
    };
    Some(Feed { station, entry, audio, at, level })
}

/// The station's live broadcast position now.
fn tune(station: usize) -> Option<Feed> {
    let list = crate::radioplay::playlist_of(station)?;
    let lengths: Vec<f64> = list.iter().map(|&(_, s)| s).collect();
    let (entry, seconds) = crate::radioplay::live_position(&lengths, crate::radioplay::clock_seconds());
    let f = open(station, entry, seconds)?;
    tracing::info!("radio engine: {:?}: tuned in to {} at {seconds:.0} s", crate::radio::stations()[station].name, crate::radio::stations()[station].tracks[list[entry].0].title);
    Some(f)
}

/// Seconds before a song's end when the next one is read.
const PRELOAD_SECONDS: f64 = 20.0;

/// The feeder thread: keeps the ring about two seconds ahead for the
/// station being fed.
fn feeder() {
    let r = ring();
    let mut streaming = 0usize;
    let mut feed: Option<Feed> = None;
    // The next song, read and decoded on its own thread before the current
    // one ends, so a song change never waits on the disk.
    let mut next: Option<(usize, std::thread::JoinHandle<Option<Feed>>)> = None;
    // Across songs, new for each station tuned in.
    let mut limiter = crate::radiolevel::Limiter::new();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let want = WANT.load(Ordering::Relaxed);
        if want != streaming {
            streaming = want;
            feed = None;
            next = None;
            limiter = crate::radiolevel::Limiter::new();
            r.epoch.fetch_add(1, Ordering::AcqRel);
            PENDING_AT.store(usize::MAX, Ordering::Relaxed);
            PLAYING.store(0, Ordering::Relaxed);
        }
        if streaming == 0 {
            continue;
        }
        if feed.is_none() {
            feed = tune(streaming - 1);
            if let Some(f) = &feed {
                let list = crate::radioplay::playlist_of(f.station).unwrap_or(&[]);
                starts_at(f.station, list.get(f.entry).map_or(0, |e| e.0), r.head.load(Ordering::Relaxed));
            }
            if feed.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(500));
                continue;
            }
        }
        let Some(f) = feed.as_mut() else { continue };
        let len = crate::radioplay::playlist_of(f.station).map_or(1, <[_]>::len).max(1);
        let following = (f.entry + 1) % len;
        let left = (f.audio.frames.len() as f64 - f.at) / f64::from(f.audio.rate.max(1));
        if next.is_none() && left < PRELOAD_SECONDS {
            let station = f.station;
            next = std::thread::Builder::new().name("slopcast radio next".into()).spawn(move || open(station, following, 0.0)).ok().map(|h| (following, h));
        }
        // Fill to about two seconds, 20 ms at a time.
        while r.head.load(Ordering::Relaxed) - r.tail.load(Ordering::Acquire) + 1920 <= RING_SAMPLES {
            if WANT.load(Ordering::Relaxed) != streaming {
                break;
            }
            let head = r.head.load(Ordering::Relaxed);
            for k in 0..960 {
                if f.at as usize + 1 >= f.audio.frames.len() {
                    // The next song of the playlist: the preloaded one,
                    // else read now.
                    let following = (f.entry + 1) % len;
                    let ready = match next.take() {
                        Some((entry, h)) if entry == following => h.join().ok().flatten(),
                        _ => None,
                    };
                    match ready.or_else(|| open(f.station, following, 0.0)) {
                        Some(n) => {
                            *f = n;
                            let list = crate::radioplay::playlist_of(f.station).unwrap_or(&[]);
                            starts_at(f.station, list.get(f.entry).map_or(0, |e| e.0), head + k * 2);
                        }
                        None => f.at = 0.0,
                    }
                }
                let i = f.at as usize;
                let t = (f.at - i as f64) as f32;
                let (a, b) = (f.audio.frames[i], f.audio.frames[(i + 1).min(f.audio.frames.len() - 1)]);
                let l = (a[0] + (b[0] - a[0]) * t) * f.level;
                let rt = (a[1] + (b[1] - a[1]) * t) * f.level;
                let (l, rt) = if crate::radiolevel::on() { limiter.run(l, rt) } else { (l, rt) };
                r.buf[(head + k * 2) % RING_SAMPLES].store(l.to_bits(), Ordering::Relaxed);
                r.buf[(head + k * 2 + 1) % RING_SAMPLES].store(rt.to_bits(), Ordering::Relaxed);
                f.at += f64::from(f.audio.rate) / f64::from(RATE);
            }
            r.head.store(head + 1920, Ordering::Release);
        }
    }
}

/// Detours the decoder's output step.
pub fn install(image: usize) {
    let at = image + OPUS_OUTPUT;
    if read::<6>(at) != Some(OPUS_OUTPUT_ENTRY) {
        tracing::warn!("radio engine: the Opus output step at title+{OPUS_OUTPUT:#x} does not start as expected; off");
        return;
    }
    IMAGE.store(image, Ordering::Relaxed);
    // SAFETY: the start of a title function, its first bytes checked above
    // (nothing relative in the 6 displaced); the hook has its signature.
    if let Err(e) = unsafe { crate::detour::detour_found(at, at + 0x30, opus_output as *const () as usize, &ORIGINAL) } {
        IMAGE.store(0, Ordering::Relaxed);
        tracing::warn!("radio engine: the Opus output step not detoured: {e}; off");
        return;
    }
    if tone() {
        tracing::info!("radio engine: on, a test tone into our stations' decoders");
    } else {
        let _ = std::thread::Builder::new().name("slopcast radio feed".into()).spawn(feeder);
        tracing::info!("radio engine: on, our songs into our stations' decoders (the game mixes them)");
    }
}
