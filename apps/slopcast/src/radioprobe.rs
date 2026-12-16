//! A probe for finding the title's radio natives (`SLOPCAST_PROBE=1`
//! in slopcast.ini). Nothing of the title's data is written or called.
//!
//! Every native handler takes the title's command lock through LOCK (the
//! method of apps\larp\src\nativetrace.rs). This detours LOCK; a call for
//! that lock counts its return address, which lies in the calling handler.
//! The handler is named by its 64-bit id, from modsig's scan of the mapped
//! image (crates\modsig\src\natives.rs).
//!
//! Output, beside slopcast.log:
//!
//! * `radio-probe.log`, once a second: natives seen for the first time
//!   (`first`), natives that were quiet for ten seconds and are called again
//!   (`woke`), and, for five seconds after a mark, natives called at least
//!   twice as often as in the ten seconds before (`rose`).
//! * F11 starts an automatic run (F11 again cancels it): after a quiet
//!   baseline the probe presses the radio keys itself (PC defaults: hold
//!   Left arrow for the station menu, and while it is held Q next, Tab
//!   previous, Shift off/on; releasing Left closes it), one step every
//!   fifteen seconds, and writes a labelled `MARK` line with each press. A
//!   panel over the game shows what it is doing. Keys are pressed only while
//!   the game's window has the focus; a step without it is skipped and
//!   logged. Shift+F11 writes a plain `MARK` line at any time. (VODKA keeps
//!   F5..F10 for its own hotkeys.)
//! * `radio-probe.counts`, every ten seconds: every native seen, with its
//!   total calls, most called first.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::overlay::{self, Band, Panel, Row, Span, Tone};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, SendInput, VK_F11,
    VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::addr::Addr;

/// The title's general lock function and the lock the handlers take
/// (crates\modsig\src\table.rs: LOCK, COMMAND_LOCK).
const LOCK: Addr = Addr(0x4b40);
const COMMAND_LOCK: Addr = Addr(0xaad_44e0);
/// LOCK's first instructions: six pushes and a `sub rsp`.
const LOCK_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28];

/// Seconds of history kept per native, for `woke` and `rose`.
const HISTORY: usize = 10;
/// Seconds after a mark during which `rose` lines are written.
const AFTER_MARK: u32 = 5;
/// A return address this far past the nearest handler start is not named.
const NEAR_HANDLER: u32 = 0x4000;

/// A key by its scan code (games read scan codes).
#[derive(Clone, Copy)]
struct Key {
    scan: u16,
    extended: bool,
}

/// The station menu shows only while Left arrow (E0 4B) is held; releasing
/// it closes the menu and keeps the station chosen.
const MENU: Key = Key { scan: 0x4b, extended: true };
const Q: Key = Key { scan: 0x10, extended: false };
const TAB: Key = Key { scan: 0x0f, extended: false };
const LEFT_SHIFT: Key = Key { scan: 0x2a, extended: false };
/// How long the menu is held, when the inner key goes down within that,
/// and how long the inner key is held.
const MENU_HOLD_MS: u64 = 1800;
const INNER_AT_MS: u64 = 700;
const INNER_MS: u64 = 120;

/// The automatic run's steps: the label written with each MARK, what the
/// panel says, and the key pressed while the menu is held (none: the menu
/// is opened and closed without a change).
const STEPS: [(&str, &str, Option<Key>); 9] = [
    ("wheel-open", "Menu open and closed, no change (hold Left)", None),
    ("wheel-open", "Menu open and closed, no change (hold Left)", None),
    ("wheel-open", "Menu open and closed, no change (hold Left)", None),
    ("station-next", "Next station (hold Left + Q)", Some(Q)),
    ("station-next", "Next station (hold Left + Q)", Some(Q)),
    ("station-next", "Next station (hold Left + Q)", Some(Q)),
    ("station-prev", "Previous station (hold Left + Tab)", Some(TAB)),
    ("radio-off", "Radio off (hold Left + Shift)", Some(LEFT_SHIFT)),
    ("radio-on", "Radio on (hold Left + Shift)", Some(LEFT_SHIFT)),
];

