//! A search for the title's table of radio stations
//! (`SLOPCAST_TABLE=1` in slopcast.ini, with the radio probe on).
//!
//! The radio args log (radioargs.rs, run 3, 2026-12-16) showed the station
//! changed event carrying a 32-bit id per station: 0xbd4f1e73, 0xef31c3e4,
//! 0x0d1d1def and 0x1e46dd6f were four neighbouring stations. A table of
//! stations should hold those ids a fixed stride apart. This reads every
//! committed, readable region of the process (ReadProcessMemory: a region
//! freed meanwhile fails the read, never faults), finds each aligned
//! occurrence of the ids, and writes to `radio-table.log` every place where
//! three or more of them lie close together: where it is (the title's image
//! or the heap), the stride their distances share, the 32-bit word at that
//! stride for a run of entries either side (the candidate station list),
//! and the raw words around them. Nothing is written to the title.

use std::fmt::Write as _;
use std::path::Path;

/// Station ids seen: run 3's four in the order Q stepped through them,
/// then run 6's cycle (0x383462bd52ad0e50's result as Q stepped).
///
/// Run 7 (a 25-press cycle) gave all 22 playable stations in menu order;
/// the station list adds three not yet playable (`LOCKED`).
pub const MENU: [u32; 22] = [
    0xbd4f_1e73, 0xef31_c3e4, 0x0d1d_1def, 0x1e46_dd6f, 0x2d31_ab60, 0xcbec_b4f9, 0x52d5_c2c4, 0xcbca_9aa8, 0xa7e5_57a1, 0xf7aa_5da0, 0xc93a_6878,
    0x8aa1_5692, 0xacbc_6409, 0xf399_2334, 0xf208_2835, 0x5869_fb39, 0xe3d4_f136, 0xa9a6_5866, 0xcbc0_2b72, 0x6c58_5bec, 0x8929_0e4e, 0xbd3e_e99f,
];
pub const LOCKED: [u32; 3] = [0x5f4b_26d5, 0x914c_61b6, 0xfd09_4486];
pub const KNOWN: [u32; 25] = {
    let mut all = [0u32; 25];
    let mut i = 0;
    while i < 22 {
        all[i] = MENU[i];
        i += 1;
    }
    all[22] = LOCKED[0];
    all[23] = LOCKED[1];
    all[24] = LOCKED[2];
    all
};
/// An entry of the menu-order table (run 7): id, id, two more ids, 0, 0.
pub const MENU_ENTRY: usize = 0x18;

/// The station array and its owner, as the last search found them (run 8:
/// the owner holds an array header, pointer then 16-bit count and
/// capacity, at +8; its first word points into the title's image).
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub table: usize,
    pub entries: usize,
    /// The owner's array header: the pointer, then count and capacity.
    pub header: usize,
}
pub static FOUND: std::sync::Mutex<Option<Found>> = std::sync::Mutex::new(None);
/// The references beside the ids in the station list (run 6:
/// 0x00202645 beside 0xbd4f1e73) lie in this range.
const REF_LOW: u32 = 0x0020_0000;
const REF_HIGH: u32 = 0x0030_0000;
/// Places shown per reference, and bytes shown around each.
const REF_PLACES: usize = 6;
/// Bytes after the station list shown as they are.
const AFTER_LIST: usize = 0x1000;
/// Hits further apart than this are not one table.
const CLUSTER: usize = 0x2000;
/// Distinct known ids a place must hold to be written.
const AT_LEAST: usize = 3;
/// Bytes read per call.
pub(crate) const CHUNK: usize = 1 << 20;
/// Bytes read at most in one search (the GPU's mapped heaps can be large).
const MOST: usize = 24 << 30;
/// Entries listed either side of the first hit, at the stride.
const BEFORE: i64 = 24;
/// Raw bytes written per place at most.
const RAW_MOST: usize = 0x1000;
const AFTER: i64 = 48;

unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn ReadProcessMemory(process: isize, at: usize, to: *mut u8, len: usize, read: *mut usize) -> i32;
    fn VirtualQuery(at: usize, info: *mut Info, len: usize) -> usize;
}

