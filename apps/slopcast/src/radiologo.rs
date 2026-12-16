//! A search for the station logos' textures (`SLOPCAST_LOGO=1` in
//! slopcast.ini, with the radio probe on), for drawing a logo of our own.
//!
//! The menu takes each station's name and logo from the name and logo
//! array (radioslot.rs): entries of id, id, then two more ids, one of them
//! the logo's. RAGE keeps textures in dictionaries: a sorted array of name
//! ids beside an array of pointers to the texture objects, each holding the
//! texture's size, format and where its pixels are. This, read only:
//!
//! * reads the two extra ids of every entry of the live array;
//! * finds every aligned occurrence of them in the process's memory, and
//!   keeps the runs of ascending words that hold two or more (a sorted key
//!   array);
//! * finds the 8-byte pointers to each run's start (its header) and, for
//!   each other pointer in that header that leads to an array of pointers,
//!   the object at our ids' indexes: its first bytes, and the 16-bit pairs
//!   in it that look like a width and height.
//!
//! Output: `radio-logo.log` beside slopcast.log.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::radiotable::{CHUNK, place, read_into, read_u32, regions};

/// The title's global that points at the radio owner (build 1794606036).
const OWNER_GLOBAL: usize = 0xab5_cdf8;
/// Bytes per entry of the name and logo array.
const ENTRY: usize = 0x18;
/// Runs of sorted keys written at most, and pointers to each.
const RUNS: usize = 6;
const POINTERS: usize = 6;

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_LOGO").as_deref() == Ok("1")
}

fn read_u64(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read_into(at, &mut b).then(|| u64::from_le_bytes(b))
}

/// The ids to look for: each entry's two extra ids, with the station and
/// which column (2 or 3) they came from.
fn ids(image: usize) -> Result<HashMap<u32, (u32, usize)>, String> {
    let owner = read_u64(image + OWNER_GLOBAL).ok_or("the owner global cannot be read")? as usize;
    let array = read_u64(owner + 8).ok_or("the array header cannot be read")? as usize;
    let count = (read_u32(owner + 0x10).ok_or("the array header cannot be read")? & 0xffff) as usize;
    if count == 0 || count > 200 {
        return Err(format!("the array holds {count} entries: not as expected"));
    }
    let mut out = HashMap::new();
    for i in 0..count {
        let e = array + i * ENTRY;
        let station = read_u32(e).ok_or("the array cannot be read")?;
        for col in [2usize, 3] {
            let v = read_u32(e + col * 4).ok_or("the array cannot be read")?;
            if v != 0 {
                out.insert(v, (station, col));
            }
        }
    }
    Ok(out)
}

/// A run of ascending 32-bit words around `hit`: (start, words).
pub(crate) fn sorted_run(hit: usize, word: &dyn Fn(usize) -> Option<u32>) -> (usize, usize) {
    let mut start = hit;
    while let (Some(prev), Some(cur)) = (start.checked_sub(4).and_then(word), word(start)) {
        if prev >= cur || hit - start >= 0x4000 {
            break;
        }
        start -= 4;
    }
    let mut end = hit;
    while let (Some(cur), Some(next)) = (word(end), word(end + 4)) {
        if next <= cur || end - hit >= 0x4000 {
            break;
        }
        end += 4;
    }
    (start, (end - start) / 4 + 1)
}

/// 16-bit pairs in `bytes` that look like a texture's width and height.
pub(crate) fn sizes(bytes: &[u8]) -> Vec<(usize, u16, u16)> {
    let ok = |v: u16| (16..=4096).contains(&v) && (v.is_power_of_two() || v % 16 == 0);
    bytes
        .chunks_exact(2)
        .collect::<Vec<_>>()
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| {
            let (a, b) = (u16::from_le_bytes([w[0][0], w[0][1]]), u16::from_le_bytes([w[1][0], w[1][1]]));
            (ok(a) && ok(b) && i % 2 == 0).then_some((i * 2, a, b))
        })
        .collect()
}

fn words(at: usize, n: usize) -> String {
    (0..n).map(|i| read_u32(at + i * 4).map_or("????????".into(), |v| format!("{v:08x}"))).collect::<Vec<_>>().join(" ")
}