/// Whether the game's window has the focus: injected keys go to whatever
/// window does.
fn game_focused() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        pid == GetCurrentProcessId()
    }
}

/// Sends one key going down or up.
fn send(key: Key, up: bool) {
    let mut flags = KEYEVENTF_SCANCODE;
    if key.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: key.scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    // SAFETY: one well-formed keyboard input.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

/// Holds the station menu open, presses `inner` while it is held, then
/// releases the menu; on a thread of its own (the hold must not stall the
/// probe). Every key that goes down is released, even if the focus moved.
fn press(inner: Option<Key>) {
    let _ = std::thread::Builder::new().name("slopcast radio probe key".into()).spawn(move || {
        send(MENU, false);
        std::thread::sleep(Duration::from_millis(INNER_AT_MS));
        if let Some(k) = inner {
            send(k, false);
            std::thread::sleep(Duration::from_millis(INNER_MS));
            send(k, true);
        }
        std::thread::sleep(Duration::from_millis(MENU_HOLD_MS - INNER_AT_MS - if inner.is_some() { INNER_MS } else { 0 }));
        send(MENU, true);
    });
}
/// Quiet seconds before the first step: the baseline.
const SETTLE: u64 = 20;
/// Seconds from one step to the next: more than the ten a native must be
/// quiet to be written as `woke`.
const STEP_GAP: u64 = 15;
/// Seconds between steps of a cycle run (`SLOPCAST_CYCLE=<n>`): only
/// the station changed event matters there, not quiet natives.
const CYCLE_GAP: u64 = 5;
const CYCLE_STEP: (&str, &str, Option<Key>) = ("station-next", "Next station (hold Left + Q)", Some(Q));

/// The steps of a run: the usual nine, or with `SLOPCAST_CYCLE=<n>`,
/// `n` presses of next station (through every station and around).
fn plan() -> (Vec<(&'static str, &'static str, Option<Key>)>, u64) {
    match std::env::var("SLOPCAST_CYCLE").ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|&n| n > 0) {
        Some(n) => (vec![CYCLE_STEP; n.min(64)], CYCLE_GAP),
        None => (STEPS.to_vec(), STEP_GAP),
    }
}
/// Seconds of warning before each step.
const READY: u64 = 3;
/// Seconds the closing panel stays.
const DONE_SHOWN: u64 = 6;

const SLOTS: usize = 1 << 14;
static KEYS: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
static COUNTS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static LOCK_AT: AtomicUsize = AtomicUsize::new(0);
static IMAGE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

pub fn wanted() -> bool {
    std::env::var("SLOPCAST_PROBE").as_deref() == Ok("1")
}

/// In place of LOCK: counts the caller when the lock is the natives', then
/// goes on into LOCK with its arguments and stack as they came.
#[unsafe(naked)]
unsafe extern "C" fn hook() {
    core::arch::naked_asm!(
        "cmp rcx, qword ptr [rip + {lock}]",
        "jne 2f",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "sub rsp, 0x28",
        "mov rcx, qword ptr [rsp + 0x48]",
        "call {record}",
        "add rsp, 0x28",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "2:",
        "jmp qword ptr [rip + {original}]",
        lock = sym LOCK_AT,
        record = sym record,
        original = sym ORIGINAL,
    );
}

/// Counts the return address `ret`. Calls from outside the title (the mod's
/// own calls) are not counted.
extern "C" fn record(ret: usize) {
    let rva = ret.wrapping_sub(IMAGE.load(Ordering::Relaxed));
    if rva == 0 || rva >= IMAGE_SIZE.load(Ordering::Relaxed) {
        return;
    }
    let rva = rva as u32;
    let mut i = (rva.wrapping_mul(0x9E37_79B9) >> 18) as usize & (SLOTS - 1);
    for _ in 0..SLOTS {
        let k = KEYS[i].load(Ordering::Relaxed);
        if k == rva {
            COUNTS[i].fetch_add(1, Ordering::Relaxed);
            return;
        }
        if k == 0 {
            match KEYS[i].compare_exchange(0, rva, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => {
                    COUNTS[i].fetch_add(1, Ordering::Relaxed);
                    return;
                }
                Err(other) if other == rva => {
                    COUNTS[i].fetch_add(1, Ordering::Relaxed);
                    return;
                }
                Err(_) => {}
            }
        }
        i = (i + 1) & (SLOTS - 1);
    }
}