/// MEMORY_BASIC_INFORMATION (x64).
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Info {
    base: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition: u16,
    pad: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
    pad2: u32,
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_IMAGE: u32 = 0x100_0000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;
/// Uncached and write-combined pages: the GPU's mapped heaps. Reading them
/// from the CPU is very slow (run 4: a search of 24 GB with them had not
/// ended after minutes), and the title keeps no station table there.
const PAGE_NOCACHE: u32 = 0x200;
const PAGE_WRITECOMBINE: u32 = 0x400;
/// A region larger than this is not read (the loader's reservations for
/// the title's GPU memory).
const REGION_MOST: usize = 2 << 30;

pub(crate) fn read_into(at: usize, to: &mut [u8]) -> bool {
    let mut got = 0usize;
    // SAFETY: writes at most `to.len()` bytes into `to`; fails, not faults.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at, to.as_mut_ptr(), to.len(), &mut got) };
    ok != 0 && got == to.len()
}

pub(crate) fn read_u32(at: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read_into(at, &mut b).then(|| u32::from_le_bytes(b))
}

/// The allocation (module) this DLL is in: its own copy of the ids is not
/// the title's (run 5 found it, and the code that compares with them).
fn own_module() -> usize {
    let mut info = Info::default();
    // SAFETY: fills `info` for an address of this DLL's code.
    unsafe { VirtualQuery(own_module as *const () as usize, &mut info, std::mem::size_of::<Info>()) };
    info.allocation_base
}

/// The title's image size, from its own headers.
pub(crate) fn image_size(image: usize) -> usize {
    let pe = read_u32(image + 0x3c).unwrap_or(0) as usize;
    if pe == 0 { 0 } else { read_u32(image + pe + 0x50).unwrap_or(0) as usize }
}

/// Committed, readable regions but this DLL's: (base, size, kind).
pub(crate) fn regions() -> Vec<(usize, usize, u32)> {
    let own = own_module();
    let mut out = Vec::new();
    let mut at = 0x1_0000usize;
    while at < 0x7fff_ffff_0000 {
        let mut info = Info::default();
        // SAFETY: fills `info`.
        if unsafe { VirtualQuery(at, &mut info, std::mem::size_of::<Info>()) } == 0 || info.size == 0 {
            break;
        }
        let skip = PAGE_NOACCESS | PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE;
        if info.state == MEM_COMMIT && info.protect & skip == 0 && info.protect != 0 && info.size <= REGION_MOST && info.allocation_base != own {
            out.push((info.base, info.size, info.kind));
        }
        at = info.base + info.size;
    }
    out
}

/// Every aligned occurrence of a known id: (address, which id). Logs its
/// progress every few seconds.
fn find(regions: &[(usize, usize, u32)]) -> (Vec<(usize, usize)>, usize) {
    let finders: Vec<memchr::memmem::Finder<'static>> = KNOWN.iter().map(|id| memchr::memmem::Finder::new(&id.to_le_bytes()).into_owned()).collect();
    let mut hits = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0usize;
    let started = std::time::Instant::now();
    let mut said = started;
    for &(base, size, _) in regions {
        let mut off = 0;
        while off < size && total < MOST {
            let len = CHUNK.min(size - off);
            if read_into(base + off, &mut buf[..len]) {
                for (k, f) in finders.iter().enumerate() {
                    hits.extend(f.find_iter(&buf[..len]).filter(|i| i % 4 == 0).map(|i| (base + off + i, k)));
                }
            }
            total += len;
            off += len;
            if said.elapsed().as_secs() >= 5 {
                said = std::time::Instant::now();
                tracing::info!("radio table: {} MB read so far, {} hits, {} s", total >> 20, hits.len(), started.elapsed().as_secs());
            }
        }
    }
    hits.sort_unstable();
    (hits, total)
}

/// Runs of hits within [`CLUSTER`] of each other holding [`AT_LEAST`]
/// distinct ids.
pub(crate) fn clusters(hits: &[(usize, usize)]) -> Vec<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut run: Vec<(usize, usize)> = Vec::new();
    for &h in hits {
        if run.last().is_some_and(|&(a, _)| h.0 - a > CLUSTER) {
            out.push(std::mem::take(&mut run));
        }
        run.push(h);
    }
    out.push(run);
    out.retain(|r| {
        let mut ids: Vec<usize> = r.iter().map(|h| h.1).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len() >= AT_LEAST
    });
    out
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The stride the hits' distances share (their greatest common divisor).
pub(crate) fn stride(run: &[(usize, usize)]) -> usize {
    run.windows(2).map(|w| w[1].0 - w[0].0).filter(|&d| d > 0).fold(0, gcd)
}

pub(crate) fn place(at: usize, regions: &[(usize, usize, u32)], image: usize) -> String {
    let size = image_size(image);
    match regions.iter().find(|&&(b, s, _)| at >= b && at < b + s) {
        Some(&(b, _, kind)) if kind == MEM_IMAGE && image != 0 && at >= image && at - image < size => format!("the title's image, title+{:#x} (region {b:#x})", at - image),
        Some(&(b, _, kind)) if kind == MEM_IMAGE => format!("another module's image (region {b:#x})"),
        Some(&(b, s, _)) => format!("heap region {b:#x} +{:#x} of {s:#x}", at - b),
        None => "unmapped now".into(),
    }
}

/// Searches once and writes what it finds to `radio-table.log` in `dir`
/// (`when` heads the section; the file is appended to).
pub fn search(image: usize, dir: &Path, when: &str) {
    let started = std::time::Instant::now();
    let regions = regions();
    tracing::info!("radio table: search {when}: {} regions, {} MB to read", regions.len(), regions.iter().map(|r| r.1).sum::<usize>() >> 20);
    let (hits, total) = find(&regions);
    let mut text = String::new();
    let _ = writeln!(text, "== search {when}: {} MB in {} regions read in {} ms", total >> 20, regions.len(), started.elapsed().as_millis());
    for (k, id) in KNOWN.iter().enumerate() {
        let _ = writeln!(text, "   {id:#010x}: {} places", hits.iter().filter(|h| h.1 == k).count());
    }
    let found = clusters(&hits);
    let _ = writeln!(text, "   places holding {AT_LEAST}+ of the {} ids within {CLUSTER:#x} bytes: {}", KNOWN.len(), found.len());
    for (n, run) in found.iter().enumerate().take(12) {
        let first = run[0].0;
        let s = stride(run);
        let _ = writeln!(text, "\n-- place {} at {first:#x}: {}", n + 1, place(first, &regions, image));
        // Each hit read again now: a place whose ids are already gone is a
        // buffer reused, not a table (run 4's place 5).
        let kept = run.iter().filter(|&&(a, k)| read_u32(a) == Some(KNOWN[k])).count();
        let _ = writeln!(text, "   hits: {}", run.iter().map(|&(a, k)| format!("+{:#x}={:08x}{}", a - first, KNOWN[k], if read_u32(a) == Some(KNOWN[k]) { "" } else { "(gone)" })).collect::<Vec<_>>().join(" "));
        let _ = writeln!(text, "   still there when written: {kept} of {}", run.len());
        let _ = writeln!(text, "   shared stride {s:#x} ({s} bytes)");
        if s >= 4 && s <= 0x400 {
            let _ = writeln!(text, "   the word at that stride (entry: id; * = a known id):");
            for e in -BEFORE..AFTER {
                let at = first as i64 + e * s as i64;
                let Some(v) = read_u32(at as usize) else { continue };
                let mark = if KNOWN.contains(&v) { " *" } else { "" };
                let _ = writeln!(text, "     [{e:+3}] {at:#x}: {v:#010x}{mark}");
            }
        }
        // The raw words over every hit, with some before and after: what
        // else an entry holds (* = a known id).
        let last = run[run.len() - 1].0;
        let from = first.saturating_sub(0x80) & !0xf;
        let to = (last + 0x100).min(from + RAW_MOST);
        let _ = writeln!(text, "   raw words {from:#x}..{to:#x}:");
        let mut at = from;
        while at < to {
            let words: Vec<String> = (0..4)
                .map(|i| read_u32(at + i * 4).map_or("????????".into(), |v| format!("{v:08x}{}", if KNOWN.contains(&v) { "*" } else { " " })))
                .collect();
            let _ = writeln!(text, "     {at:#x} (+{:#06x}): {}", at as i64 - first as i64, words.join(" "));
            at += 16;
        }
    }
    for list in station_lists(&hits) {
        describe_list(&list, &regions, image, &mut text);
    }
    for table in menu_tables(&hits) {
        describe_menu(&table, &regions, image, &mut text);
    }
    let path = dir.join("radio-table.log");
    let mut all = std::fs::read_to_string(&path).unwrap_or_default();
    all.push_str(&text);
    all.push('\n');
    let _ = std::fs::write(&path, all);
    tracing::info!("radio table: search {when}: {} MB read, {} hits, {} places with {AT_LEAST}+ ids", total >> 20, hits.len(), found.len());
}

/// A menu-order table (run 7): entries of [`MENU_ENTRY`] bytes, each a
/// station id twice, then two more ids. `start` is the first entry.
#[derive(Debug, PartialEq)]
pub(crate) struct Table {
    pub(crate) start: usize,
    pub(crate) entries: Vec<[u32; 6]>,
}

fn menu_entry(at: usize, word: &dyn Fn(usize) -> Option<u32>) -> Option<[u32; 6]> {
    let mut e = [0u32; 6];
    for (i, w) in e.iter_mut().enumerate() {
        *w = word(at + i * 4)?;
    }
    // A station waiting to be unlocked keeps its id first but not second
    // (run 8: 914c61b6 6c6e7c4a ...), still ending in two zero words.
    let locked = KNOWN.contains(&e[0]) && e[4] == 0 && e[5] == 0;
    (e[0] != 0 && (e[0] == e[1] || locked)).then_some(e)
}

/// The menu table through a known id's hit: back while the entries before
/// look alike, then forward to the end.
pub(crate) fn find_table(hit: usize, word: &dyn Fn(usize) -> Option<u32>) -> Option<Table> {
    menu_entry(hit, word)?;
    let mut start = hit;
    for _ in 0..512 {
        let Some(prev) = start.checked_sub(MENU_ENTRY) else { break };
        if menu_entry(prev, word).is_none() {
            break;
        }
        start = prev;
    }
    let mut entries = Vec::new();
    let mut p = start;
    while let Some(e) = menu_entry(p, word) {
        entries.push(e);
        p += MENU_ENTRY;
        if entries.len() >= 512 {
            break;
        }
    }
    let stations = entries.iter().filter(|e| KNOWN.contains(&e[0])).count();
    (stations >= 4).then_some(Table { start, entries })
}

fn menu_tables(hits: &[(usize, usize)]) -> Vec<Table> {
    let mut tables: Vec<Table> = Vec::new();
    for &(a, _) in hits {
        if tables.iter().any(|t| a >= t.start && a < t.start + t.entries.len() * MENU_ENTRY) {
            continue;
        }
        if let Some(t) = find_table(a, &read_u32) {
            tables.push(t);
        }
    }
    tables
}

/// Writes a menu table, the words around it, and every 8-byte pointer to
/// its start or to just before it (the owner: an array's pointer, then
/// usually its count and capacity).
fn describe_menu(table: &Table, regions: &[(usize, usize, u32)], image: usize, text: &mut String) {
    let end = table.start + table.entries.len() * MENU_ENTRY;
    let _ = writeln!(text, "\n== menu table at {:#x}..{end:#x} ({}): {} entries", table.start, place(table.start, regions, image), table.entries.len());
    for (n, e) in table.entries.iter().enumerate() {
        let tag = match (MENU.iter().position(|&m| m == e[0]), LOCKED.contains(&e[0])) {
            (Some(k), _) => format!("menu #{}", k + 1),
            (None, true) => "locked".to_owned(),
            _ => String::new(),
        };
        let _ = writeln!(text, "   [{n:3}] {:08x} {:08x}  {:08x} {:08x}  {:08x} {:08x}  {tag}", e[0], e[1], e[2], e[3], e[4], e[5]);
    }
    for (what, from) in [("before", table.start.saturating_sub(0x80)), ("after", end)] {
        let _ = writeln!(text, "   0x80 bytes {what}:");
        for row in 0..4 {
            let at = from + row * 32;
            let words: Vec<String> = (0..8).map(|i| read_u32(at + i * 4).map_or("????????".into(), |v| format!("{v:08x}"))).collect();
            let _ = writeln!(text, "     {at:#x}: {}", words.join(" "));
        }
    }
    // Pointers to the table (or to a header just before it).
    let targets: Vec<usize> = (0..=4).map(|k| table.start - k * 8).collect();
    let finders: Vec<memchr::memmem::Finder<'static>> = targets.iter().map(|t| memchr::memmem::Finder::new(&(*t as u64).to_le_bytes()).into_owned()).collect();
    let mut buf = vec![0u8; CHUNK];
    let mut shown = 0;
    let _ = writeln!(text, "   pointers to the table's start (or 8..32 bytes before it), with the words after each:");
    'regions: for &(base, size, _) in regions {
        let mut off = 0;
        while off < size {
            let len = CHUNK.min(size - off);
            if read_into(base + off, &mut buf[..len]) {
                for (k, f) in finders.iter().enumerate() {
                    for i in f.find_iter(&buf[..len]).filter(|i| i % 8 == 0) {
                        let at = base + off + i;
                        // The owner: count == capacity == the entries found.
                        let n = table.entries.len() as u32;
                        if k == 0 && n >= 20 && read_u32(at + 8) == Some(n | n << 16) {
                            let found = Found { table: table.start, entries: table.entries.len(), header: at };
                            let _ = writeln!(text, "     ^ the owner's array header: {found:x?}");
                            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                        }
                        let words: Vec<String> = (0..12).map(|j| read_u32(at + j * 4).map_or("????????".into(), |v| format!("{v:08x}"))).collect();
                        let _ = writeln!(text, "     {at:#x} ({}) -> start-{:#x}: {}", place(at, regions, image), k * 8, words.join(" "));
                        shown += 1;
                        if shown >= 24 {
                            break 'regions;
                        }
                    }
                }
            }
            off += len;
        }
    }
    if shown == 0 {
        let _ = writeln!(text, "     none found");
    }
}

