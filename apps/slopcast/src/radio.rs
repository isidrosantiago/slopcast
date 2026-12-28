//! Our radio stations, without the research probe.
//!
//! Stations come from two places, read once at start:
//!
//! * **packs**: every `mods\slopcast\radio\<folder>\station.json` (crates\radiopack,
//!   RADIO.md "Station packs"), with its logo and tracks;
//! * the **legacy station**: with `SLOPCAST_SLOT=<station>,<from>` in
//!   slopcast.ini, the `.wav` files directly in that radio folder, with the
//!   built-in logo drawn for the key of `SLOPCAST_LOGO_SWAP`.
//!
//! Each station has a slot of its own: a station object the title builds for
//! it (radiochunk.rs, radiometa.rs, docs/CUSTOM-SLOTS.md). Its id is made
//! from a number: the pack's `game.object`, else the next free one
//! (`radiopack::free_object`); the legacy station's is in its setting. No
//! station of the title's own is used: when the title did not build ours,
//! they are not shown, and the log and F11's message say why ([`check`]).
//! Each gets its own logo key ([`made_up_key`]; the legacy station keeps its
//! donor's), so the logo hook draws its texture for it.
//!
//! Every title address used comes from the mod's resolver (modaddr.rs,
//! modsig's `radio` group): if any is missing in the loaded build, the
//! stations stay off and the log names what is missing. Once the world has
//! begun this starts the logo hook (radiologohook.rs), the player
//! (radioplay.rs) and the menu text (radiotext.rs); the stations are shown in the menu on the mod's script
//! tick (radioslot.rs, by itself with `SLOPCAST_SLOT_AUTO=1`), and F11
//! shows or hides them all by hand; a message over the game says which.
//!
//! Nothing here hooks every native call: that is the probe's
//! (`SLOPCAST_PROBE=1`, radioprobe.rs), kept for research only.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::addr::Addr;

use crate::notice::{Kind, Notice};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F11, VK_SHIFT};

/// The built-in logo (Slopcast's), 256 x 256 RGBA rows: the legacy
/// station's, and a pack's without a readable logo.
static DEFAULT_LOGO: &[u8; 256 * 256 * 4] = include_bytes!("../assets/radio-logo-256.rgba");

/// One of our stations.
pub struct Station {
    /// The number its id is made from (the pack's `game.object`).
    number: u32,
    /// The id of its station object in the title.
    pub object: u32,
    pub name: String,
    /// The logo key its name/logo entry carries.
    pub key: u64,
    /// Its logo, 256 x 256 RGBA.
    pub logo: Vec<u8>,
    /// 0..2.
    pub volume: f32,
    /// In play order.
    pub tracks: Vec<TrackInfo>,
}

pub struct TrackInfo {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    /// Its loudness (LUFS) as the pack gives it (Studio measures it).
    pub lufs: Option<f64>,
}

static STATIONS: OnceLock<Vec<Station>> = OnceLock::new();

/// Our stations (empty before `start` has read them).
pub fn stations() -> &'static [Station] {
    STATIONS.get().map_or(&[], Vec::as_slice)
}

/// The key a pack station's entry carries: "RADI" and its number, a key
/// none of the title's logos has (theirs are hashes of texture names).
pub fn made_up_key(number: u32) -> u64 {
    0x5241_4449_0000_0000 | u64::from(number)
}

/// Whether `key` is one of ours made up (not a title logo's).
pub fn is_made_up(key: u64) -> bool {
    key >> 32 == 0x5241_4449
}