/// Names return addresses by the handler they lie in.
struct Names {
    /// Handler start RVA and id, sorted by RVA.
    handlers: Vec<(u32, u64)>,
    /// Function starts from the exception directory, sorted.
    functions: Vec<u32>,
}

impl Names {
    fn scan(image: usize) -> Result<(Names, usize), String> {
        // SAFETY: `image` is the title's mapped image: its headers are readable.
        let mapped = unsafe { modsig::Image::from_mapped(image as *const u8) }.map_err(|e| format!("mapped image: {e}"))?;
        let natives = modsig::natives::Natives::scan(&mapped);
        let mut handlers: Vec<(u32, u64)> = natives.by_id.iter().flat_map(|(&id, rvas)| rvas.iter().map(move |&r| (r, id))).collect();
        handlers.sort_unstable();
        Ok((Names { handlers, functions: mapped.functions.clone() }, mapped.size_of_image as usize))
    }

    /// The id of the handler `rva` lies in, and whether that is certain: the
    /// function holding `rva` is a handler. Otherwise the nearest handler
    /// start below, as a guess (a handler split into pieces).
    fn name(&self, rva: u32) -> Option<(u64, bool)> {
        let k = self.handlers.partition_point(|&(r, _)| r <= rva);
        let &(start, id) = self.handlers.get(k.checked_sub(1)?)?;
        let f = self.functions.partition_point(|&r| r <= rva);
        let holder = f.checked_sub(1).and_then(|f| self.functions.get(f)).copied();
        if holder == Some(start) {
            Some((id, true))
        } else if rva - start < NEAR_HANDLER {
            Some((id, false))
        } else {
            None
        }
    }

    fn label(&self, rva: u32) -> String {
        match self.name(rva) {
            Some((id, true)) => format!("{id:#018x} (title+{rva:#x})"),
            Some((id, false)) => format!("~{id:#018x} (title+{rva:#x}, nearest handler)"),
            None => format!("unnamed (title+{rva:#x})"),
        }
    }
}

/// Starts the probe on a thread of its own: it waits for the world, then
/// detours LOCK and writes into `dir`.
pub fn start(image: usize, dir: &Path) {
    let dir = dir.to_path_buf();
    let _ = std::thread::Builder::new().name("slopcast radio probe".into()).spawn(move || run(image, dir));
}

fn run(image: usize, dir: PathBuf) {
    while crate::world::world_began_at().is_none() {
        std::thread::sleep(Duration::from_secs(1));
    }
    let (names, size) = match Names::scan(image) {
        Ok(n) => n,
        Err(e) => {
            tracing::warn!("radio probe: {e}; off");
            return;
        }
    };
    let (lock_fn, lock) = (image + LOCK, image + COMMAND_LOCK);
    if lock_fn == 0 || lock == 0 {
        tracing::warn!("radio probe: LOCK or COMMAND_LOCK not resolved; off");
        return;
    }
    // SAFETY: LOCK_ENTRY bytes are LOCK's.
    let entry = unsafe { std::slice::from_raw_parts(lock_fn as *const u8, LOCK_ENTRY.len()) };
    if entry != LOCK_ENTRY {
        tracing::warn!("radio probe: LOCK at {lock_fn:#x} does not start as expected (another detour?); off");
        return;
    }
    IMAGE.store(image, Ordering::Relaxed);
    IMAGE_SIZE.store(size, Ordering::Relaxed);
    LOCK_AT.store(lock, Ordering::Relaxed);
    // SAFETY: LOCK's first instructions were checked above and hold no
    // relative operand; the hook keeps LOCK's arguments and stack and lives
    // as long as the process; the loader suspends the other threads while it
    // writes.
    match unsafe { crate::detour::detour_found(lock_fn, lock_fn + 0x30, hook as *const () as usize, &ORIGINAL) } {
        Ok(()) => tracing::info!("radio probe: on, {} native handlers named; F11 starts an automatic run, Shift+F11 marks; writing radio-probe.log", names.handlers.len()),
        Err(e) => {
            tracing::warn!("radio probe: LOCK not detoured: {e}; off");
            return;
        }
    }
    if crate::radioargs::wanted() {
        crate::radioargs::install(image, &names.handlers, &dir);
    }
    // The station's own parts (slot, player, logo) start from radio.rs.
    if crate::radiologo::wanted() {
        let d = dir.clone();
        let _ = std::thread::Builder::new().name("slopcast radio logo".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(30));
            crate::radiologo::search(image, &d);
        });
    }
    if crate::radiotable::wanted() {
        let d = dir.clone();
        let _ = std::thread::Builder::new().name("slopcast radio table".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(30));
            crate::radiotable::search(image, &d, "30 s after the world began");
        });
    }
    write(&names, &dir, image);
}

