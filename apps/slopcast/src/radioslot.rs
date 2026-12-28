//! Our stations' places in the station menu (started by radio.rs): each of
//! our stations is a station object the title built for us, hidden
//! (radiometa.rs), shown in the menu with its own name/logo entry. F11 shows
//! or hides them all at once.
//!
//! What the runs of 2026-12-16 found (radioprobe.rs, radioargs.rs,
//! radiowatch.rs and reads of the running title):
//!
//! * the title's global at [`OWNER_GLOBAL`] points at the radio owner; its
//!   first word points into the title's image;
//! * owner+0x40: pointers to the 141 station objects, count at +0x840;
//!   each object's +0x360 points at its record: flag byte at +1, id at +8;
//! * a station is in the menu unless its flag byte has 0x04 (locked) or
//!   0x10 (hidden); the title counts them into owner+0x964 and rebuilds the
//!   menu's order by itself when that count changes (run 11: clearing 0x04
//!   on 914c61b6, then 0x10 on 5a9bf03c, each gave 23 stations, the second
//!   without a logo);
//! * owner+8 is the header of the array the menu takes names and logos
//!   from, by id: pointer, 16-bit count, 16-bit capacity; entries of
//!   [`ENTRY`] bytes: id, id, 64-bit logo key, 0, 0.
//!
//! On: a new array with one more entry per station (the old entries, then
//! ours: the object's id twice and the station's logo key) is given to the
//! owner, then each object's 0x10 bit is cleared. Off: the bits are set
//! again and the old array, count and capacity are given back. The title's
//! own array is never changed or freed; ours is never freed either (the
//! title may still be reading it), so each switch on costs one small block.
//!
//! With `SLOPCAST_SLOT_AUTO=1` the stations are shown by themselves
//! [`AUTO_AFTER`] after the world began (trying again every [`AUTO_EVERY`]
//! while they cannot be), and come back by themselves when the title has
//! put its own state back (a save loaded: a station hidden again or its own
//! array given back to the owner). F11 still hides them; auto leaves them
//! hidden until F11 shows them again. Another mod may have replaced the
//! array too (ViceHook's `radioStationAdd` gives the owner one with spare
//! capacity, and copies the entries it finds, ours included): a station
//! whose entry is there already keeps it ([`place`]).
//!
//! The new array must come from the title's own allocator: one of ours
//! (at 0x238_xxxx_xxxx, above every address the title's memory can have,
//! [`TITLE_HIGH`]) hid the station from the menu entirely, the same array in
//! a page of the title's range showed it with the borrowed logo (run 12).
//! Where in that range the title's heap lies differs between PCs: usually
//! 0x1_xxxx_xxxx, but 0x9_xxxx_xxxx in report SC-X46N. That allocator is the
//! calling thread's, so F11 only asks; the switch is made on the next tick
//! of the mod's native hook, on a script thread ([`tick`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::addr::Addr;

/// The title's global that points at the radio owner (resolved: RADIO_OWNER).
pub(crate) const OWNER_GLOBAL: Addr = Addr(0xab5_cdf8);
/// The calling thread's allocator, `alloc(alignment, bytes) -> memory`
/// (crates\larp-game mips.rs `alloc_aligned`), and its first bytes: it
/// swaps its arguments and jumps on.
pub(crate) const ALLOC: Addr = Addr(0x4d9_c140);
const ALLOC_ENTRY: [u8; 9] = [0x48, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0x48, 0x89, 0xc2];
/// Where the title's own memory can lie: VODKA lets Windows place it
/// anywhere from 4 GiB up to 2^40 (`address_range` in its
/// crates\larp-hle xmem.rs), so nothing narrower holds on every PC.
const TITLE_LOW: usize = 1 << 32;
const TITLE_HIGH: usize = 1 << 40;
/// Bytes per entry of the name and logo array.
const ENTRY: usize = 0x18;
/// The flag bit that keeps a station out of the menu.
const HIDDEN: u8 = 0x10;

/// A switch asked for by F11, made on the next tick.
static REQUEST: AtomicBool = AtomicBool::new(false);
/// The line the last switch wrote, for the panel.
static RESULT: Mutex<Option<String>> = Mutex::new(None);