/// The radio folder: `SLOPCAST_PLAY_DIR`, else `radio` in the mod's folder
/// (`mods\slopcast\radio`); while that holds no station and the older place
/// beside the DLL (`mods\radio`) does, that one.
fn radio_dir() -> PathBuf {
    let dir = std::env::var("SLOPCAST_PLAY_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("radio"));
    if dir.is_absolute() {
        return dir;
    }
    let Some(home) = std::env::var_os("SLOPCAST_DIR").map(PathBuf::from) else { return dir };
    let new = home.join(&dir);
    match home.parent().map(|m| m.join(&dir)) {
        Some(old) if !has_packs(&new) && has_packs(&old) => old,
        _ => new,
    }
}

fn has_packs(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|r| r.filter_map(Result::ok).any(|e| e.path().join(radiopack::FILE).is_file()))
}

/// There is something to play: the legacy station is set, or a pack exists
/// that is not turned off.
pub fn wanted() -> bool {
    crate::radioslot::wanted().is_some() || radiopack::load_all(&radio_dir()).iter().any(|p| p.station.as_ref().map_or(true, |s| s.enabled))
}

/// Every title address of the stations' parts, by name.
const ADDRESSES: [(&str, Addr); 18] = [
    ("the radio owner", crate::radioslot::OWNER_GLOBAL),
    ("the title's allocator", crate::radioslot::ALLOC),
    ("the current-station native", crate::radioplay::CURRENT_STATION),
    ("image_from_key", crate::radiologohook::IMAGE_FROM_KEY),
    ("image_make", crate::radiologohook::IMAGE_MAKE),
    ("tex_find", crate::radiologohook::TEX_FIND),
    ("the texture slots", crate::radiologohook::TEX_SLOTS),
    ("tex_create", crate::radiologohook::TEX_CREATE),
    ("tex_lock", crate::radiologohook::TEX_LOCK),
    ("tex_unlock", crate::radiologohook::TEX_UNLOCK),
    ("the texture index flag", crate::radiologohook::TEX_INDEX_ON),
    ("the texture index counts", crate::radiologohook::TEX_INDEX_COUNTS),
    ("the texture index buckets", crate::radiologohook::TEX_INDEX_BUCKETS),
    ("the label text function", crate::radiotext::LABEL_TEXT),
    ("the text-by-hash function", crate::radiotext::TEXT_BY_HASH),
    ("the logo request", crate::radiologohook::LOGO_REQUEST),
    ("the song title native", crate::radiotext::TRACK_TITLE),
    ("the song artist native", crate::radiotext::TRACK_ARTIST),
];

/// Every address was resolved and the stations are read: the slot and the
/// logo may run their ticks.
static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// The names of the stations' addresses the resolver did not find.
fn missing(image: usize) -> Vec<&'static str> {
    ADDRESSES.iter().filter(|&&(_, a)| image + a == 0).map(|&(name, _)| name).collect()
}

/// Reads the stations. Before the title is there: their slots must be with
/// it before it builds its stations, which it does once.
pub fn read() {
    let _ = STATIONS.set(read_stations(&radio_dir()));
}

/// The stations' numbers, in menu order: what their slots are made from.
pub fn numbers() -> Vec<u32> {
    stations().iter().map(|s| s.number).collect()
}

/// Says in the log which of our stations the title built (`there`: the ids
/// of its stations), and why not the others.
fn check(image: usize) {
    let there = crate::radioslot::station_ids(image).unwrap_or_else(|e| {
        tracing::warn!("radio: the title's stations cannot be read: {e}");
        Vec::new()
    });
    let (own, not): (Vec<_>, Vec<_>) = stations().iter().partition(|s| there.contains(&s.object));
    if !own.is_empty() {
        tracing::info!("radio: {} station(s) in slots of their own", own.len());
    }
    if !not.is_empty() {
        let names: Vec<String> = not.iter().map(|s| format!("{:?} ({:08x})", s.name, s.object)).collect();
        tracing::warn!("radio: not in the game: {}: {}", names.join(", "), crate::radiometa::why_missing());
    }
}

/// Starts the stations on a thread of their own: it waits for the world,
/// checks their slots, then installs the hooks and watches F11. `dir` is
/// where logs go.
pub fn start(image: usize, dir: &Path) {
    let dir = dir.to_path_buf();
    let _ = std::thread::Builder::new().name("slopcast radio".into()).spawn(move || run(image, dir));
}