fn write(names: &Names, dir: &Path, image: usize) {
    let log_path = dir.join("radio-probe.log");
    let Ok(mut log) = std::fs::File::create(&log_path) else {
        tracing::warn!("radio probe: {} cannot be made", log_path.display());
        return;
    };
    let _ = writeln!(log, "# seconds since the probe began, wall clock (UTC), kind, native id (where it was called), calls");
    let _ = writeln!(log, "# kinds: first = first call seen; woke = called again after {HISTORY} s quiet; rose = at least twice its recent rate, within {AFTER_MARK} s of a MARK");
    let _ = writeln!(log, "# ~id = a guess (the call is not in a function the scan knows as a handler)");
    let started = Instant::now();
    let mut before = vec![0u64; SLOTS];
    let mut history = vec![[0u64; HISTORY]; SLOTS];
    let mut tick = 0usize;
    let mut marks = 0u32;
    let mut since_mark = u32::MAX;
    let mut key_down = false;
    let mut guided: Option<Guided> = None;
    loop {
        // A second, in steps short enough to catch a tap of F11.
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            // SAFETY: plain key state queries.
            let (down, shift) = unsafe { (GetAsyncKeyState(i32::from(VK_F11)) as u16 & 0x8000 != 0, GetAsyncKeyState(i32::from(VK_SHIFT)) as u16 & 0x8000 != 0) };
            let mut mark: Option<String> = None;
            if down && !key_down {
                if shift {
                    mark = Some(String::new());
                } else if crate::radio::wanted() {
                    // F11 is the station's switch then (radio.rs).
                } else if guided.take().is_some() {
                    let _ = writeln!(log, "{:.1} {} GUIDED cancelled", started.elapsed().as_secs_f32(), clock());
                    tracing::info!("radio probe: automatic run cancelled");
                    overlay::hide();
                } else {
                    let g = Guided::new();
                    let _ = writeln!(log, "{:.1} {} GUIDED start ({} steps, {SETTLE} s baseline, {} s apart)", started.elapsed().as_secs_f32(), clock(), g.steps.len(), g.gap);
                    tracing::info!("radio probe: automatic run started");
                    crate::radioargs::note("RUN start");
                    if crate::radiowatch::wanted() {
                        crate::radiowatch::start(image, dir);
                    }
                    guided = Some(g);
                }
            }
            key_down = down;
            if let Some(g) = guided.as_mut() {
                match g.step() {
                    GuidedEvent::Mark(label, inner) => {
                        if game_focused() {
                            press(inner);
                            mark = Some(label.to_owned());
                        } else {
                            let _ = writeln!(log, "{:.1} {} SKIPPED {label} (the game's window was not focused; no key pressed)", started.elapsed().as_secs_f32(), clock());
                            tracing::warn!("radio probe: step {label} skipped: the game's window was not focused");
                        }
                    }
                    GuidedEvent::Finished => {
                        let _ = writeln!(log, "{:.1} {} GUIDED done", started.elapsed().as_secs_f32(), clock());
                        tracing::info!("radio probe: automatic run done");
                        // No search while watchpoints are armed: its reads of
                        // the array would be hits of its own.
                        if crate::radiotable::wanted() && !crate::radiowatch::wanted() {
                            let d = dir.to_path_buf();
                            let _ = std::thread::Builder::new().name("slopcast radio table".into()).spawn(move || crate::radiotable::search(image, &d, "after the automatic run"));
                        }
                        guided = None;
                        overlay::hide();
                    }
                    GuidedEvent::Nothing => {}
                }
            }
            if let Some(label) = mark {
                marks += 1;
                since_mark = 0;
                let _ = writeln!(log, "{:.1} {} MARK {marks} {label}", started.elapsed().as_secs_f32(), clock());
                crate::radioargs::note(&format!("MARK {marks} {label}"));
                tracing::info!("radio probe: mark {marks} {label}");
            }
        }
        let secs = started.elapsed().as_secs();
        let now = clock();
        let slot = tick % HISTORY;
        for i in 0..SLOTS {
            let rva = KEYS[i].load(Ordering::Relaxed);
            if rva == 0 {
                continue;
            }
            let count = COUNTS[i].load(Ordering::Relaxed);
            let delta = count - before[i];
            let recent: u64 = history[i].iter().sum();
            if delta > 0 {
                if before[i] == 0 {
                    let _ = writeln!(log, "{secs} {now} first {} {count}", names.label(rva));
                } else if recent == 0 && tick >= HISTORY {
                    let _ = writeln!(log, "{secs} {now} woke {} +{delta}", names.label(rva));
                } else if since_mark < AFTER_MARK && delta * HISTORY as u64 >= 2 * recent.max(1) {
                    let _ = writeln!(log, "{secs} {now} rose {} +{delta} (was {:.1}/s)", names.label(rva), recent as f32 / HISTORY as f32);
                }
            }
            history[i][slot] = delta;
            before[i] = count;
        }
        let _ = log.flush();
        since_mark = since_mark.saturating_add(1);
        tick += 1;
        if tick % 10 == 0 {
            write_counts(names, &dir.join("radio-probe.counts"));
        }
    }
}