fn is_ref(v: u32) -> bool {
    (REF_LOW..REF_HIGH).contains(&v)
}

/// A station list (run 6): a count, then that many (id, reference) pairs
/// sorted by id (run 7: the id comes first). `start` is the first pair's
/// address; `pairs` holds (reference, id).
#[derive(Debug, PartialEq)]
pub(crate) struct List {
    pub(crate) start: usize,
    pub(crate) pairs: Vec<(u32, u32)>,
}

/// The pairs from `at` while they look like one (an id, then a reference;
/// ids ascending); `word` reads a 32-bit word.
pub(crate) fn walk(at: usize, word: &dyn Fn(usize) -> Option<u32>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut p = at;
    while out.len() < 256 {
        let (Some(id), Some(r)) = (word(p), word(p + 4)) else { break };
        if !is_ref(r) || out.last().is_some_and(|&(_, prev)| id <= prev) {
            break;
        }
        out.push((r, id));
        p += 8;
    }
    out
}

/// Finds lists through a known id's hit: back to the list's start (the
/// pairs stay sorted), then the count before it must equal the pairs found.
pub(crate) fn find_list(hit: usize, word: &dyn Fn(usize) -> Option<u32>) -> Option<List> {
    let mut start = hit;
    if !word(start + 4).is_some_and(is_ref) {
        return None;
    }
    for _ in 0..256 {
        let Some(prev) = start.checked_sub(8) else { break };
        let (Some(id), Some(r), Some(next)) = (word(prev), word(prev + 4), word(start)) else { break };
        if !is_ref(r) || id >= next {
            break;
        }
        start = prev;
    }
    let pairs = walk(start, word);
    let count = word(start - 4)? as usize;
    (count == pairs.len() && count >= 3).then_some(List { start, pairs })
}

