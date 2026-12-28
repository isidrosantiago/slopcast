//! The radio station pack format (format 1).
//!
//! A pack is one folder in the launcher's `mods\radio\` folder:
//!
//! ```text
//! mods\radio\Slop FM\
//!   station.json      this format
//!   logo.png          the station's logo (the mod scales it to 256 x 256)
//!   tracks\01.wav     the audio, as the json lists it
//! ```
//!
//! `station.json`:
//!
//! ```json
//! {
//!   "format": 1,
//!   "name": "Slop FM",
//!   "logo": "logo.png",
//!   "volume": 0.8,
//!   "order": "in_order",
//!   "tracks": [
//!     { "file": "tracks/01.wav", "title": "Example Song", "artist": "Example Artist",
//!       "seconds": 213.5, "lufs": -14.2, "kind": "song" }
//!   ],
//!   "game": { "object": "5a9bf03c" }
//! }
//! ```
//!
//! A station turned off in the creator app has `"enabled": false`: the mod
//! leaves it out of the game, but it keeps its folder and its number.
//!
//! `lufs` is the track's loudness as the creator app measured it when it
//! saved the pack ([`loudness`]); the mod brings each song to the game's
//! level with it, and measures a track that has none itself. (Packs from
//! before then may carry a per-track `gain_db`: it is no longer read.)
//!
//! Only `format`, `name` and `tracks` (each with `file`) are required; what
//! the game shows is the name, the logo, and each track's artist and title
//! (the now-playing panel). The rest is filled in by the creator app. Fields
//! this version does not know are kept out of the way: a newer app's extra
//! fields do not stop an older mod. A newer `format` number is refused, with
//! a message saying so.
//!
//! Paths are relative to the pack's folder, `/` or `\` separated, and may
//! not leave it. Tracks are WAV (16/24-bit PCM or 32-bit float, mono or
//! stereo, any rate): the creator app converts other formats when it saves.

pub mod account;
pub mod logo;
pub mod loudness;
pub mod wav;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The numbers given to packs (`game.object`), in the order they are handed
/// out. The mod makes a station's id in the game from its number, so a pack
/// keeps its number for good: saves name that id. (Up to 1.4.2 each was a
/// hidden station of the game's that the pack took over, hence the values
/// and the names; the mod no longer touches those.)
pub const SAFE_OBJECTS: [u32; 54] = [
    0x1f51_2c01, 0x8d7f_685c, 0xae41_bfee, 0x29fa_37df, 0x6dea_7657, 0x6df0_5132, 0x205d_9826, 0xd96e_28f5, 0xde61_7bde, 0x231e_e310,
    0xea9e_fcc7, 0x7677_d756, 0x1439_7dfa, 0x7ab7_2b91, 0xc74b_75f4, 0x3844_b720, 0x83d7_b97a, 0x8fb1_ebd3, 0xf990_f970, 0x1330_2f6d,
    0xe2b5_5a7b, 0x7049_2037, 0x56b1_bae5, 0x58ed_a63a, 0x12d0_3fc5, 0x3ffb_342f, 0xc60a_90d9, 0x903f_5ec3, 0x9683_e902, 0x1821_e36b,
    0x5cb4_2e44, 0xf16e_f943, 0x1253_3170, 0xa3b8_2e71, 0x5499_1618, 0xfe18_d07d, 0x6712_376b, 0xbdb2_7099, 0x9f27_2907, 0x590d_6b85,
    0x710b_62c8, 0x801e_c66a, 0xe7b1_4958, 0xa495_7f6f, 0x96c0_8010, 0x15d9_5c7f, 0xf18d_9e5d, 0x17eb_e21b, 0x998b_2843, 0x24d6_f405,
    0xef25_0100, 0xbe7b_e10d, 0x7cc8_49d7, 0xc1bc_0dba,
];

/// The first of `SAFE_OBJECTS` not in `taken`.
pub fn free_object(taken: &[u32]) -> Option<u32> {
    SAFE_OBJECTS.iter().copied().find(|o| !taken.contains(o))
}

/// `id` as `game.object` writes it.
pub fn object_text(id: u32) -> String {
    format!("{id:08x}")
}