/// How long after the world began auto shows the stations, and how often
/// it tries again or checks they are still shown.
const AUTO_AFTER: std::time::Duration = std::time::Duration::from_secs(15);
const AUTO_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// The player hid the stations with F11: auto leaves them hidden.
static MANUAL_OFF: AtomicBool = AtomicBool::new(false);
/// When auto last looked.
static AUTO_LOOKED: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// What switching on changed, to put back.
struct Applied {
    owner: usize,
    /// The records whose hidden bit was cleared, and their objects.
    records: Vec<(u32, usize)>,
    old_array: usize,
    old_counts: u32,
    new_array: usize,
    new_counts: u32,
}

static APPLIED: Mutex<Option<Applied>> = Mutex::new(None);
/// The stations whose hidden bit this mod has cleared: one of them that is
/// not hidden is ours, not the title's.
static CLEARED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// Auto's last failure: said again only when it changes.
static AUTO_FAILED: Mutex<String> = Mutex::new(String::new());

/// What showing a station takes.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// An entry of its own is added.
    Add,
    /// Its entry is in the array already.
    Keep,
    /// It is not free to take; why.
    LeaveOut(&'static str),
}

/// `flags`: its flag byte; `entry`: the logo key of the entry the array has
/// for it; `key`: ours; `cleared`: this mod has shown it before.
fn place(flags: u8, entry: Option<u64>, key: u64, cleared: bool) -> Place {
    match entry {
        Some(k) if k == key => Place::Keep,
        Some(_) => Place::LeaveOut("already has an entry"),
        None if flags & HIDDEN == 0 && !cleared => Place::LeaveOut("is not hidden"),
        None => Place::Add,
    }
}

/// Read once: [`tick`] asks on every call of the hook.
fn auto_wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SLOPCAST_SLOT_AUTO").as_deref() == Ok("1"))
}

/// The legacy station: `SLOPCAST_SLOT=<number>,<from>`. Its id is made from
/// the number, as a pack's from its `game.object`; `from` is no longer used
/// (the logo key comes from `SLOPCAST_LOGO_SWAP`).
pub fn wanted() -> Option<(u32, u32)> {
    let v = std::env::var("SLOPCAST_SLOT").ok()?;
    let (a, b) = v.split_once(',')?;
    let hex = |t: &str| u32::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok();
    Some((hex(a)?, hex(b)?))
}

/// Our stations: (object, logo key).
fn ours() -> Vec<(u32, u64)> {
    crate::radio::stations().iter().map(|s| (s.object, s.key)).collect()
}

/// Asks for the stations to be shown or hidden at the next tick (F11).
pub fn request() {
    // Hiding by hand keeps auto from showing them again.
    let on_now = APPLIED.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    MANUAL_OFF.store(on_now, Ordering::Relaxed);
    REQUEST.store(true, Ordering::Release);
}

/// How many of our stations are shown.
pub fn shown() -> usize {
    APPLIED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |a| a.records.len())
}

