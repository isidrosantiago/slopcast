//! The mouse in the radio wheel. larp gives the mouse to a menu only while
//! its stick key (Alt) is held, so while the wheel is open this follows the
//! mouse itself: moving it moves a point round the wheel's middle, and the
//! scroll wheel presses the up and down arrows (larp's d-pad), which change
//! between the radio's pages. The hook is there only while the wheel is.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, MSG, MSLLHOOKSTRUCT, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

/// How far the mouse goes from the middle to the edge, in pixels: less turns
/// faster, more is finer. `SLOPCAST_WHEEL_MOUSE` in the ini changes it.
const RADIUS: f32 = 90.0;
/// How far out, of that, it starts to point at a station: small, or crossing
/// the wheel feels late.
const POINTS_FROM: f32 = 0.25;
/// The wheel is closed when it was not updated for this long (ms).
const CLOSED: u64 = 150;
/// How long an arrow is held, and then left up, so that the title sees each.
const KEY_DOWN: u64 = 70;
const KEY_UP: u64 = 50;
/// The arrows' scan codes (extended).
const UP: u16 = 0x48;
const DOWN: u16 = 0x50;

/// When the wheel was last updated.
static OPEN_AT: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Scroll not yet turned into arrows; up is positive, 120 a notch.
static SCROLLED: AtomicI32 = AtomicI32::new(0);
static POINT_AT: Mutex<Point> = Mutex::new(Point { at: [0.0; 2], moved: false });

/// The mouse's point: from the wheel's middle, at most one away, y down.
struct Point {
    at: [f32; 2],
    moved: bool,
}

impl Point {
    fn move_by(&mut self, x: i32, y: i32, radius: f32) {
        let to = [self.at[0] + x as f32 / radius, self.at[1] + y as f32 / radius];
        let far = to[0].hypot(to[1]).max(1.0);
        self.at = [to[0] / far, to[1] / far];
        self.moved = true;
    }
}

fn radius() -> f32 {
    static SET: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SET.get_or_init(|| radius_from(std::env::var("SLOPCAST_WHEEL_MOUSE").ok().as_deref()))
}

fn radius_from(set: Option<&str>) -> f32 {
    set.and_then(|s| s.trim().parse().ok()).filter(|r: &f32| r.is_finite()).map_or(RADIUS, |r| r.clamp(20.0, 600.0))
}

fn point() -> std::sync::MutexGuard<'static, Point> {
    POINT_AT.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    // SAFETY: a plain query.
    unsafe { GetTickCount64() }
}

/// The wheel is open: called on each of its updates.
pub fn open() {
    OPEN_AT.store(now(), Ordering::Release);
    if focused() && !RUNNING.swap(true, Ordering::AcqRel) && std::thread::Builder::new().name("slopcast radio mouse".into()).spawn(follow).is_err() {
        RUNNING.store(false, Ordering::Release);
    }
}

/// Where the mouse is, if it moved since the last call and is not near the
/// middle.
pub fn moved() -> Option<[f32; 2]> {
    let mut p = point();
    (std::mem::take(&mut p.moved) && p.at[0].hypot(p.at[1]) >= POINTS_FROM).then_some(p.at)
}

/// The stick points here now: the mouse goes on from there.
pub fn set(to: [f32; 2]) {
    let mut p = point();
    p.at = to;
    p.moved = false;
}

/// Whether the game's window has the focus: keys go to whatever window does.
fn focused() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        !window.is_null() && GetWindowThreadProcessId(window, &mut process) != 0 && process == GetCurrentProcessId()
    }
}

/// Follows the mouse until the wheel is closed or the game loses the focus.
fn follow() {
    set([0.0; 2]);
    SCROLLED.store(0, Ordering::Relaxed);
    // SAFETY: a hook with this module's function, removed on this thread
    // before it ends; the thread takes its messages, which the hook needs.
    unsafe {
        let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), GetModuleHandleW(std::ptr::null()), 0);
        if hook.is_null() {
            tracing::warn!("radio wheel: the mouse cannot be followed: {}", std::io::Error::last_os_error());
        }
        let mut held: Option<u16> = None;
        let mut next = 0;
        while now().saturating_sub(OPEN_AT.load(Ordering::Acquire)) < CLOSED && focused() {
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 10, QS_ALLINPUT);
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {}
            if now() < next {
                continue;
            }
            if let Some(key) = held.take() {
                arrow(key, true);
                next = now() + KEY_UP;
            } else if let Some(key) = notch(&SCROLLED) {
                arrow(key, false);
                held = Some(key);
                next = now() + KEY_DOWN;
            }
        }
        if let Some(key) = held {
            arrow(key, true);
        }
        if !hook.is_null() {
            UnhookWindowsHookEx(hook);
        }
    }
    RUNNING.store(false, Ordering::Release);
}