enum GuidedEvent {
    Nothing,
    /// A step's NOW: press the keys and write a mark with this label.
    Mark(&'static str, Option<Key>),
    Finished,
}

/// The automatic run: a timetable from its start, and the panel showing it.
struct Guided {
    started: Instant,
    /// The next step whose mark is still to be written.
    next: usize,
    /// The panel's text as last shown, and when (re-shown each second, in
    /// case something else replaced it).
    shown: (String, Option<Instant>),
    steps: Vec<(&'static str, &'static str, Option<Key>)>,
    /// Seconds from one step to the next.
    gap: u64,
}

impl Guided {
    fn new() -> Guided {
        let (steps, gap) = plan();
        Guided { started: Instant::now(), next: 0, shown: (String::new(), None), steps, gap }
    }

    /// When step `k`'s NOW comes, in seconds from the start.
    fn at(&self, k: usize) -> u64 {
        SETTLE + k as u64 * self.gap
    }

    /// Advances the run and keeps the panel current; called every 50 ms.
    fn step(&mut self) -> GuidedEvent {
        let elapsed = self.started.elapsed();
        let secs = elapsed.as_secs();
        let mut event = GuidedEvent::Nothing;
        if self.next < self.steps.len() && secs >= self.at(self.next) {
            event = GuidedEvent::Mark(self.steps[self.next].0, self.steps[self.next].2);
            self.next += 1;
        }
        let end = self.at(self.steps.len() - 1) + self.gap;
        if secs >= end + DONE_SHOWN {
            return GuidedEvent::Finished;
        }
        let total = self.steps.len();
        let (title, line, when, tone) = if secs >= end {
            ("Radio probe: done".to_owned(), "All steps done. The results are in radio-probe.log.".to_owned(), String::new(), Tone::Now)
        } else if self.next == 0 && secs + READY < self.at(0) {
            ("Radio probe: baseline".to_owned(), "Stay parked. Hands off keyboard and mouse.".to_owned(), format!("Step 1 in {} s", self.at(0) - secs), Tone::Dim)
        } else {
            // The coming step while within READY of it, else the one just done.
            let coming = (self.next < total && secs + READY >= self.at(self.next)).then_some(self.next);
            match coming {
                Some(k) => (format!("Radio probe: step {} of {total}", k + 1), self.steps[k].1.to_owned(), format!("Pressing in {} s", self.at(k) - secs), Tone::Later),
                None => {
                    let k = self.next - 1;
                    let since = secs - self.at(k);
                    if since < READY {
                        (format!("Radio probe: step {} of {total}", k + 1), self.steps[k].1.to_owned(), "Pressing now".to_owned(), Tone::Now)
                    } else {
                        let next = if self.next < total { format!("Next step in {} s", self.at(self.next) - secs) } else { format!("Finishing in {} s", end - secs) };
                        (format!("Radio probe: step {} of {total} done", k + 1), "Hands off keyboard and mouse.".to_owned(), next, Tone::Dim)
                    }
                }
            }
        };
        let text = format!("{title}|{line}|{when}");
        let stale = self.shown.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if text != self.shown.0 || stale {
            let span = |text: String, tone: Tone| Span { column: 1, text, tone };
            let mut rows = vec![Row { band: Band::Title, spans: vec![span(title, Tone::Heading)] }, Row { band: Band::Plain, spans: vec![span(line, Tone::Text)] }];
            if !when.is_empty() {
                rows.push(Row { band: Band::Plain, spans: vec![span(when, tone)] });
            }
            overlay::show(Panel { columns: 54, rows });
            self.shown = (text, Some(Instant::now()));
        }
        event
    }
}

fn write_counts(names: &Names, path: &Path) {
    let mut all: Vec<(u64, u32)> = (0..SLOTS)
        .filter_map(|i| {
            let rva = KEYS[i].load(Ordering::Relaxed);
            (rva != 0).then(|| (COUNTS[i].load(Ordering::Relaxed), rva))
        })
        .collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    let mut text = String::from("# calls so far, native id (where it was called)\n");
    for (count, rva) in all {
        text.push_str(&format!("{count} {}\n", names.label(rva)));
    }
    let _ = std::fs::write(path, text);
}

/// The wall clock as HH:MM:SS (UTC), for matching lines to what was done.
fn clock() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{:02}:{:02}:{:02}Z", s / 3600 % 24, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        // Handlers at 0x1000 and 0x3000; a non-handler function at 0x2000;
        // a piece of the 0x3000 handler listed on its own at 0x3800.
        Names { handlers: vec![(0x1000, 0xaa), (0x3000, 0xbb)], functions: vec![0x1000, 0x2000, 0x3000, 0x3800, 0x9000] }
    }

    #[test]
    fn a_call_inside_a_handler_is_certain() {
        assert_eq!(names().name(0x1040), Some((0xaa, true)));
        assert_eq!(names().name(0x3000), Some((0xbb, true)));
    }

    #[test]
    fn a_call_in_another_function_is_a_guess_or_unnamed() {
        // In the non-handler at 0x2000: the handler below is near, a guess.
        assert_eq!(names().name(0x2010), Some((0xaa, false)));
        // In the handler's own piece at 0x3800.
        assert_eq!(names().name(0x3810), Some((0xbb, false)));
        // Far past any handler.
        assert_eq!(names().name(0x9010), None);
        // Before every handler.
        assert_eq!(names().name(0x0800), None);
    }
}

#[cfg(test)]
mod guided_tests {
    use super::*;

    #[test]
    fn steps_come_after_the_baseline_and_end_before_the_closing_panel() {
        let g = Guided::new();
        assert_eq!(g.at(0), SETTLE);
        assert_eq!(g.at(STEPS.len() - 1), SETTLE + (STEPS.len() as u64 - 1) * STEP_GAP);
        // A cycle run's chord ends well before its next step too.
        assert!(MENU_HOLD_MS < CYCLE_GAP * 1000 / 2);
        // Each step leaves more than the ten quiet seconds `woke` needs.
        assert!(STEP_GAP > HISTORY as u64);
        assert!(READY < STEP_GAP);
        // The inner key goes down and up while the menu is still held.
        assert!(INNER_AT_MS + INNER_MS < MENU_HOLD_MS);
        // The whole chord is over well before the next step.
        assert!(MENU_HOLD_MS < STEP_GAP * 1000 / 2);
    }
}
