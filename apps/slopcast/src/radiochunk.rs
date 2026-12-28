//! The audio metadata chunk that gives our stations slots of their own
//! (docs/CUSTOM-SLOTS.md): stations in, bytes out, nothing of the game
//! touched. `radiometa.rs` hands such a chunk to the title's loader before
//! it builds its stations.
//!
//! The chunk is a music one (type `0x56`) with a station list named
//! `RADIO_STATIONS_16`, and for each station a record and a track list, in
//! the shape of the base station `acbc6409`: its one track is 120 minutes
//! long, and our songs play over it. Everything else is a reference, by
//! hash, to what the title has loaded; no game data is in here.
//!
//! `metawriter.py slots` writes the same bytes from the shipped metadata,
//! and the tests compare with its files (`testdata/slots-*.bin`). A game
//! update may change the shape: write those files again and run the tests.

/// The most stations the title has room for: 256 places in the owner's
/// list, 141 of them the base game's. It does not check the bound itself.
pub const MOST: usize = 256 - 141;

/// The menu order of our first station, and the step to the next. The base
/// game's menu ends at 23000.
const FIRST_PLACE: u32 = 24_000;
const PLACE_STEP: u32 = 10;

const CHUNK_TYPE: u32 = 0x56;
const VERSION: u32 = 0x045a_88ea;

/// The masks of the managers a reference is looked up in.
const MUSIC: u32 = 4;
const AUDIO_CONFIG: u32 = 32;

/// A station record: class `0x10`, flags with `0x10` (hidden) set, so that
/// `radioslot.rs` shows it as it does today.
const RECORD_HEAD: [u8; 8] = [0x10, 0x10, 0xa0, 0xaa, 0xaa, 0, 0, 0];
const RECORD_SIZE: usize = 100;
const RECORD_ID: usize = 0x8;
const RECORD_PLACE: usize = 0xc;
/// References the record leaves empty, and the unused word of its list entry.
const RECORD_NONE: [usize; 6] = [0x1c, 0x20, 0x24, 0x28, 0x2c, 0x44];
const RECORD_LISTS: usize = 0x3c;
const RECORD_LIST: usize = 0x40;
/// The count before the last three references.
const RECORD_REST: usize = 0x4c;
/// What every record refers to, as `acbc6409` does: position, name, manager.
const RECORD_REFS: [(usize, u32, u32); 7] = [
    (0x14, 0xeaec_c0f3, MUSIC),
    (0x18, 0x3a27_3640, MUSIC),
    (0x30, 0xc76f_5bda, AUDIO_CONFIG),
    (0x50, CATEGORY, MUSIC),
    (0x54, 0xe529_7253, MUSIC),
    (0x58, 0x949f_37d0, MUSIC),
    (0x5c, 0x2c63_8f55, MUSIC),
];
/// The music category.
const CATEGORY: u32 = 0x2be4_2a81;

/// A track list: class `0x11`, as `acbc6409`'s `ec37e912`.
const LIST_HEAD: [u8; 8] = [0x11, 0, 0x80, 0xaa, 0xaa, 0, 0, 0];
const LIST_SIZE: usize = 76;
const LIST_CATEGORY: usize = 0x8;
const LIST_WORD: (usize, u32) = (0x10, 0xa00);
/// Its track array: one track, `248a04d7`, 120:31.
const LIST_TRACKS: usize = 0x44;
const TRACKS: u32 = 0xf661_ac7e;

