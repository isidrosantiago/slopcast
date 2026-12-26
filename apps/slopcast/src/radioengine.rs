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

/// The name of the station the engine plays, if one of ours is on.
pub(crate) fn station_on() -> Option<&'static str> {
    let station = WANT.load(Ordering::Relaxed).checked_sub(1)?;
    crate::radio::stations().get(station).map(|s| s.name.as_str())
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

/// The decoders fed before the current gap, with each one's stream number
/// then.
static LAST_FED: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static LAST_STREAM: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(usize::MAX) }; SLOTS];
/// The station (index + 1) each of [`LAST_FED`] played.
static LAST_STATION: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static IN_GAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A decoder's stream number (`+0x5b58`, as the output step reads it).
fn stream_of(decoder: usize) -> usize {
    u32_at(decoder + 0x5b58).map_or(usize::MAX, |s| s as usize)
}

/// From the hook, for a decoder neither fed nor muted: during a gap, one
/// fed before it is fed on, as (slot, station + 1), while it still runs
/// the stream it ran then (the game has not given it to another sound)
/// and the game still names the station as the one on.
fn gap_feed(decoder: usize) -> Option<(usize, usize)> {
    if !IN_GAP.load(Ordering::Relaxed) || decoder == 0 {
        return None;
    }
    let i = LAST_FED.iter().position(|d| d.load(Ordering::Relaxed) == decoder)?;
    let stream = stream_of(decoder);
    if LAST_STREAM[i].load(Ordering::Relaxed) != stream {
        return None;
    }
    let station = LAST_STATION[i].load(Ordering::Relaxed);
    let want = WANT.load(Ordering::Relaxed);
    if station == 0 || station != want || crate::radioplay::ours_on() != Some(want - 1) {
        return None;
    }
    Some((i, station))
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
        // The next track: muted. The game crossfades into it (about a
        // second), so the song dips there. Feeding it our audio was tried
        // twice: the same packets echoed (the game reads each decoder ahead
        // by its own queue, and the incoming one fills its queue in bursts);
        // packets lined up by that queue sounded in step, but the game's
        // fade curves do not add the same audio back to one level (the
        // volume went low, high, low), and the fade level is not in the
        // track or its sounds.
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
    // The station streamed: the one in the player's car, as the game's
    // current-station native names it. Our stations are menu stations, so
    // traffic plays them too: the first one with a decoder may be a passing
    // car's, and streaming that one silenced the player's (the "10 s
    // silences"). Without a recent answer from the native: the first found.
    let found = match crate::radioplay::ours_on() {
        Some(s) => stations.iter().copied().find(|&st| st == s + 1).unwrap_or(0),
        None => stations.first().copied().unwrap_or(0),
    };
    let current = WANT.load(Ordering::Relaxed);
    if found != 0 {
        IN_GAP.store(false, Ordering::Relaxed);
        let lost = LOST_AT.swap(0, Ordering::Relaxed);
        // The game's own track changes make gaps of about 80 ms: only
        // longer ones are worth a line.
        if lost != 0 && found == current && now.saturating_sub(lost) >= 250 {
            tracing::info!("radio engine: our station's decoder was gone for {} ms; kept playing", now.saturating_sub(lost));
        }
        for (i, slot) in LAST_FED.iter().enumerate() {
            let d = feed.get(i).copied().unwrap_or(0);
            LAST_STREAM[i].store(if d == 0 { usize::MAX } else { stream_of(d) }, Ordering::Relaxed);
            LAST_STATION[i].store(stations.get(i).copied().unwrap_or(0), Ordering::Relaxed);
            slot.store(d, Ordering::Relaxed);
        }
        SEEN_AT.store(now, Ordering::Relaxed);
        WANT.store(found, Ordering::Relaxed);
    } else if current != 0 {
        if LOST_AT.load(Ordering::Relaxed) == 0 {
            LOST_AT.store(now, Ordering::Relaxed);
            IN_GAP.store(true, Ordering::Relaxed);
        }
        if now.saturating_sub(SEEN_AT.load(Ordering::Relaxed)) >= KEEP_STATION_MS {
            tracing::info!("radio engine: our station's decoder gone for {KEEP_STATION_MS} ms; station dropped, tuning in again when it is back");
            IN_GAP.store(false, Ordering::Relaxed);
            LOST_AT.store(0, Ordering::Relaxed);
            WANT.store(0, Ordering::Relaxed);
        }
    }
}