/// The last switch's line, once.
pub fn take_result() -> Option<String> {
    RESULT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether the owner still holds our array.
fn array_ours(a: &Applied) -> bool {
    u64_at(a.owner + 8) == Some(a.new_array as u64) && u32_at(a.owner + 0x10) == Some(a.new_counts)
}

/// On the mod's native hook (a script thread, inside a native call): makes
/// an asked-for switch, else lets auto look.
pub fn tick(image: usize) {
    if !crate::radio::ready() {
        return;
    }
    if REQUEST.swap(false, Ordering::AcqRel) {
        let line = toggle(image);
        tracing::info!("{line}");
        *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
        return;
    }
    auto(image);
}

/// Auto: shows the stations once the world has run a while, and again when
/// the title has put its own state back.
fn auto(image: usize) {
    if !auto_wanted() || MANUAL_OFF.load(Ordering::Relaxed) {
        return;
    }
    let Some(began) = crate::world::world_began_at() else { return };
    if began.elapsed() < AUTO_AFTER {
        return;
    }
    {
        let mut looked = AUTO_LOOKED.lock().unwrap_or_else(|e| e.into_inner());
        if looked.is_some_and(|t| t.elapsed() < AUTO_EVERY) {
            return;
        }
        *looked = Some(std::time::Instant::now());
    }
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = applied.as_ref() {
        if array_ours(a) {
            // Our array in place: show again any station hidden meanwhile.
            for &(object, record) in &a.records {
                if let Some([f]) = read::<1>(record + 1) {
                    if f & HIDDEN != 0 {
                        // SAFETY: the station's flag byte, found by `on`
                        // and read just above.
                        unsafe { std::ptr::write_volatile((record + 1) as *mut u8, f & !HIDDEN) };
                        tracing::info!("radio slot: auto: station {object:#010x} was hidden again; shown again");
                    }
                }
            }
            return;
        }
        // The title put its own state back (a save loaded, a reload):
        // nothing of ours to give back; switch on again below.
        tracing::info!("radio slot: auto: the title put its own radio state back; showing the stations again");
        *applied = None;
    }
    drop(applied);
    let line = format!("{} (auto)", toggle(image));
    let on = APPLIED.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    {
        // The same failure every few seconds is said once.
        let mut failed = AUTO_FAILED.lock().unwrap_or_else(|e| e.into_inner());
        if !on && *failed == line {
            return;
        }
        *failed = if on { String::new() } else { line.clone() };
    }
    tracing::info!("{line}");
    *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
}

/// Whether the title's own memory can lie at `at`.
fn in_title_range(at: usize) -> bool {
    (TITLE_LOW..TITLE_HIGH).contains(&at)
}

/// `bytes` from the title's allocator, 16-byte aligned, inside the title's
/// range; or why not.
pub(crate) fn title_alloc(image: usize, bytes: usize) -> Result<usize, String> {
    if !crate::detour::starts_as(image + ALLOC, &ALLOC_ENTRY) {
        return Err(format!("the title's allocator at title+{ALLOC:#x} does not start as expected"));
    }
    // SAFETY: the title's allocator of the calling thread (a script thread,
    // inside a native call: `tick`), with its two arguments.
    let alloc: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(image + ALLOC) };
    let at = alloc(16, bytes as u64) as usize;
    if at == 0 {
        return Err("the title's allocator gave nothing".into());
    }
    if !in_title_range(at) {
        // Not where the title's own memory is: not usable (and not ours to
        // free with another allocator); left as it is.
        return Err(format!("the title's allocator gave {at:#x}, outside its range"));
    }
    Ok(at)
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    crate::radiotable::read_into(at, &mut b).then_some(b)
}

fn u64_at(at: usize) -> Option<u64> {
    read::<8>(at).map(u64::from_le_bytes)
}

fn u32_at(at: usize) -> Option<u32> {
    read::<4>(at).map(u32::from_le_bytes)
}

/// Shows or hides the stations. Returns a line for the log and the panel.
pub fn toggle(image: usize) -> String {
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    match applied.take() {
        Some(a) => off(&a),
        None => match on(image, &ours()) {
            Ok((a, left_out)) => {
                let ids: Vec<String> = a.records.iter().map(|(o, _)| format!("{o:08x}")).collect();
                let mut line = format!(
                    "radio slot: on: {} station(s) shown ({}); array {:#x} -> {:#x}, {} -> {} entries",
                    a.records.len(),
                    ids.join(" "),
                    a.old_array,
                    a.new_array,
                    a.old_counts & 0xffff,
                    a.new_counts & 0xffff
                );
                if !left_out.is_empty() {
                    line.push_str(&format!("; left out: {}", left_out.join("; ")));
                }
                *applied = Some(a);
                line
            }
            Err(e) => format!("radio slot: {NOT_ON}{e}"),
        },
    }
}

/// Before the reason in a failed switch's line (the panel shows the reason).
pub const NOT_ON: &str = "not switched on: ";