fn run(image: usize, dir: PathBuf) {
    if stations().is_empty() {
        tracing::warn!("radio: no station to play (see the lines above); off");
        return;
    }
    while crate::world::world_began_at().is_none() {
        std::thread::sleep(Duration::from_secs(1));
    }
    let missing = missing(image);
    if !missing.is_empty() {
        tracing::warn!("radio: off: not found in this build: {}", missing.join(", "));
        return;
    }
    check(image);
    READY.store(true, Ordering::Release);
    tracing::info!("radio: {} station(s); F11 shows or hides them", stations().len());
    if crate::radiologohook::wanted() {
        crate::radiologohook::install(image, &dir);
    }
    // The game's own audio engine plays our stations.
    let missing: Vec<&str> = crate::radioengine::ADDRESSES.iter().filter(|&&(_, a)| image + a == 0).map(|&(n, _)| n).collect();
    if missing.is_empty() {
        crate::radioengine::install(image);
    } else {
        tracing::warn!("radio engine: off (our stations stay silent): not found in this build: {}", missing.join(", "));
    }
    crate::radioplay::install(image);
    if crate::radiotext::wanted() {
        crate::radiotext::install(image);
    }
    keys();
}

/// The legacy station (if set) and every readable pack, each with its number.
fn read_stations(radio: &Path) -> Vec<Station> {
    let mut out: Vec<Station> = Vec::new();
    if let Some((number, _)) = crate::radioslot::wanted() {
        let tracks: Vec<TrackInfo> = crate::radioplay::wav_files(radio)
            .into_iter()
            .map(|path| {
                let title = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                TrackInfo { path, title, artist: String::new(), lufs: None }
            })
            .collect();
        let donor = std::env::var("SLOPCAST_LOGO_SWAP").ok().as_deref().and_then(crate::radiologohook::parse_swap).map(|(from, _)| from);
        let volume = std::env::var("SLOPCAST_PLAY_VOLUME").ok().and_then(|v| v.parse().ok()).unwrap_or(0.8f32).clamp(0.0, 2.0);
        if tracks.is_empty() {
            tracing::warn!("radio: the legacy station {number:#010x} has no .wav files in {}; left out", radio.display());
        } else {
            tracing::info!("radio: legacy station {number:#010x}: {} tracks from {}", tracks.len(), radio.display());
            out.push(Station { number, object: crate::radiochunk::station_id(number), name: "Radio".into(), key: donor.unwrap_or_else(|| made_up_key(number)), logo: DEFAULT_LOGO.to_vec(), volume, tracks });
        }
    }
    let mut packs: Vec<(String, std::path::PathBuf, radiopack::Station)> = Vec::new();
    for pack in radiopack::load_all(radio) {
        let folder = pack.folder();
        match pack.station {
            Ok(s) => packs.push((folder, pack.dir, s)),
            Err(problems) => tracing::warn!("radio: pack {folder:?} left out: {}", problems.join("; ")),
        }
    }
    // Numbers: first the packs that name theirs (so a pack without one
    // cannot take it), then the rest get the next free one.
    let mut numbers: Vec<Option<u32>> = vec![None; packs.len()];
    let mut taken: Vec<u32> = out.iter().map(|s| s.number).collect();
    for (i, (folder, _, station)) in packs.iter().enumerate() {
        if let Some(o) = station.object() {
            if taken.contains(&o) {
                tracing::warn!("radio: pack {folder:?} has number {o:08x}, which another station has; left out");
                numbers[i] = Some(0);
            } else {
                taken.push(o);
                numbers[i] = Some(o);
            }
        }
    }
    for (i, (folder, _, _)) in packs.iter().enumerate() {
        if numbers[i].is_none() {
            numbers[i] = Some(radiopack::free_object(&taken).unwrap_or(0));
            match numbers[i] {
                Some(0) => tracing::warn!("radio: pack {folder:?} left out: all {} station numbers are taken", radiopack::SAFE_OBJECTS.len()),
                Some(o) => taken.push(o),
                None => {}
            }
        }
    }
    for ((folder, dir, station), number) in packs.into_iter().zip(numbers) {
        let number = number.unwrap_or(0);
        if number == 0 {
            continue;
        }
        // Off in Studio: left out, but its number stays taken above so no
        // other pack gets it while it is off.
        if !station.enabled {
            tracing::info!("radio: pack {folder:?} is turned off; left out");
            continue;
        }
        let logo = match station.logo.as_deref().and_then(|l| radiopack::path_of(&dir, l)) {
            Some(path) => match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| radiopack::logo::decode_png(&b)) {
                Ok(img) => radiopack::logo::to_menu_size(&img).pixels,
                Err(e) => {
                    tracing::warn!("radio: pack {folder:?}: logo {} not read ({e}); the default logo is drawn", path.display());
                    DEFAULT_LOGO.to_vec()
                }
            },
            None => DEFAULT_LOGO.to_vec(),
        };
        let tracks: Vec<TrackInfo> = station
            .play_order()
            .into_iter()
            .filter_map(|i| {
                let t = &station.tracks[i];
                Some(TrackInfo { path: radiopack::path_of(&dir, &t.file)?, title: t.shown_title().to_owned(), artist: t.artist.trim().to_owned(), lufs: t.lufs })
            })
            .collect();
        let object = crate::radiochunk::station_id(number);
        tracing::info!("radio: pack {folder:?}: {:?}, {} tracks, number {number:08x}, station {object:08x}", station.name, tracks.len());
        out.push(Station { number, object, name: station.name.trim().to_owned(), key: made_up_key(number), logo, volume: station.volume, tracks });
    }
    out
}