/// The title's hash of a name (its case does not count).
fn joaat(text: &str) -> u32 {
    let mut h = 0u32;
    for b in text.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The id of our station for the pack with this `game.object`. It never
/// changes for a pack, since saves may name it, and is not the object's own:
/// the title merges a record into a station that has its id.
pub fn station_id(object: u32) -> u32 {
    joaat(&format!("slopcast_station_{object:08x}"))
}

/// One object of a chunk: its name's hash, its bytes, and its references
/// (position, name, manager), positions ascending.
struct Object {
    key: u32,
    raw: Vec<u8>,
    refs: Vec<(usize, u32, u32)>,
}

fn put(raw: &mut [u8], at: usize, v: u32) {
    raw[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn stations_list(ids: &[u32]) -> Object {
    let mut raw = vec![0x0e, 0xaa, 0xaa, 0xaa, 0xaa, ids.len() as u8, 0, 0];
    raw.resize(8 + 4 * ids.len(), 0);
    let refs = ids.iter().enumerate().map(|(i, &id)| (8 + 4 * i, id, MUSIC)).collect();
    Object { key: joaat("RADIO_STATIONS_16"), raw, refs }
}

fn record(id: u32, place: u32, tracks: u32) -> Object {
    let mut raw = RECORD_HEAD.to_vec();
    raw.resize(RECORD_SIZE, 0);
    put(&mut raw, RECORD_ID, id);
    put(&mut raw, RECORD_PLACE, place);
    for at in RECORD_NONE {
        put(&mut raw, at, u32::MAX);
    }
    put(&mut raw, RECORD_LISTS, 1);
    put(&mut raw, RECORD_REST, 2);
    let mut refs = RECORD_REFS.to_vec();
    refs.push((RECORD_LIST, tracks, MUSIC));
    refs.sort_unstable();
    Object { key: id, raw, refs }
}

fn track_list(key: u32) -> Object {
    let mut raw = LIST_HEAD.to_vec();
    raw.resize(LIST_SIZE, 0);
    put(&mut raw, LIST_WORD.0, LIST_WORD.1);
    Object { key, raw, refs: vec![(LIST_CATEGORY, CATEGORY, MUSIC), (LIST_TRACKS, TRACKS, MUSIC)] }
}

/// The chunk for the stations with these `game.object`s, in menu order;
/// `None` when there are none. An object given twice counts once, and those
/// past [`MOST`] are left out (radio.rs says so).
pub fn build(objects: &[u32]) -> Option<Vec<u8>> {
    let mut wanted: Vec<u32> = Vec::new();
    for &o in objects {
        if wanted.len() < MOST && !wanted.contains(&o) {
            wanted.push(o);
        }
    }
    if wanted.is_empty() {
        return None;
    }
    let ids: Vec<u32> = wanted.iter().map(|&o| station_id(o)).collect();
    let mut all = vec![stations_list(&ids)];
    for (i, (&object, &id)) in wanted.iter().zip(&ids).enumerate() {
        let tracks = joaat(&format!("slopcast_tracks_{object:08x}"));
        all.push(record(id, FIRST_PLACE + PLACE_STEP * i as u32, tracks));
        all.push(track_list(tracks));
    }
    Some(write(&all))
}

/// The chunk file of `objects` (RADIO-FEATURES.md "Station data on disk"):
/// the data; two empty name tables; the index, sorted by low byte, then
/// hash; three empty lists; every reference's target once, in order of
/// first use; the references' positions in the file.
fn write(objects: &[Object]) -> Vec<u8> {
    /// The type and length before the data: positions count from the file's start.
    const DATA: usize = 8;
    let mut data = VERSION.to_le_bytes().to_vec();
    let mut index: Vec<(u32, u32)> = Vec::new();
    let mut pool: Vec<(u32, u32)> = Vec::new();
    let mut positions: Vec<u32> = Vec::new();
    for o in objects {
        let start = data.len();
        index.push((o.key, start as u32));
        data.extend_from_slice(&o.raw);
        for &(at, name, manager) in &o.refs {
            let slot = pool.iter().position(|&p| p == (name, manager)).unwrap_or_else(|| {
                pool.push((name, manager));
                pool.len() - 1
            });
            put(&mut data, start + at, slot as u32);
            positions.push((DATA + start + at) as u32);
        }
    }
    index.sort_unstable_by_key(|&(key, _)| (key & 0xff, key));

    let mut out = Vec::new();
    let mut word = |v: u32| out.extend_from_slice(&v.to_le_bytes());
    word(CHUNK_TYPE);
    word(data.len() as u32);
    out.extend_from_slice(&data);
    let mut word = |v: u32| out.extend_from_slice(&v.to_le_bytes());
    // An empty name table: its length, then its count of 0.
    for _ in 0..2 {
        word(4);
        word(0);
    }
    word(index.len() as u32);
    for (key, at) in index {
        word(key);
        word(at);
    }
    for _ in 0..3 {
        word(0);
    }
    word(pool.len() as u32);
    for (name, manager) in pool {
        word(name);
        word(manager);
    }
    word(positions.len() as u32);
    for at in positions {
        word(at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use radiopack::SAFE_OBJECTS;

    /// The user's packs in live test A: the title built these three.
    const TESTED: [u32; 3] = [0x1f51_2c01, 0x8d7f_685c, 0xae41_bfee];

    /// Equal, or the first byte that is not (a failed `assert_eq!` would
    /// print both files).
    fn same(ours: &[u8], theirs: &[u8]) {
        let at = ours.iter().zip(theirs).position(|(a, b)| a != b);
        assert!(at.is_none() && ours.len() == theirs.len(), "differs at {at:x?} (lengths {} and {})", ours.len(), theirs.len());
    }

    #[test]
    fn the_same_bytes_as_metawriter() {
        same(&build(&TESTED[2..]).unwrap(), include_bytes!("testdata/slots-1.bin"));
        same(&build(&TESTED).unwrap(), include_bytes!("testdata/slots-3.bin"));
        same(&build(&SAFE_OBJECTS).unwrap(), include_bytes!("testdata/slots-54.bin"));
    }

    #[test]
    fn no_stations_no_chunk() {
        assert_eq!(build(&[]), None);
    }

    /// Saves may name these: they must never change.
    #[test]
    fn ids_stay() {
        assert_eq!(TESTED.map(station_id), [0xc499_e8dc, 0x095c_d2e6, 0xb553_2d23]);
    }

    #[test]
    fn ids_are_distinct_and_no_hidden_station_s() {
        let mut ids = SAFE_OBJECTS.map(station_id).to_vec();
        assert!(ids.iter().all(|id| !SAFE_OBJECTS.contains(id)));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SAFE_OBJECTS.len());
    }

    #[test]
    fn an_object_given_twice_counts_once() {
        let [a, b, c] = TESTED;
        assert_eq!(build(&[a, b, a, c, c]), build(&TESTED));
    }

    #[test]
    fn no_more_than_the_title_has_room_for() {
        let many: Vec<u32> = (1..=200).collect();
        let chunk = build(&many).unwrap();
        // The station list is the first object, its count at +5.
        assert_eq!(usize::from(chunk[8 + 4 + 5]), MOST);
        assert_eq!(Some(chunk), build(&many[..MOST]));
    }
}