/// The radio owner, if it is what we know.
fn owner(image: usize) -> Result<usize, String> {
    let owner = u64_at(image + OWNER_GLOBAL).ok_or("the owner global cannot be read")? as usize;
    let size = crate::radiotable::image_size(image);
    let vtable = u64_at(owner).ok_or("the owner cannot be read")? as usize;
    if vtable < image || vtable >= image + size {
        return Err(format!("the owner at {owner:#x} does not start with a pointer into the title ({vtable:#x})"));
    }
    Ok(owner)
}

/// The stations' records by id, through the owner's objects.
fn records(owner: usize) -> Result<std::collections::HashMap<u32, usize>, String> {
    let objects = u32_at(owner + 0x840).ok_or("the station count cannot be read")? as usize;
    if objects == 0 || objects > 256 {
        return Err(format!("the owner holds {objects} stations: not as expected"));
    }
    let mut records = std::collections::HashMap::new();
    for i in 0..objects {
        let object = u64_at(owner + 0x40 + i * 8).unwrap_or(0) as usize;
        let rec = if object == 0 { 0 } else { u64_at(object + 0x360).unwrap_or(0) as usize };
        if let Some(id) = (rec != 0).then(|| u32_at(rec + 8)).flatten() {
            records.insert(id, rec);
        }
    }
    Ok(records)
}

/// The ids of the title's stations, hidden ones too.
pub fn station_ids(image: usize) -> Result<Vec<u32>, String> {
    Ok(records(owner(image)?)?.into_keys().collect())
}

/// Shows `stations` (object, logo key). Also returns why any was left out.
fn on(image: usize, stations: &[(u32, u64)]) -> Result<(Applied, Vec<String>), String> {
    if stations.is_empty() {
        return Err("no stations".into());
    }
    let owner = owner(image)?;
    // The name and logo array.
    let old_array = u64_at(owner + 8).ok_or("the array header cannot be read")? as usize;
    let old_counts = u32_at(owner + 0x10).ok_or("the array header cannot be read")?;
    let (count, capacity) = ((old_counts & 0xffff) as usize, (old_counts >> 16) as usize);
    if count == 0 || count > capacity || count > 200 {
        return Err(format!("the array's count {count} and capacity {capacity} are not as expected"));
    }
    let mut entries = vec![0u8; count * ENTRY];
    for (i, chunk) in entries.chunks_exact_mut(ENTRY).enumerate() {
        chunk.copy_from_slice(&read::<ENTRY>(old_array + i * ENTRY).ok_or("the array cannot be read")?);
    }
    let id_of = |e: &[u8]| u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
    let records = records(owner)?;
    if !stations.iter().any(|(s, _)| records.contains_key(s)) {
        return Err(format!("your stations are not in the game: {}", crate::radiometa::why_missing()));
    }
    let mut left_out = Vec::new();
    let mut shown: Vec<(u32, usize, u8)> = Vec::new();
    let mut cleared = CLEARED.lock().unwrap_or_else(|e| e.into_inner());
    for &(station, key) in stations {
        let Some(&record) = records.get(&station) else {
            left_out.push(format!("{station:08x} is not in the game"));
            continue;
        };
        let Some([flags]) = read::<1>(record + 1) else {
            left_out.push(format!("{station:08x}'s record cannot be read"));
            continue;
        };
        let entry = entries.chunks_exact(ENTRY).find(|e| id_of(e) == station).map(|e| u64::from_le_bytes(e[8..16].try_into().unwrap_or([0; 8])));
        match place(flags, entry, key, cleared.contains(&station)) {
            Place::Add => {}
            Place::Keep => {
                shown.push((station, record, flags));
                continue;
            }
            Place::LeaveOut(why) => {
                left_out.push(format!("{station:08x} {why} (flag byte {flags:#04x})"));
                continue;
            }
        }
        let mut ours = [0u8; ENTRY];
        ours[0..4].copy_from_slice(&station.to_le_bytes());
        ours[4..8].copy_from_slice(&station.to_le_bytes());
        ours[8..16].copy_from_slice(&key.to_le_bytes());
        entries.extend_from_slice(&ours);
        shown.push((station, record, flags));
    }
    if shown.is_empty() {
        return Err(format!("none could be shown: {}", left_out.join("; ")));
    }
    let n = (entries.len() / ENTRY) as u32;
    let (new_array, new_counts) = if n as usize == count {
        // Every one has its entry already: the array stays.
        (old_array, old_counts)
    } else {
        // From the title's own allocator (see the top of this file).
        let block = title_alloc(image, entries.len())?;
        // SAFETY: a fresh block of `entries.len()` bytes from the title's allocator.
        unsafe { std::ptr::copy_nonoverlapping(entries.as_ptr(), block as *mut u8, entries.len()) };
        (block, n | n << 16)
    };
    // SAFETY: the owner's array header and the stations' flag bytes, all
    // read and checked above. The pointer goes first (the title still reads
    // the old count of entries from it), then count and capacity in one
    // aligned write, then the flags; each write is a single store.
    unsafe {
        std::ptr::write_volatile((owner + 8) as *mut u64, new_array as u64);
        std::ptr::write_volatile((owner + 0x10) as *mut u32, new_counts);
        for &(_, record, flags) in &shown {
            std::ptr::write_volatile((record + 1) as *mut u8, flags & !HIDDEN);
        }
    }
    let records: Vec<(u32, usize)> = shown.into_iter().map(|(s, r, _)| (s, r)).collect();
    for &(s, _) in &records {
        if !cleared.contains(&s) {
            cleared.push(s);
        }
    }
    Ok((Applied { owner, records, old_array, old_counts, new_array, new_counts }, left_out))
}