/// Searches once and writes `radio-logo.log` in `dir`.
pub fn search(image: usize, dir: &Path) {
    let started = std::time::Instant::now();
    let mut text = String::new();
    let wanted = match ids(image) {
        Ok(w) => w,
        Err(e) => {
            let _ = std::fs::write(dir.join("radio-logo.log"), format!("not searched: {e}\n"));
            return;
        }
    };
    let regions = regions();
    // Every aligned occurrence: a quick filter on the low 16 bits first.
    let mut filter = vec![false; 1 << 16];
    for &v in wanted.keys() {
        filter[(v & 0xffff) as usize] = true;
    }
    let mut hits: Vec<(usize, u32)> = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    for &(base, size, _) in &regions {
        let mut off = 0;
        while off < size {
            let len = CHUNK.min(size - off);
            if read_into(base + off, &mut buf[..len]) {
                for (i, w) in buf[..len].chunks_exact(4).enumerate() {
                    let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                    if filter[(v & 0xffff) as usize] && wanted.contains_key(&v) {
                        hits.push((base + off + i * 4, v));
                    }
                }
            }
            off += len;
        }
    }
    let _ = writeln!(text, "# {} ids from the name and logo array; {} places found in {} ms", wanted.len(), hits.len(), started.elapsed().as_millis());
    for col in [2usize, 3] {
        let n = hits.iter().filter(|h| wanted[&h.1].1 == col).count();
        let _ = writeln!(text, "#   column {col}: {n} places");
    }
    // Sorted runs holding two or more of our ids.
    let mut runs: Vec<(usize, usize, Vec<(usize, u32)>)> = Vec::new();
    for &(a, _) in &hits {
        if runs.iter().any(|(s, n, _)| a >= *s && a < s + n * 4) {
            continue;
        }
        let (s, n) = sorted_run(a, &read_u32);
        let ours: Vec<(usize, u32)> = hits.iter().filter(|(h, _)| *h >= s && *h < s + n * 4).map(|&(h, v)| ((h - s) / 4, v)).collect();
        let distinct: HashSet<u32> = ours.iter().map(|o| o.1).collect();
        if n >= 8 && distinct.len() >= 2 {
            runs.push((s, n, ours));
        }
    }
    runs.sort_by(|a, b| b.2.len().cmp(&a.2.len()));
    let _ = writeln!(text, "# sorted runs with 2+ of our ids: {}", runs.len());
    for (s, n, ours) in runs.iter().take(RUNS) {
        let _ = writeln!(text, "\n== sorted run at {s:#x} ({}): {n} words, {} of ours", place(*s, &regions, image), ours.len());
        for &(idx, v) in ours.iter().take(30) {
            let (station, col) = wanted[&v];
            let _ = writeln!(text, "   [{idx:4}] {v:08x}  (station {station:08x}, column {col})");
        }
        let _ = writeln!(text, "   words before the run: {}", words(s - 0x20, 8));
        // Pointers to the run's start: its header.
        let finder = memchr::memmem::Finder::new(&(*s as u64).to_le_bytes()).into_owned();
        let mut found = Vec::new();
        'regions: for &(base, size, _) in &regions {
            let mut off = 0;
            while off < size {
                let len = CHUNK.min(size - off);
                if read_into(base + off, &mut buf[..len]) {
                    for i in finder.find_iter(&buf[..len]).filter(|i| i % 8 == 0) {
                        found.push(base + off + i);
                        if found.len() >= POINTERS {
                            break 'regions;
                        }
                    }
                }
                off += len;
            }
        }
        if found.is_empty() {
            let _ = writeln!(text, "   no pointer to the run's start found");
        }
        for &p in &found {
            let _ = writeln!(text, "   pointer at {p:#x} ({}): from -0x20: {}", place(p, &regions, image), words(p - 0x20, 20));
            // Other pointers in the header: arrays of pointers, indexed as the keys.
            for k in -4i64..=6 {
                let at = (p as i64 + k * 8) as usize;
                if at == p {
                    continue;
                }
                let Some(other) = read_u64(at) else { continue };
                if other < 0x1_0000 || other >> 47 != 0 || other == *s as u64 {
                    continue;
                }
                // Does it hold a pointer at each of our indexes?
                let objects: Vec<(usize, u32, u64)> = ours.iter().take(4).filter_map(|&(idx, v)| read_u64(other as usize + idx * 8).map(|o| (idx, v, o))).collect();
                if objects.len() < 2 || objects.iter().any(|&(_, _, o)| o < 0x1_0000 || read_u64(o as usize).is_none()) {
                    continue;
                }
                let _ = writeln!(text, "     header word {k:+} ({at:#x}) = {other:#x}: an array of pointers?");
                for &(idx, v, o) in &objects {
                    let mut bytes = vec![0u8; 0x80];
                    let ok = read_into(o as usize, &mut bytes);
                    let _ = writeln!(text, "       [{idx}] id {v:08x} -> object {o:#x}: {}", if ok { words(o as usize, 32) } else { "unreadable".into() });
                    if ok {
                        let s = sizes(&bytes);
                        if !s.is_empty() {
                            let _ = writeln!(text, "         size-like pairs: {}", s.iter().map(|(at, w, h)| format!("+{at:#x}: {w}x{h}")).collect::<Vec<_>>().join(", "));
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::write(dir.join("radio-logo.log"), text);
    tracing::info!("radio logo: search done in {} ms: {} places, {} sorted runs", started.elapsed().as_millis(), hits.len(), runs.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sorted_run_stops_where_the_order_breaks() {
        let words = [9u32, 1, 3, 5, 7, 2, 4];
        let word = |a: usize| words.get(a / 4).copied();
        assert_eq!(sorted_run(8, &word), (4, 4));
    }

    #[test]
    fn width_and_height_pairs_are_spotted() {
        // 256 x 256 at +4, then noise.
        let bytes = [0u8, 0, 0x55, 0x55, 0, 1, 0, 1, 3, 0, 7, 0];
        let found = sizes(&bytes);
        assert!(found.iter().any(|&(at, w, h)| at == 4 && w == 256 && h == 256), "{found:?}");
    }
}
