//! The mod's addresses in the running title, from the resolver (crates\modsig).
//!
//! The mod's source keeps its image offsets as constants of type [`Addr`]:
//! the RVA each had in build 1794606036, used only as a key. `image + X`
//! goes through `impl Add<Addr> for usize`, which gives the resolved address
//! of that entry in the image actually loaded. With resolution off (tests
//! only), every key is used as an RVA as before, and the log counts those
//! uses.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// An image offset of the title, named by its RVA in build 1794606036.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Addr(pub usize);

impl std::ops::Add<Addr> for usize {
    type Output = usize;
    fn add(self, a: Addr) -> usize {
        at(self, a)
    }
}

/// The distance between two keys (a block of globals read in one piece,
/// garages.rs).
impl std::ops::Sub for Addr {
    type Output = usize;
    fn sub(self, other: Addr) -> usize {
        self.0 - other.0
    }
}

impl std::fmt::LowerHex for Addr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::LowerHex::fmt(&self.0, f)
    }
}

/// The parts of the mod that cannot run without all of their entries
/// (`base`: the script-thread hook and the world watch; `radio`: the
/// stations). A missing entry of another group (the research probe's) is
/// logged and its use refused (address 0) where it comes.
pub const CORE: [&str; 2] = ["base", "radio"];

struct Table {
    /// legacy RVA -> (entry index, resolved RVA)
    map: HashMap<usize, (usize, usize)>,
    used: Vec<AtomicBool>,
}

/// `None` inside: resolution off (the keys are used as RVAs).
static TABLE: OnceLock<Option<Table>> = OnceLock::new();
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Keys used as RVAs: resolution off, or a use before `init`.
static LEGACY_USES: AtomicU64 = AtomicU64::new(0);

/// The address of `a` in the image at `image`; 0 when the resolver did not
/// find it (callers refuse a 0: `hook::call` returns zeros).
pub fn at(image: usize, a: Addr) -> usize {
    match TABLE.get() {
        Some(Some(t)) => match t.map.get(&a.0) {
            Some(&(i, rva)) => {
                if !t.used[i].load(Ordering::Relaxed) {
                    t.used[i].store(true, Ordering::Relaxed);
                }
                image + rva
            }
            None => {
                if MISSES.fetch_add(1, Ordering::Relaxed) < 8 {
                    tracing::warn!("addr: title+{:#x} (build 1794606036's key) was not resolved: refused", a.0);
                }
                0
            }
        },
        _ => {
            LEGACY_USES.fetch_add(1, Ordering::Relaxed);
            image + a.0
        }
    }
}

/// Whether the resolver gives the addresses (and it found every core entry).
pub fn resolving() -> bool {
    matches!(TABLE.get(), Some(Some(_)))
}

/// Resolves the mod's list once for the image mapped at `image`, from the
/// title's file at `file` when given (the bytes before any patch), else
/// from the mapped image. `on`: resolution wanted. An error means a core
/// entry is missing: the mod must not start.
pub fn init(image: usize, file: Option<&Path>, on: bool) -> Result<(), String> {
    if TABLE.get().is_some() {
        return if resolving() || !on { Ok(()) } else { Err("resolution failed earlier".into()) };
    }
    if !on {
        let _ = TABLE.set(None);
        tracing::info!("addr: resolution off (tests only): build 1794606036's offsets are used as they are");
        return Ok(());
    }
    let started = std::time::Instant::now();
    // SAFETY: `image` is the title's mapped image: its headers are readable.
    let mapped = unsafe { modsig::Image::from_mapped(image as *const u8) }.map_err(|e| format!("mapped image: {e}"))?;
    let bytes = file.and_then(|f| std::fs::read(f).ok());
    let from_file = bytes.as_deref().and_then(|b| modsig::Image::from_file(b).ok()).filter(|i| i.timestamp == mapped.timestamp && i.size_of_image == mapped.size_of_image);
    let (report, source) = match &from_file {
        Some(i) => (modsig::resolve_all(i), "the title's file"),
        None => (modsig::resolve_all(&mapped), "the mapped image"),
    };
    tracing::info!(
        "addr: {} of {} entries found in {source} (time stamp {:#x}, {} native handlers) in {} ms",
        report.found(),
        report.entries.len(),
        report.timestamp,
        report.handlers,
        started.elapsed().as_millis()
    );
    let mut differ = 0;
    for r in &report.entries {
        match &r.result {
            Err(m) => tracing::warn!("addr: {} ({}) {m}", r.entry.name, r.entry.group),
            Ok(rva) if *rva != r.entry.legacy => differ += 1,
            Ok(_) => {}
        }
    }
    if differ > 0 {
        tracing::info!("addr: {differ} entries sit elsewhere than in build 1794606036");
    }
    let refused: Vec<&str> = report.refused_groups().into_iter().filter(|g| CORE.contains(g)).collect();
    if !refused.is_empty() {
        let _ = TABLE.set(None);
        return Err(format!("entries of {} not found in this build", refused.join(", ")));
    }
    let map = report.entries.iter().enumerate().filter_map(|(i, r)| r.result.as_ref().ok().map(|&rva| (r.entry.legacy as usize, (i, rva as usize)))).collect();
    let used = report.entries.iter().map(|_| AtomicBool::new(false)).collect();
    let _ = TABLE.set(Some(Table { map, used }));
    Ok(())
}

/// The mod's own tick, run on every call of the hook (`front.rs` `dll_tick`).
static TICK: OnceLock<fn(usize, usize)> = OnceLock::new();

/// Sets the mod's tick: once, before the hook is installed.
pub fn set_tick(tick: fn(usize, usize)) {
    let _ = TICK.set(tick);
}

/// Each call of the PLAYER_PED_ID hook (`image`, the handler's original):
/// the summary line once a minute, and the mod's own tick.
pub fn tick(image: usize, original: usize) {
    static STARTED: OnceLock<std::time::Instant> = OnceLock::new();
    static NEXT_MS: AtomicU64 = AtomicU64::new(30_000);
    let now = STARTED.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    if now >= NEXT_MS.load(Ordering::Relaxed) {
        NEXT_MS.store(now + 60_000, Ordering::Relaxed);
        tracing::info!("addr: {}", summary());
    }
    if let Some(f) = TICK.get() {
        f(image, original);
    }
}

/// One line for the log: how many entries were used and how.
pub fn summary() -> String {
    let legacy = LEGACY_USES.load(Ordering::Relaxed);
    let misses = MISSES.load(Ordering::Relaxed);
    match TABLE.get() {
        Some(Some(t)) => {
            let used = t.used.iter().filter(|u| u.load(Ordering::Relaxed)).count();
            format!("{used} distinct addresses used, every one from the resolver; {legacy} hard-coded offsets used as addresses; {misses} refused")
        }
        _ => format!("resolution off: {legacy} uses of build 1794606036's offsets"),
    }
}