fn station_lists(hits: &[(usize, usize)]) -> Vec<List> {
    let mut lists: Vec<List> = Vec::new();
    for &(a, _) in hits {
        if lists.iter().any(|l| a >= l.start && a < l.start + l.pairs.len() * 8) {
            continue;
        }
        if let Some(l) = find_list(a, &read_u32) {
            lists.push(l);
        }
    }
    lists
}

/// Writes a station list, every place each of its references appears in
/// the list's own region, and the bytes after the list.
fn describe_list(list: &List, regions: &[(usize, usize, u32)], image: usize, text: &mut String) {
    let known = list.pairs.iter().filter(|p| KNOWN.contains(&p.1)).count();
    let _ = writeln!(text, "\n== station list at {:#x} ({}): {} entries, {known} of them known stations", list.start - 4, place(list.start, regions, image), list.pairs.len());
    for (n, &(r, id)) in list.pairs.iter().enumerate() {
        let _ = writeln!(text, "   [{n:2}] ref {r:#010x}  id {id:#010x}{}", if KNOWN.contains(&id) { "  (heard)" } else { "" });
    }
    // Every aligned word equal to one of the references, in the list's region.
    let Some(&(base, size, _)) = regions.iter().find(|&&(b, s, _)| list.start >= b && list.start < b + s) else { return };
    let refs: std::collections::HashMap<u32, u32> = list.pairs.iter().map(|&(r, id)| (r, id)).collect();
    let mut found: std::collections::BTreeMap<u32, Vec<usize>> = std::collections::BTreeMap::new();
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0;
    while off < size {
        let len = CHUNK.min(size - off);
        if read_into(base + off, &mut buf[..len]) {
            for (i, w) in buf[..len].chunks_exact(4).enumerate() {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if is_ref(v) && refs.contains_key(&v) {
                    let at = base + off + i * 4;
                    let in_list = at >= list.start && at < list.start + list.pairs.len() * 8;
                    let places = found.entry(v).or_default();
                    if !in_list && places.len() < REF_PLACES {
                        places.push(at);
                    }
                }
            }
        }
        off += len;
    }
    let _ = writeln!(text, "   where each reference appears outside the list (at most {REF_PLACES}, words around each):");
    for (r, places) in &found {
        let _ = writeln!(text, "   ref {r:#010x} (id {:#010x}): {} places", refs[r], places.len());
        for &at in places {
            let from = at.saturating_sub(0x20) & !0xf;
            let words: Vec<String> = (0..24).map(|i| read_u32(from + i * 4).map_or("????????".into(), |v| format!("{v:08x}"))).collect();
            let _ = writeln!(text, "     {at:#x} (+{:#x} in the region): from {from:#x}: {}", at - base, words.join(" "));
        }
    }
    let _ = writeln!(text, "   the {AFTER_LIST:#x} bytes after the list:");
    let after = list.start + list.pairs.len() * 8;
    let mut at = after;
    while at < after + AFTER_LIST {
        let words: Vec<String> = (0..8).map(|i| read_u32(at + i * 4).map_or("????????".into(), |v| format!("{v:08x}{}", if KNOWN.contains(&v) { "*" } else { " " }))).collect();
        let _ = writeln!(text, "     {at:#x}: {}", words.join(" "));
        at += 32;
    }
}

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_TABLE").as_deref() == Ok("1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_three_ids_close_together_and_its_stride_is_shared() {
        // Ids 0, 1, 2 at a 0x30 stride, one stray far away.
        let hits = [(0x1000, 0), (0x1030, 1), (0x1060, 2), (0x1090, 3), (0x9_0000, 1)];
        let found = clusters(&hits);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].len(), 4);
        assert_eq!(stride(&found[0]), 0x30);
        // Entries skipped (a station between two known ones) keep the stride.
        assert_eq!(stride(&[(0x0, 0), (0x60, 1), (0x90, 2)]), 0x30);
    }

    #[test]
    fn a_station_list_is_found_from_any_of_its_ids() {
        // Count 3, then (ref, id) pairs sorted by id, then something else.
        let words: [u32; 9] = [0xdead, 3, 0x0d1d_1def, 0x0020_2648, 0x1e46_dd6f, 0x0020_263a, 0xbd4f_1e73, 0x0020_2654, 0x1234];
        let word = |a: usize| words.get(a / 4).copied();
        for hit in [8usize, 16, 24] {
            let l = find_list(hit, &word).expect("found");
            assert_eq!(l.start, 8);
            assert_eq!(l.pairs.len(), 3);
        }
        // A wrong count is not a list.
        let bad: [u32; 6] = [5, 0x0d1d_1def, 0x0020_2648, 0x1e46_dd6f, 0x0020_263a, 0x1234];
        assert!(find_list(8, &|a: usize| bad.get(a / 4).copied()).is_none());
    }

    #[test]
    fn a_menu_table_is_walked_both_ways_from_a_hit() {
        // A header word, then five entries of six words (id twice), then 0.
        let mut words = vec![0x7777u32];
        for id in [0xbd4f_1e73u32, 0xef31_c3e4, 0x1e46_dd6f, 0x0d1d_1def, 0xfd09_4486] {
            words.extend([id, id, 1, 2, 0, 0]);
        }
        words.push(0);
        let word = |a: usize| words.get(a / 4).copied();
        let t = find_table(4 + 2 * MENU_ENTRY, &word).expect("found");
        assert_eq!(t.start, 4);
        assert_eq!(t.entries.len(), 5);
        assert_eq!(t.entries[4][0], 0xfd09_4486);
        // An entry of a known station whose second word differs still counts.
        let mut gap = words.clone();
        gap[1 + 3 * 6 + 1] = 0x6c6e_7c4a;
        let word = |a: usize| gap.get(a / 4).copied();
        assert_eq!(find_table(4, &word).expect("found").entries.len(), 5);
    }

    #[test]
    fn two_ids_alone_are_not_a_table() {
        assert!(clusters(&[(0x1000, 0), (0x1010, 1), (0x1020, 0)]).is_empty());
    }
}