/// How long the station stays streamed after its decoder was last found.
const KEEP_STATION_MS: u64 = 1500;

/// In place of the decoder's output step.
extern "C" fn opus_output(decoder: usize) -> usize {
    let timed = crate::perf::AUDIO.time();
    let feed = FEED.iter().position(|s| decoder != 0 && s.load(Ordering::Relaxed) == decoder).map(|i| (i, FEED_STATION[i].load(Ordering::Relaxed)));
    let mute = feed.is_none() && MUTE.iter().any(|s| decoder != 0 && s.load(Ordering::Relaxed) == decoder);
    if feed.is_some() || mute {
        write(decoder, feed);
    } else if let Some(fed) = gap_feed(decoder) {
        write(decoder, Some(fed));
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
    // The game's own part is not the mod's time.
    drop(timed);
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

/// The packet read from the ring last (interleaved stereo), its number, and
/// when (µs); and per decoder the packet it got last. Every decoder fed in
/// one mix pass gets the same packet: two of the station's decoders at once
/// (a crossfade between tracks, a car nearby on the same station) must not
/// each take their own, or the song would run at twice its speed.
struct Packet {
    samples: Vec<f32>,
    seq: u64,
    at_us: u64,
    decoders: [(usize, u64); SLOTS],
}

static PACKET: std::sync::Mutex<Packet> = std::sync::Mutex::new(Packet { samples: Vec::new(), seq: 0, at_us: 0, decoders: [(0, 0); SLOTS] });

/// A decoder reuses the last packet only within this long of its reading:
/// under one packet (20 ms). The game does not run two streams' decoders
/// back to back (8 ms was too short: in a crossfade each took its own
/// packets and the song ran at twice its speed), but each runs once per
/// 20 ms, so another decoder's call within 18 ms is the same step.
const SAME_PASS_US: u64 = 18_000;

fn now_us() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

/// The next `frames` stereo frames from the ring into `out` (silence for
/// what it lacks).
fn read_ring(out: &mut Vec<f32>, frames: usize) {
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
    out.clear();
    out.extend((0..want).map(|k| if k < have { f32::from_bits(r.buf[(tail + k) % RING_SAMPLES].load(Ordering::Relaxed)) } else { 0.0 }));
    let read_to = tail + want.min(have);
    r.tail.store(read_to, Ordering::Release);
    // The listener now hears the song the feeder started there.
    if read_to >= PENDING_AT.load(Ordering::Acquire) {
        PENDING_AT.store(usize::MAX, Ordering::Relaxed);
        PLAYING.store(PENDING.load(Ordering::Relaxed), Ordering::Relaxed);
    }
}

/// Our 20 ms (or silence) into the decoder's output buffer; `feed`: its
/// slot and station (+ 1), none: silence.
fn write(decoder: usize, feed: Option<(usize, usize)>) {
    let Some((dst, frames, ch)) = output_buffer(decoder) else { return };
    // SAFETY: the decoder's output buffer for this step (its class checked
    // when published), as `output_buffer` found it.
    unsafe {
        // A fed decoder of another of our stations than the one streamed.
        let feed = feed.filter(|&(_, station)| tone() || station == WANT.load(Ordering::Relaxed)).map(|(i, _)| i);
        match feed {
            Some(_) if !tone() => {
                let mut p = PACKET.lock().unwrap_or_else(|e| e.into_inner());
                let now = now_us();
                // This decoder's entry (a new one takes the stalest).
                let slot = p.decoders.iter().position(|&(d, _)| d == decoder).unwrap_or_else(|| {
                    let i = (0..SLOTS).min_by_key(|&i| p.decoders[i].1).unwrap_or(0);
                    p.decoders[i] = (decoder, 0);
                    i
                });
                // Another decoder of this pass read a packet this one has
                // not had: the same one; else the next from the ring.
                let reuse = p.decoders[slot].1 != p.seq && p.seq != 0 && now.saturating_sub(p.at_us) < SAME_PASS_US && p.samples.len() == frames * 2;
                if !reuse {
                    let mut samples = std::mem::take(&mut p.samples);
                    read_ring(&mut samples, frames);
                    p.samples = samples;
                    p.seq += 1;
                    p.at_us = now;
                }
                p.decoders[slot].1 = p.seq;
                for f in 0..frames {
                    let (l, rt) = (p.samples[f * 2], p.samples[f * 2 + 1]);
                    if ch == 2 {
                        *dst.add(f * 2) = l;
                        *dst.add(f * 2 + 1) = rt;
                    } else {
                        *dst.add(f) = (l + rt) * 0.5;
                    }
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

/// Frames read from the song's file at a time (a quarter second at
/// 48 kHz): the feeder reads the song as it plays it, never the whole file.
const PIECE_FRAMES: usize = 12_000;

/// Where the feeder is: the station, its playlist position, the song.
struct Feed {
    station: usize,
    /// Index into the station's playlist (`radioplay::playlist_of`).
    entry: usize,
    /// The song's file, read a piece at a time.
    reader: radiopack::wav::Reader,
    /// The frames read last, from frame `start` of the song (the last
    /// frame of the piece before first, to interpolate across pieces).
    piece: Vec<[f32; 2]>,
    start: u64,
    /// The song's frames (cut short at a read error) and their rate.
    total: u64,
    rate: u32,
    /// In the song's own frames.
    at: f64,
    level: f32,
}

impl Feed {
    /// Frame `i` of the song (past the end: its last frame).
    fn frame(&mut self, i: u64) -> [f32; 2] {
        while i >= self.start + self.piece.len() as u64 {
            if self.reader.position() >= self.total {
                return self.piece.last().copied().unwrap_or([0.0; 2]);
            }
            let keep = self.piece.last().copied();
            self.start = self.reader.position() - u64::from(keep.is_some());
            self.piece.clear();
            self.piece.extend(keep);
            match self.reader.read(PIECE_FRAMES, &mut self.piece) {
                Ok(n) if n > 0 => {}
                Ok(_) => self.total = self.reader.position(),
                Err(e) => {
                    tracing::warn!("radio engine: a song stopped reading at {:.0} s: {e}", self.reader.position() as f64 / f64::from(self.rate));
                    self.total = self.reader.position();
                }
            }
        }
        self.piece.get(i.saturating_sub(self.start) as usize).copied().unwrap_or([0.0; 2])
    }
}

fn open(station: usize, entry: usize, at_seconds: f64) -> Option<Feed> {
    let list = crate::radioplay::playlist_of(station)?;
    let s = &crate::radio::stations()[station];
    let t = s.tracks.get(list.get(entry)?.0)?;
    let mut reader = match radiopack::wav::Reader::open(&t.path) {
        Ok(r) if r.header().frames() > 0 => r,
        Ok(_) => return None,
        Err(e) => {
            tracing::warn!("radio engine: {}: {e}", t.path.display());
            return None;
        }
    };
    let rate = reader.header().rate;
    let total = reader.header().frames();
    let at = (at_seconds * f64::from(rate)).clamp(0.0, (total - 1) as f64);
    if let Err(e) = reader.seek(at as u64) {
        tracing::warn!("radio engine: {}: {e}", t.path.display());
        return None;
    }
    // Level: the song brought to about the game's stations' loudness
    // (radiolevel.rs; the limiter in the feeder keeps its peaks under the
    // ceiling), times the station's volume (0.8, the packs' default, is
    // the game's level). With the level stage off: the song as it is
    // times the volume, as before (run 28: songs at full
    // level were a bit louder than the game's stations; 0.8 sat between).
    let level = if crate::radiolevel::on() {
        let (loudness, from) = crate::radiolevel::song_loudness(t);
        let gain = crate::radiolevel::song_gain(loudness);
        tracing::info!(
            "radio level: {:?}: {} LUFS ({from}), {:+.1} dB to {} LUFS",
            t.title,
            loudness.map_or_else(|| "silent".to_owned(), |l| format!("{l:.1}")),
            20.0 * gain.log10(),
            crate::radiolevel::TARGET_LUFS
        );
        gain * s.volume / crate::radiolevel::DEFAULT_VOLUME
    } else {
        s.volume
    };
    Some(Feed { station, entry, start: at as u64, piece: Vec::with_capacity(PIECE_FRAMES + 1), reader, total, rate, at, level })
}

/// The station's live broadcast position now.
fn tune(station: usize) -> Option<Feed> {
    let list = crate::radioplay::playlist_of(station)?;
    let lengths: Vec<f64> = list.iter().map(|&(_, s)| s).collect();
    let (entry, seconds) = crate::radioplay::live_position(&lengths, crate::radioplay::clock_seconds());
    let started = std::time::Instant::now();
    let f = open(station, entry, seconds)?;
    tracing::info!("radio engine: {:?}: tuned in ({} ms to open) to {} at {seconds:.0} s", crate::radio::stations()[station].name, started.elapsed().as_millis(), crate::radio::stations()[station].tracks[list[entry].0].title);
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
    // The next song, opened on its own thread before the current one ends
    // (its first piece read, its loudness known), so a song change never
    // waits on the disk.
    let mut next: Option<(usize, std::thread::JoinHandle<Option<Feed>>)> = None;
    // Across songs, new for each station tuned in.
    let mut limiter = crate::radiolevel::Limiter::new();
    // A stretch of packets that found the ring empty: (when it began, the
    // count then, when the last one came); logged once it ends.
    let mut dry: Option<(std::time::Instant, u64, std::time::Instant)> = None;
    let mut starved = STARVED.load(Ordering::Relaxed);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let s = STARVED.load(Ordering::Relaxed);
        let now = std::time::Instant::now();
        if s != starved {
            match &mut dry {
                Some((_, _, last)) => *last = now,
                None => dry = Some((now, starved, now)),
            }
            starved = s;
        } else if let Some((began, from, last)) = dry
            && now.duration_since(last).as_millis() >= 200
        {
            let ms = last.duration_since(began).as_millis() + 20;
            if ms >= 100 {
                tracing::info!("radio engine: the feed ran dry for about {ms} ms ({} packets of silence)", s - from);
            }
            dry = None;
        }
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
        let left = (f.total as f64 - f.at) / f64::from(f.rate.max(1));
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
                if f.at as u64 + 1 >= f.total {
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
                let i = f.at as u64;
                let t = (f.at - i as f64) as f32;
                let (a, b) = (f.frame(i), f.frame(i + 1));
                let l = (a[0] + (b[0] - a[0]) * t) * f.level;
                let rt = (a[1] + (b[1] - a[1]) * t) * f.level;
                let (l, rt) = if crate::radiolevel::on() { limiter.run(l, rt) } else { (l, rt) };
                r.buf[(head + k * 2) % RING_SAMPLES].store(l.to_bits(), Ordering::Relaxed);
                r.buf[(head + k * 2 + 1) % RING_SAMPLES].store(rt.to_bits(), Ordering::Relaxed);
                f.at += f64::from(f.rate) / f64::from(RATE);
            }
            r.head.store(head + 1920, Ordering::Release);
        }
    }
}

/// Detours the decoder's output step.
pub fn install(image: usize) {
    let at = image + OPUS_OUTPUT;
    if !crate::detour::starts_as(at, &OPUS_OUTPUT_ENTRY) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_read_in_pieces_gives_every_frame_from_where_it_tunes_in() {
        let frames = PIECE_FRAMES * 2 + 345;
        let data: Vec<u8> = (0..frames).flat_map(|i| [((i % 30_000) as i16).to_le_bytes(), (-((i % 30_000) as i16)).to_le_bytes()].concat()).collect();
        let path = std::env::temp_dir().join(format!("slopcast-engine-{}.wav", std::process::id()));
        std::fs::write(&path, radiopack::wav::make(1, 2, 48_000, 16, &data)).unwrap();
        let whole = radiopack::wav::decode(&std::fs::read(&path).unwrap()).unwrap().1;
        let mut reader = radiopack::wav::Reader::open(&path).unwrap();
        let from = 100u64;
        reader.seek(from).unwrap();
        let mut f = Feed { station: 0, entry: 0, total: reader.header().frames(), rate: 48_000, reader, piece: Vec::new(), start: from, at: from as f64, level: 1.0 };
        for i in from..frames as u64 {
            // As the feeder asks: each frame and the one after it.
            assert_eq!(f.frame(i), whole[i as usize], "frame {i}");
            let next = whole.get(i as usize + 1).copied().unwrap_or(whole[frames - 1]);
            assert_eq!(f.frame(i + 1), next, "frame {} after {i}", i + 1);
        }
        assert_eq!(f.frame(frames as u64 + 10), whole[frames - 1], "past the end: the last frame");
        drop(f);
        std::fs::remove_file(&path).unwrap();
    }
}