/// F11 asks for the stations to be shown or hidden; each switch, F11's or
/// auto's, is told in a message for a few seconds.
fn keys() {
    let mut was_down = false;
    let mut reported = Instant::now();
    loop {
        // The menu text's counters, for research (with the probe on).
        if reported.elapsed() >= Duration::from_secs(10) {
            reported = Instant::now();
            // The menu text's and the engine's counters, for research
            // (with the probe on).
            if crate::radioprobe::wanted() {
                for line in [crate::radiotext::report(), crate::radioengine::report()].into_iter().flatten() {
                    tracing::info!("{line}");
                }
            }
            // The level meter's lines (with SLOPCAST_METER=1).
            if crate::radiometer::on() {
                for line in crate::radiometer::report() {
                    tracing::info!("{line}");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
        // SAFETY: plain key state queries.
        let (down, shift) = unsafe { (GetAsyncKeyState(i32::from(VK_F11)) as u16 & 0x8000 != 0, GetAsyncKeyState(i32::from(VK_SHIFT)) as u16 & 0x8000 != 0) };
        // Only in the game: F11 in a browser is not for us. Shift+F11 is
        // radioview's, or the probe's mark key when the probe is on.
        if down && !was_down && crate::overlay::in_front().is_some() && !shift {
            crate::radioslot::request();
        }
        was_down = down;
        // Logged by radioslot already.
        if let Some(line) = crate::radioslot::take_result() {
            crate::overlay::notify(message(&line, crate::radioslot::shown(), crate::front::log_path()));
        }
    }
}

/// The message for a switch's line. A failure says why and where the log is.
fn message(line: &str, stations: usize, log: Option<&Path>) -> Notice {
    if line.contains(": on:") {
        let what = if stations == 1 { "1 station".into() } else { format!("{stations} stations") };
        let mut notes = vec![format!("{what} in the car's radio menu")];
        // Once, at the start: F11's own stay as small as they are.
        if line.ends_with(" (auto)") {
            notes.push("Shift+F11: list or wheel".into());
        }
        Notice { kind: Kind::On, state: "On".into(), notes }
    } else if line.contains(": off:") {
        Notice { kind: Kind::Off, state: "Off".into(), notes: vec!["F11 brings your stations back".into()] }
    } else {
        let why = line.split_once(crate::radioslot::NOT_ON).map_or(line, |(_, w)| w).trim_end_matches(" (auto)");
        // Many stations left out make a long reason: the log has all of it.
        let mut short: String = why.chars().take(200).collect();
        if short.len() < why.len() {
            short.push('…');
        }
        if let Some(first) = short.chars().next() {
            short.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        }
        let mut notes = vec![short];
        // Its last two folders say where it is, and fit on a line.
        notes.extend(log.map(|p| {
            let parts: Vec<_> = p.components().rev().take(3).map(|c| c.as_os_str().to_string_lossy()).collect();
            format!("The log is in {}", parts.into_iter().rev().collect::<Vec<_>>().join("\\"))
        }));
        Notice { kind: Kind::Failed, state: "Can't show your stations".into(), notes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_follows_the_line() {
        let on = message("radio slot: on: 3 station(s) shown (a b c)", 3, None);
        assert_eq!((on.kind, on.notes[0].as_str()), (Kind::On, "3 stations in the car's radio menu"));
        assert_eq!(message("radio slot: on: 1 station(s) shown", 1, None).notes, ["1 station in the car's radio menu"]);
        assert_eq!(message("radio slot: off: put back", 0, None).kind, Kind::Off);
        let failed = message("radio slot: not switched on: no owner (auto)", 0, Some(Path::new("C:/VODKA/mods/slopcast/slopcast.log")));
        assert_eq!(failed.kind, Kind::Failed);
        assert_eq!(failed.notes, ["No owner", r"The log is in mods\slopcast\slopcast.log"]);
        // A reason that says "on" or "off" is still a failure.
        assert_eq!(message("radio slot: not switched on: none could be shown: x is not hidden", 0, None).kind, Kind::Failed);
    }

    #[test]
    fn a_pack_s_station_has_the_id_of_its_number() {
        let dir = std::env::temp_dir().join(format!("slopcast-slots-{}", std::process::id()));
        for (folder, game) in [("a", r#","game":{"object":"ae41bfee"}"#), ("b", ""), ("c", r#","enabled":false,"game":{"object":"8d7f685c"}"#)] {
            let pack = dir.join(folder);
            std::fs::create_dir_all(&pack).unwrap();
            std::fs::write(pack.join("one.wav"), b"").unwrap();
            let json = format!(r#"{{"format":1,"name":"{folder}","tracks":[{{"file":"one.wav","title":"One"}}]{game}}}"#);
            std::fs::write(pack.join(radiopack::FILE), json).unwrap();
        }
        let list = read_stations(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let got: Vec<_> = list.iter().map(|s| (s.name.as_str(), s.number, s.object)).collect();
        let free = radiopack::free_object(&[0xae41_bfee, 0x8d7f_685c]).unwrap();
        let id = crate::radiochunk::station_id;
        assert_eq!(got, [("a", 0xae41_bfee, id(0xae41_bfee)), ("b", free, id(free))]);
        // None of the title's own stations, which these numbers once named.
        assert!(list.iter().all(|s| !radiopack::SAFE_OBJECTS.contains(&s.object)));
    }

    #[test]
    fn numbers_are_distinct_and_keys_differ_from_them() {
        use radiopack::SAFE_OBJECTS as SAFE;
        let mut s = SAFE.to_vec();
        s.sort_unstable();
        s.dedup();
        assert_eq!(s.len(), SAFE.len());
        assert_ne!(made_up_key(SAFE[0]), made_up_key(SAFE[1]));
        assert_eq!(made_up_key(0x29fa_37df) >> 32, 0x5241_4449);
        assert!(is_made_up(made_up_key(0x29fa_37df)));
        assert!(!is_made_up(0x4565_e746_0cd7_1e92));
    }
}