/// The format this crate reads and writes.
pub const FORMAT: u32 = 1;
/// The pack's description file, in its folder.
pub const FILE: &str = "station.json";
/// The longest station name, in characters (the menu and the panel show it).
pub const NAME_MAX: usize = 40;
/// The most tracks one station may list.
pub const TRACKS_MAX: usize = 2000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub format: u32,
    pub name: String,
    /// Off: the mod leaves the station out (its object stays taken, so it
    /// comes back as it was). Written only when off.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// The logo file (PNG, any size: the mod scales it to 256 x 256); none:
    /// the mod's default logo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// 0..2; 1 is the files as they are.
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub order: Order,
    pub tracks: Vec<Track>,
    /// Settings for the game the pack is played in.
    #[serde(default, skip_serializing_if = "Game::is_empty")]
    pub game: Game,
}

fn yes() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn default_volume() -> f32 {
    0.8
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// The tracks as listed.
    #[default]
    InOrder,
    /// A fixed shuffle of the list (the same on every start, so the live
    /// broadcast stays where the clock says).
    Shuffle,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub file: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// The length the app measured; the mod reads the file's own length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Integrated loudness (BS.1770, LUFS) of the file, measured when the
    /// app saved it; none: silent, or not measured (the mod measures it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lufs: Option<f64>,
    #[serde(default)]
    pub kind: Kind,
}

/// What a track is. The mod plays every kind in list order for now; the
/// kinds are for interleaving rules later (an ident every few songs, ...).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Song,
    Ident,
    Advert,
    Dj,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    /// The number its station id is made from, 8 hex digits; none: the mod
    /// picks a free one of [`SAFE_OBJECTS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}

impl Game {
    fn is_empty(&self) -> bool {
        self.object.is_none()
    }
}

impl Track {
    /// The title to show: the given one, else the file's name.
    pub fn shown_title(&self) -> &str {
        if !self.title.trim().is_empty() {
            return self.title.trim();
        }
        let name = self.file.rsplit(['/', '\\']).next().unwrap_or(&self.file);
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }
}

impl Station {
    /// Reads and checks a `station.json` text. Problems are sentences for
    /// a person (the app shows them, the mod logs them).
    pub fn parse(text: &str) -> Result<Station, Vec<String>> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        // The format number first, so a newer pack says so instead of
        // failing on a field this version does not understand.
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
            if let Some(f) = v.get("format").and_then(serde_json::Value::as_u64) {
                if f > u64::from(FORMAT) {
                    return Err(vec![format!("format {f} is newer than this version reads ({FORMAT}): update the mod")]);
                }
            }
        }
        let station: Station = serde_json::from_str(text).map_err(|e| vec![format!("{FILE} cannot be read: {e}")])?;
        let problems = station.problems();
        if problems.is_empty() { Ok(station) } else { Err(problems) }
    }

    /// The pack as `station.json` text, as the app saves it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// What is wrong with the description itself (not its files).
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.format != FORMAT {
            p.push(format!("format is {}, this version reads {FORMAT}", self.format));
        }
        let name = self.name.trim();
        if name.is_empty() {
            p.push("the station has no name".into());
        } else if name.chars().count() > NAME_MAX {
            p.push(format!("the name is longer than {NAME_MAX} characters"));
        }
        if let Some(logo) = &self.logo {
            if let Err(e) = relative(logo) {
                p.push(format!("logo: {e}"));
            } else if !has_extension(logo, "png") {
                p.push("logo: only .png is read".into());
            }
        }
        if !(0.0..=2.0).contains(&self.volume) {
            p.push(format!("volume {} is outside 0..2", self.volume));
        }
        if self.tracks.is_empty() {
            p.push("the station has no tracks".into());
        } else if self.tracks.len() > TRACKS_MAX {
            p.push(format!("more than {TRACKS_MAX} tracks"));
        }
        for (i, t) in self.tracks.iter().enumerate() {
            let n = i + 1;
            if let Err(e) = relative(&t.file) {
                p.push(format!("track {n}: {e}"));
            } else if !has_extension(&t.file, "wav") {
                p.push(format!("track {n}: only .wav is played ({})", t.file));
            }
            if t.lufs.is_some_and(|l| !(-100.0..=10.0).contains(&l)) {
                p.push(format!("track {n}: loudness {} LUFS is outside -100..10", t.lufs.unwrap_or_default()));
            }
            if t.seconds.is_some_and(|s| !(s > 0.0 && s.is_finite())) {
                p.push(format!("track {n}: its length is not a positive number"));
            }
        }
        if let Some(o) = &self.game.object {
            if object_id(o).is_none() {
                p.push(format!("game object {o:?} is not 8 hex digits"));
            }
        }
        p
    }

    /// The pack's number, if it has one.
    pub fn object(&self) -> Option<u32> {
        self.game.object.as_deref().and_then(object_id)
    }

    /// The order the tracks play in: indices into `tracks`.
    pub fn play_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.tracks.len()).collect();
        if self.order == Order::Shuffle {
            // A fixed shuffle seeded by the name (FNV-1a, then xorshift).
            let mut seed = self.name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)) | 1;
            for i in (1..order.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                order.swap(i, (seed % (i as u64 + 1)) as usize);
            }
        }
        order
    }
}