fn off(a: &Applied) -> String {
    // Only put back what is still ours.
    let ours = array_ours(a);
    // SAFETY: the same places `on` wrote, in the reverse order; the array
    // header only while it still holds what `on` put there.
    unsafe {
        for &(_, record) in &a.records {
            if let Some([f]) = read::<1>(record + 1) {
                std::ptr::write_volatile((record + 1) as *mut u8, f | HIDDEN);
            }
        }
        if ours {
            std::ptr::write_volatile((a.owner + 0x10) as *mut u32, a.old_counts);
            std::ptr::write_volatile((a.owner + 8) as *mut u64, a.old_array as u64);
        }
    }
    if ours {
        "radio slot: off: the stations are hidden again and the title's own array is back".to_owned()
    } else {
        "radio slot: off: the stations are hidden again; the array header had changed since, so it was left as the title has it".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_station_is_added_kept_or_left_out() {
        assert_eq!(place(HIDDEN, None, 7, false), Place::Add);
        // The title or another mod gave the array back without our entries,
        // but the station's bit is still as we cleared it.
        assert_eq!(place(0, None, 7, true), Place::Add);
        // Another mod copied our entry into its own array.
        assert_eq!(place(0, Some(7), 7, true), Place::Keep);
        assert_eq!(place(HIDDEN, Some(7), 7, true), Place::Keep);
        // The title's own stations are never taken.
        assert!(matches!(place(0, None, 7, false), Place::LeaveOut(_)));
        assert!(matches!(place(HIDDEN, Some(8), 7, true), Place::LeaveOut(_)));
    }

    #[test]
    fn the_title_s_heap_may_lie_anywhere_vodka_puts_it() {
        // The usual place, and the one of report SC-X46N.
        assert!(in_title_range(0x1_3864_42c0));
        assert!(in_title_range(0x9_37a6_9bc0));
        // This DLL's own heap (run 12), and 32-bit addresses.
        assert!(!in_title_range(0x238_0000_0000));
        assert!(!in_title_range(0xffff_fff0));
    }

    #[test]
    fn the_slot_setting_names_two_stations() {
        // SAFETY: tests run on their own; nothing else reads this variable.
        unsafe { std::env::set_var("SLOPCAST_SLOT", "5a9bf03c, 0xbd4f1e73") };
        assert_eq!(wanted(), Some((0x5a9b_f03c, 0xbd4f_1e73)));
        unsafe { std::env::set_var("SLOPCAST_SLOT", "5a9bf03c") };
        assert_eq!(wanted(), None);
        unsafe { std::env::remove_var("SLOPCAST_SLOT") };
    }
}