/// The arrow for one notch of the scroll; a fast spin is one page, not many.
fn notch(scrolled: &AtomicI32) -> Option<u16> {
    let by = scrolled.load(Ordering::Relaxed);
    if by.abs() < 120 {
        return None;
    }
    scrolled.store(0, Ordering::Relaxed);
    Some(if by > 0 { UP } else { DOWN })
}

fn arrow(scan: u16, up: bool) {
    let flags = KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | if up { KEYEVENTF_KEYUP } else { 0 };
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    // SAFETY: one well-formed keyboard input.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
}

/// Sees every mouse message before the cursor moves, and lets it through.
unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    // SAFETY: for a code of 0 `data` is the mouse's structure.
    unsafe {
        if code == 0 {
            let mouse = &*(data as *const MSLLHOOKSTRUCT);
            match message as u32 {
                WM_MOUSEMOVE => {
                    // Where it would go, from where it still is: right also
                    // for a cursor the game keeps in one place.
                    let mut from = POINT { x: 0, y: 0 };
                    // Windows runs a hook at the process's scale (larp's is
                    // none), whatever its thread's: on a scaled screen the
                    // cursor would not be in the message's real pixels.
                    let scale = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let known = GetCursorPos(&mut from) != 0;
                    SetThreadDpiAwarenessContext(scale);
                    if known && (mouse.pt.x, mouse.pt.y) != (from.x, from.y) {
                        point().move_by(mouse.pt.x - from.x, mouse.pt.y - from.y, radius());
                    }
                }
                WM_MOUSEWHEEL => {
                    SCROLLED.fetch_add((mouse.mouseData >> 16) as i16 as i32, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, message, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_point_follows_the_mouse_inside_the_circle() {
        let mut p = Point { at: [0.0; 2], moved: false };
        p.move_by(75, 0, 150.0);
        assert_eq!((p.at, p.moved), ([0.5, 0.0], true));
        p.move_by(1000, 0, 150.0);
        assert_eq!(p.at, [1.0, 0.0]);
        p.move_by(-150, -150, 150.0);
        assert_eq!(p.at, [0.0, -1.0]);
    }

    #[test]
    fn the_speed_can_be_set() {
        assert_eq!(radius_from(None), RADIUS);
        assert_eq!(radius_from(Some(" 120 ")), 120.0);
        assert_eq!((radius_from(Some("fast")), radius_from(Some("NaN")), radius_from(Some("0"))), (RADIUS, RADIUS, 20.0));
    }

    #[test]
    fn a_notch_is_one_arrow() {
        let s = AtomicI32::new(60);
        assert_eq!(notch(&s), None);
        s.store(360, Ordering::Relaxed);
        assert_eq!((notch(&s), notch(&s)), (Some(UP), None));
        s.store(-120, Ordering::Relaxed);
        assert_eq!(notch(&s), Some(DOWN));
    }

    /// Watches the owner's own mouse for 30 s; move it all ways meanwhile.
    #[test]
    #[ignore = "needs someone to move the mouse"]
    fn the_real_mouse_goes_all_ways() {
        use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetProcessDpiAwarenessContext};
        // SAFETY: as larp is; then a hook as `follow` sets it.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), GetModuleHandleW(std::ptr::null()), 0);
            assert!(!hook.is_null());
            let (end, mut ways) = (now() + 30_000, [0; 4]);
            while now() < end {
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 10, QS_ALLINPUT);
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {}
                if let Some([x, y]) = moved() {
                    for (way, on) in ways.iter_mut().zip([x < -0.05, x > 0.05, y < -0.05, y > 0.05]) {
                        *way += on as u32;
                    }
                }
            }
            UnhookWindowsHookEx(hook);
            println!("left, right, up, down of the middle: {ways:?}");
            assert!(ways.iter().all(|w| *w > 0), "{ways:?}");
        }
    }
}