fn object_id(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches("0x");
    (t.len() == 8).then(|| u32::from_str_radix(t, 16).ok()).flatten()
}

fn has_extension(path: &str, ext: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext))
}

/// `path` as a relative path inside the pack, or why not.
pub fn relative(path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("no file named".into());
    }
    let p = PathBuf::from(path.replace('\\', "/"));
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("{path:?} must stay inside the station's folder")),
        }
    }
    Ok(p)
}

/// A pack found in a radio folder.
#[derive(Debug)]
pub struct Loaded {
    pub dir: PathBuf,
    pub station: Result<Station, Vec<String>>,
}

impl Loaded {
    /// The folder's name, for messages.
    pub fn folder(&self) -> String {
        self.dir.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }
}

/// Every pack in `radio_dir` (its subfolders with a `station.json`), by
/// folder name. A pack whose files are missing is an `Err` too. Folders
/// whose name starts with `.` are skipped (the creator app's saves in
/// progress).
pub fn load_all(radio_dir: &Path) -> Vec<Loaded> {
    let hidden = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(radio_dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| !hidden(p) && p.join(FILE).is_file()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs.into_iter().map(|dir| Loaded { station: load(&dir), dir }).collect()
}

/// The pack in `dir`, checked with its files.
pub fn load(dir: &Path) -> Result<Station, Vec<String>> {
    let text = std::fs::read_to_string(dir.join(FILE)).map_err(|e| vec![format!("{FILE} cannot be read: {e}")])?;
    let station = Station::parse(&text)?;
    let missing = missing_files(dir, &station);
    if missing.is_empty() { Ok(station) } else { Err(missing) }
}

/// The files the pack names that are not in its folder.
pub fn missing_files(dir: &Path, station: &Station) -> Vec<String> {
    let mut p = Vec::new();
    let mut check = |what: String, file: &str| {
        if let Ok(rel) = relative(file) {
            if !dir.join(rel).is_file() {
                p.push(format!("{what}: {file} is missing"));
            }
        }
    };
    if let Some(logo) = &station.logo {
        check("logo".into(), logo);
    }
    for (i, t) in station.tracks.iter().enumerate() {
        check(format!("track {}", i + 1), &t.file);
    }
    p
}

/// The path of a pack's file, for reading (`file` checked by `parse`).
pub fn path_of(dir: &Path, file: &str) -> Option<PathBuf> {
    relative(file).ok().map(|r| dir.join(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
      "format": 1, "name": "Slop FM", "logo": "logo.png",
      "tracks": [
        { "file": "tracks/01.wav", "title": "Example Song", "artist": "Example Artist" },
        { "file": "tracks\\02 Canción de Ejemplo.wav" }
      ],
      "game": { "object": "5a9bf03c" },
      "genre": "an older draft's field, ignored",
      "from_a_newer_app": true
    }"#;

    #[test]
    fn the_example_reads_with_defaults() {
        let s = Station::parse(EXAMPLE).unwrap();
        assert_eq!(s.name, "Slop FM");
        assert_eq!(s.volume, 0.8);
        assert_eq!(s.order, Order::InOrder);
        assert_eq!(s.tracks[1].kind, Kind::Song);
        assert_eq!(s.object(), Some(0x5a9b_f03c));
        assert_eq!(s.tracks[0].shown_title(), "Example Song");
        assert_eq!(s.tracks[1].shown_title(), "02 Canción de Ejemplo");
    }

    #[test]
    fn saving_and_reading_again_gives_the_same() {
        let s = Station::parse(EXAMPLE).unwrap();
        assert_eq!(Station::parse(&s.to_json()).unwrap(), s);
        assert!(!s.to_json().contains("\"artist\": \"\""), "empty fields are left out");
    }

    #[test]
    fn a_newer_format_says_so() {
        let e = Station::parse(r#"{"format": 2, "name": "X", "tracks": [], "new": {"x": 1}}"#).unwrap_err();
        assert!(e[0].contains("newer"), "{e:?}");
    }

    #[test]
    fn problems_are_listed_together() {
        let e = Station::parse(r#"{"format": 1, "name": " ", "volume": 3, "logo": "logo.jpg",
            "tracks": [{"file": "../x.wav"}, {"file": "a.mp3", "lufs": 40}], "game": {"object": "xyz"}}"#)
        .unwrap_err();
        let all = e.join(" | ");
        for want in ["no name", "volume", "only .png", "inside the station", "only .wav", "loudness", "game object"] {
            assert!(all.contains(want), "{want} not in {all}");
        }
    }

    #[test]
    fn paths_may_not_leave_the_folder() {
        assert!(relative("tracks/01.wav").is_ok());
        assert!(relative("tracks\\01.wav").is_ok());
        for bad in ["../a.wav", "C:\\a.wav", "/a.wav", "tracks/../../a.wav", ""] {
            assert!(relative(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn shuffle_is_fixed_and_complete() {
        let mut s = Station::parse(EXAMPLE).unwrap();
        s.tracks = (0..20).map(|i| Track { file: format!("{i}.wav"), ..Track::default() }).collect();
        assert_eq!(s.play_order(), (0..20).collect::<Vec<_>>());
        s.order = Order::Shuffle;
        let a = s.play_order();
        assert_eq!(a, s.play_order());
        assert_ne!(a, (0..20).collect::<Vec<_>>());
        let mut sorted = a.clone();
        sorted.sort();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn folders_load_with_their_files_checked() {
        let root = std::env::temp_dir().join(format!("radiopack-test-{}", std::process::id()));
        let good = root.join("A good one");
        std::fs::create_dir_all(good.join("tracks")).unwrap();
        std::fs::write(good.join(FILE), r#"{"format":1,"name":"Good","tracks":[{"file":"tracks/1.wav"}]}"#).unwrap();
        std::fs::write(good.join("tracks/1.wav"), b"RIFF").unwrap();
        let bad = root.join("B missing");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join(FILE), r#"{"format":1,"name":"Bad","logo":"logo.png","tracks":[{"file":"1.wav"}]}"#).unwrap();
        std::fs::create_dir_all(root.join("C not a pack")).unwrap();
        let saving = root.join(".saving-Good");
        std::fs::create_dir_all(&saving).unwrap();
        std::fs::write(saving.join(FILE), r#"{"format":1,"name":"Half","tracks":[]}"#).unwrap();
        let all = load_all(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].folder(), "A good one");
        assert!(all[0].station.is_ok());
        assert_eq!(all[1].station.as_ref().unwrap_err().len(), 2, "logo and track missing");
    }

    #[test]
    fn a_station_is_on_unless_it_says_off() {
        let on = Station::parse(r#"{"format":1,"name":"On","tracks":[{"file":"1.wav"}]}"#).unwrap();
        assert!(on.enabled);
        assert!(!on.to_json().contains("enabled"), "on is not written");
        let off = Station::parse(r#"{"format":1,"name":"Off","enabled":false,"tracks":[{"file":"1.wav"}]}"#).unwrap();
        assert!(!off.enabled);
        assert!(!Station::parse(&off.to_json()).unwrap().enabled, "off survives a save");
    }
}
