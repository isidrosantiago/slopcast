//! Shift+F11: a small window over the game where the player picks how the
//! car's radio shows the stations: the game's own list, or the wheel
//! ([`crate::radiowheel`]). The choice is the ini's `SLOPCAST_WHEEL` line.
//! The menu has both, and shows the picked one from its next opening.
//!
//! The window takes the focus, but the loader reads the keyboard and the
//! mouse whoever has it (the left arrow is the pad's, which changes the
//! station). So the window's keys and the left button are kept from everyone
//! while it is open ([`Keep`]).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, ClientToScreen, FW_NORMAL, FW_SEMIBOLD, GdiFlush, SetBkMode, SetTextColor, TRANSPARENT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_DOWN, VK_ESCAPE, VK_F11, VK_LBUTTON, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetForegroundWindow, IDC_ARROW, LoadCursorW, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOW, SetForegroundWindow, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, MsgWaitForMultipleObjects, QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_SYSKEYUP,
};

use crate::notice::{Bitmap, Colour, GREY, Kind, LIME, Notice, PANEL, TEXT, TEXT_2, Text, mix, over};

/// The setting's line in `slopcast.ini`.
const SETTING: &str = "SLOPCAST_WHEEL";

/// Sizes for a game window 1080 pixels high, as notice.rs's.
const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 356.0;
const CORNER: f32 = 16.0;
const MARGIN: f32 = 28.0;
const CARD_TOP: f32 = 96.0;
const CARD_WIDTH: f32 = 244.0;
const CARD_HEIGHT: f32 = 178.0;
const CARD_CORNER: f32 = 10.0;
/// The middle of a card's picture, from the card's top.
const PICTURE: f32 = 62.0;
const SURFACE: Colour = [35.0, 44.0, 59.0];
/// The dot of a station in the pictures.
const DOT: Colour = [135.0, 148.0, 166.0];

/// Whether the wheel is what the ini asks for (else the list).
static WHEEL: AtomicBool = AtomicBool::new(false);

/// Watches for Shift+F11 from now on.
pub fn start() {
    WHEEL.store(crate::radiowheel::wanted(), Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("slopcast radio view".into()).spawn(|| {
        // Real pixels on this thread, as the overlay's.
        // SAFETY: a plain call for this thread, before it makes a window.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let mut was = true;
        loop {
            std::thread::sleep(Duration::from_millis(40));
            let asked = down(VK_F11) && down(VK_SHIFT);
            if asked && !was && let Some(game) = crate::overlay::in_front() {
                ask(game);
                // Neither the keys that closed it nor these open it again.
                while down(VK_F11) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            was = asked;
        }
    });
}

fn down(key: u16) -> bool {
    // SAFETY: a plain key state query.
    unsafe { GetAsyncKeyState(i32::from(key)) as u16 & 0x8000 != 0 }
}

/// The keys the window is used with.
const KEYS: [u16; 8] = [VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN, VK_RETURN, VK_ESCAPE, VK_F11, VK_LBUTTON];
/// Which of them are down and kept from the rest of the system, which then
/// has them as up.
static KEPT: [AtomicBool; KEYS.len()] = [const { AtomicBool::new(false) }; KEYS.len()];
/// The window is closing: only what is already kept is.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// Whether a key's event is kept, `was` whether the key's last one was,
/// `held` whether the system has it as down: a key pressed before the window
/// opened is let go of as usual, or the game would have it stuck.
fn keep(goes_down: bool, was: bool, held: bool, closing: bool) -> bool {
    was || goes_down && !held && !closing
}

fn keeps(key: u16, goes_down: bool) -> bool {
    let Some(i) = KEYS.iter().position(|k| *k == key) else { return false };
    let kept = keep(goes_down, KEPT[i].load(Ordering::Relaxed), down(key), CLOSING.load(Ordering::Relaxed));
    KEPT[i].store(kept && goes_down, Ordering::Relaxed);
    kept
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the system's own arguments for this hook.
    unsafe {
        if code >= 0 && keeps((*(l as *const KBDLLHOOKSTRUCT)).vkCode as u16, w as u32 != WM_KEYUP && w as u32 != WM_SYSKEYUP) {
            return 1;
        }
        CallNextHookEx(std::ptr::null_mut(), code, w, l)
    }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let button = w as u32;
    if code >= 0 && (button == WM_LBUTTONDOWN || button == WM_LBUTTONUP) && keeps(VK_LBUTTON, button == WM_LBUTTONDOWN) {
        return 1;
    }
    // SAFETY: as above.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
}

/// Keeps [`KEYS`] from the game while it lives. Its thread must take its
/// messages ([`turn`]), or all input waits for it.
struct Keep([HHOOK; 2]);

impl Keep {
    fn new() -> Self {
        CLOSING.store(false, Ordering::Relaxed);
        KEPT.iter().for_each(|k| k.store(false, Ordering::Relaxed));
        // SAFETY: hooks with this module's functions, removed in `drop`.
        let hooks = unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            [SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0), SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0)]
        };
        if hooks.iter().any(|h| h.is_null()) {
            tracing::warn!("radio view: the game may see the window's keys: {}", std::io::Error::last_os_error());
        }
        Keep(hooks)
    }
}

impl Drop for Keep {
    fn drop(&mut self) {
        // A key still down would repeat, and that the game would see.
        CLOSING.store(true, Ordering::Relaxed);
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(2) && KEPT.iter().any(|k| k.load(Ordering::Relaxed)) {
            turn();
        }
        for hook in self.0.into_iter().filter(|h| !h.is_null()) {
            // SAFETY: set in `new`, on this thread.
            unsafe { UnhookWindowsHookEx(hook) };
        }
    }
}

/// Up to 10 ms of this thread's messages; the hooks run in here.
fn turn() {
    // SAFETY: this thread's own messages.
    unsafe {
        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 10, QS_ALLINPUT);
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&message);
        }
    }
}

/// Shows the window over `game`, and saves what the player picks.
fn ask(game: HWND) {
    let now = WHEEL.load(Ordering::Relaxed);
    let Some(wheel) = pick(game, now) else { return };
    if wheel == now {
        return;
    }
    let saved = crate::front::ini_path().ok_or_else(|| "no settings file".to_owned()).and_then(|p| save(p, wheel).map_err(|e| e.to_string()));
    let name = if wheel { "Radio wheel" } else { "Radio list" };
    let live = crate::radiowheel::set(wheel);
    WHEEL.store(wheel, Ordering::Relaxed);
    crate::overlay::notify(match saved {
        Ok(()) => {
            tracing::info!("radio view: {name}{}", if live { "" } else { " from the next start" });
            let note = if live { "Open the radio menu to see it" } else { "Restart the game to see it" };
            Notice { kind: Kind::On, state: name.into(), notes: vec![note.into()] }
        }
        Err(e) => {
            tracing::warn!("radio view: not saved: {e}");
            Notice { kind: Kind::Failed, state: "Can't save your choice".into(), notes: vec![e] }
        }
    });
}

/// Writes the choice into the ini, whole or not at all.
fn save(ini: &Path, wheel: bool) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(ini) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let new = ini.with_extension("ini.new");
    std::fs::write(&new, with_setting(&text, SETTING, if wheel { "1" } else { "0" }))?;
    std::fs::rename(&new, ini)
}

/// `text` with `name` set to `value`, and every other line as it was.
fn with_setting(text: &str, name: &str, value: &str) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    let mut set = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let (said, comment) = body.find('#').map_or((body, ""), |i| body.split_at(i));
        if said.split_once('=').is_some_and(|(k, _)| k.trim() == name) {
            // The last line of a name counts: one is enough.
            if !set {
                out += &format!("{name}={value}{}{comment}{end}", if comment.is_empty() { "" } else { " " });
            }
            set = true;
        } else {
            out += line;
        }
    }
    if !set {
        if !out.is_empty() && !out.ends_with('\n') {
            out += end;
        }
        out += &format!("{name}={value}{end}");
    }
    out
}

unsafe extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    const WM_CLOSE: u32 = 0x0010;
    if message == WM_CLOSE {
        return 0;
    }
    // SAFETY: the default handling of our own window's messages.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// The window: whether the wheel was picked; `None` when it was closed.
fn pick(game: HWND, now: bool) -> Option<bool> {
    let class: Vec<u16> = "slopcast-radio-view\0".encode_utf16().collect();
    // SAFETY: a window of our own, used and destroyed on this thread; plain
    // queries of the game's.
    unsafe {
        let (mut area, mut corner): (RECT, POINT) = (std::mem::zeroed(), std::mem::zeroed());
        if GetClientRect(game, &mut area) == 0 || ClientToScreen(game, &mut corner) == 0 || area.bottom < 200 {
            return None;
        }
        let scale = (area.bottom as f32 / 1080.0).min(area.right as f32 / (WIDTH + 40.0)).clamp(0.5, 4.0);
        let mut size = SIZE { cx: (WIDTH * scale) as i32, cy: (HEIGHT * scale) as i32 };
        let mut at = POINT { x: corner.x + (area.right - size.cx) / 2, y: corner.y + (area.bottom - size.cy) / 2 };
        let module = GetModuleHandleW(std::ptr::null());
        let kind = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module, hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&kind); // again after the first time: refused, and there
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP,
            at.x, at.y, size.cx, size.cy, std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null(),
        );
        if window.is_null() {
            tracing::warn!("radio view: no window could be made");
            return None;
        }
        let draw = |chosen: bool, at: &mut POINT, size: &mut SIZE| {
            let Some(picture) = paint(scale, chosen, now) else { return };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(window, std::ptr::null_mut(), at, size, picture.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA);
        };
        let mut chosen = now;
        draw(chosen, &mut at, &mut size);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);

        // What is held already is not for us: the F11 that opened it.
        let mut held = KEYS.map(down);
        let keep = Keep::new();
        let mut pressed = [false; KEYS.len()];
        let mut mouse = POINT { x: i32::MIN, y: 0 };
        let opened = std::time::Instant::now();
        let answer = 'open: loop {
            turn();
            // It takes a moment to get the focus; to lose it is to close it.
            if opened.elapsed() > Duration::from_millis(400) && GetForegroundWindow() != window {
                break None;
            }
            // The game may have kept the cursor to its own window.
            ClipCursor(std::ptr::null());
            let before = chosen;
            let mut cursor: POINT = std::mem::zeroed();
            GetCursorPos(&mut cursor);
            let over = card_at((cursor.x - at.x) as f32 / scale, (cursor.y - at.y) as f32 / scale);
            if (cursor.x, cursor.y) != (mouse.x, mouse.y) {
                if mouse.x != i32::MIN && let Some(card) = over {
                    chosen = card;
                }
                mouse = cursor;
            }
            for (i, key) in KEYS.into_iter().enumerate() {
                let is = KEPT[i].load(Ordering::Relaxed) || down(key);
                if is && !held[i] {
                    pressed[i] = true;
                    match key {
                        VK_LEFT | VK_UP => chosen = false,
                        VK_RIGHT | VK_DOWN => chosen = true,
                        VK_LBUTTON => pressed[i] = over.is_some(),
                        _ => {}
                    }
                }
                // On its way up: a key still down would be the game's next.
                if !is && std::mem::take(&mut pressed[i]) {
                    match key {
                        VK_RETURN => break 'open Some(chosen),
                        VK_LBUTTON if over.is_some() => break 'open over,
                        VK_ESCAPE | VK_F11 => break 'open None,
                        _ => {}
                    }
                }
                held[i] = is;
            }
            if chosen != before {
                draw(chosen, &mut at, &mut size);
            }
        };
        if GetForegroundWindow() == window {
            SetForegroundWindow(game);
        }
        DestroyWindow(window);
        drop(keep);
        answer
    }
}

fn card_left(wheel: bool) -> f32 {
    if wheel { WIDTH - MARGIN - CARD_WIDTH } else { MARGIN }
}

/// The card at a place in the window: the wheel's, or the list's.
fn card_at(x: f32, y: f32) -> Option<bool> {
    [false, true].into_iter().find(|&w| (card_left(w)..card_left(w) + CARD_WIDTH).contains(&x) && (CARD_TOP..CARD_TOP + CARD_HEIGHT).contains(&y))
}

/// The distance to a rectangle with round corners; negative inside.
fn rounded(x: f32, y: f32, [left, top, width, height]: [f32; 4], corner: f32) -> f32 {
    let dx = (x - left - width / 2.0).abs() - width / 2.0 + corner;
    let dy = (y - top - height / 2.0).abs() - height / 2.0 + corner;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - corner
}

/// The distance to the nearest station in a card's picture and whether that
/// is the picked one; `x`, `y` from the picture's middle.
fn stations(wheel: bool, x: f32, y: f32) -> (f32, bool) {
    if wheel {
        const N: f32 = 14.0;
        let turn = std::f32::consts::TAU / N;
        let i = (x.atan2(-y) / turn).round();
        let (sin, cos) = (i * turn).sin_cos();
        ((x - 41.0 * sin).hypot(y + 41.0 * cos) - 6.5, i == 0.0)
    } else {
        let i = (x / 32.0).round().clamp(-3.0, 3.0);
        (rounded(x - i * 32.0, y, [-13.0, -13.0, 26.0, 26.0], 4.0), i == 0.0)
    }
}

/// The window's picture, with `chosen` lit and `now` marked as the setting.
fn paint(scale: f32, chosen: bool, now: bool) -> Option<Bitmap> {
    let size = SIZE { cx: (WIDTH * scale) as i32, cy: (HEIGHT * scale) as i32 };
    // The words, one bitmap per colour: main, second and quiet.
    let words: [Bitmap; 3] = [Bitmap::new(size)?, Bitmap::new(size)?, Bitmap::new(size)?];
    let px = |v: f32| (v * scale).round() as i32;
    let write = |colour: usize, text: &str, height: f32, bold: bool, left: f32, top: f32, width: f32| {
        Text::new(text, px(height), if bold { FW_SEMIBOLD } else { FW_NORMAL }, true).draw(words[colour].dc, px(left), px(top), px(width), false);
    };
    for w in &words {
        // SAFETY: our own bitmap's.
        unsafe {
            SetBkMode(w.dc, TRANSPARENT as i32);
            SetTextColor(w.dc, 0x00ff_ffff);
        }
    }
    write(0, "Radio view", 24.0, true, MARGIN, 20.0, 400.0);
    write(1, "How the car's radio shows your stations", 15.0, false, MARGIN, 54.0, 500.0);
    for (wheel, name, what) in [(false, "List", "The game's own row"), (true, "Wheel", "Every station in a ring")] {
        let left = card_left(wheel) + 16.0;
        write(0, name, 17.0, true, left, CARD_TOP + 120.0, 90.0);
        write(1, what, 14.0, false, left, CARD_TOP + 146.0, CARD_WIDTH - 24.0);
        if wheel == now {
            write(2, "In use", 13.0, false, card_left(wheel) + CARD_WIDTH - 54.0, CARD_TOP + 123.0, 60.0);
        }
    }
    write(1, "Shows the next time you open the radio menu.", 14.0, false, MARGIN, 290.0, 500.0);
    write(2, "Click one, or use \u{2190} \u{2192} and Enter. Esc closes.", 14.0, false, MARGIN, 314.0, 500.0);
    // SAFETY: what GDI drew is in the bitmaps after this.
    unsafe { GdiFlush() };

    let out = Bitmap::new(size)?;
    // SAFETY: the bitmap's own memory, which nothing else holds.
    let pixels = unsafe { std::slice::from_raw_parts_mut(out.bits, out.len) };
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (i as i32 % size.cx) as f32 / scale + 0.5 / scale;
        let y = (i as i32 / size.cx) as f32 / scale + 0.5 / scale;
        let cover = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
        let mut c = [0.0f32; 4];
        over(&mut c, PANEL, cover(rounded(x, y, [0.0, 0.0, WIDTH, HEIGHT], CORNER)));
        for wheel in [false, true] {
            let (left, lit) = (card_left(wheel), wheel == chosen);
            let card = rounded(x, y, [left, CARD_TOP, CARD_WIDTH, CARD_HEIGHT], CARD_CORNER);
            if card > 1.0 {
                continue;
            }
            over(&mut c, if lit { mix(SURFACE, LIME, 0.10) } else { SURFACE }, cover(card));
            if lit {
                over(&mut c, LIME, cover(card) * (1.0 - cover(card + 2.0)));
            }
            let (far, picked) = stations(wheel, x - left - CARD_WIDTH / 2.0, y - CARD_TOP - PICTURE);
            over(&mut c, if picked && lit { LIME } else { DOT }, cover(far) * if picked { 1.0 } else { 0.55 });
        }
        for (w, colour) in words.iter().zip([TEXT, TEXT_2, GREY]) {
            over(&mut c, colour, (w.pixels()[i] >> 8 & 255) as f32 / 255.0);
        }
        let [r, g, b, a] = c.map(|v| v.round() as u32);
        *pixel = a << 24 | r << 16 | g << 8 | b;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_changes_and_the_rest_stays() {
        let set = |t: &str, v: &str| with_setting(t, SETTING, v);
        assert_eq!(set("", "1"), "SLOPCAST_WHEEL=1\n");
        assert_eq!(set("SLOPCAST_WHEEL=1\nSLOPCAST_WHEEL_MOUSE=90\n", "0"), "SLOPCAST_WHEEL=0\nSLOPCAST_WHEEL_MOUSE=90\n");
        assert_eq!(set("# mine\r\nA=1", "1"), "# mine\r\nA=1\r\nSLOPCAST_WHEEL=1\r\n");
        assert_eq!(set("#SLOPCAST_WHEEL=1\n SLOPCAST_WHEEL = 1 # the wheel\nSLOPCAST_WHEEL=1\n", "0"), "#SLOPCAST_WHEEL=1\nSLOPCAST_WHEEL=0 # the wheel\n");
    }

    #[test]
    fn the_choice_is_saved_in_the_file() {
        let ini = std::env::temp_dir().join(format!("slopcast-view-{}.ini", std::process::id()));
        save(&ini, true).unwrap();
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "SLOPCAST_WHEEL=1\n");
        save(&ini, false).unwrap();
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "SLOPCAST_WHEEL=0\n");
        std::fs::remove_file(&ini).unwrap();
    }

    #[test]
    fn the_windows_keys_are_kept_and_no_others() {
        // Pressed, repeated and let go while open.
        assert!(keep(true, false, false, false) && keep(true, true, false, false) && keep(false, true, false, false));
        // Down since before it opened: repeats and its end go on.
        assert!(!keep(true, false, true, false) && !keep(false, false, true, false));
        // Closing: a new press is the game's, the end of a kept one is not.
        assert!(!keep(true, false, false, true) && keep(false, true, false, true));
        assert!(!keeps(VK_SHIFT, true));
    }

    /// The hooks themselves, with a key pressed by the test.
    #[test]
    #[ignore = "presses the left arrow"]
    fn a_kept_key_reaches_nobody() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, keybd_event};
        // SAFETY: plain calls.
        let press = |flags| unsafe { keybd_event(VK_LEFT as u8, 0x4b, flags, 0) };
        let keep = Keep::new();
        let t = std::thread::spawn(move || {
            press(0);
            std::thread::sleep(Duration::from_millis(100));
            press(KEYEVENTF_KEYUP);
        });
        let (mut kept, mut seen) = (0, 0);
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(300) {
            turn();
            kept += u32::from(KEPT[0].load(Ordering::Relaxed));
            seen += u32::from(down(VK_LEFT));
        }
        t.join().unwrap();
        drop(keep);
        assert!(kept > 0 && seen == 0 && !KEPT[0].load(Ordering::Relaxed), "kept {kept}, seen {seen}");
    }

    #[test]
    fn the_cards_are_where_they_are_drawn() {
        assert_eq!(card_at(MARGIN + 5.0, CARD_TOP + 5.0), Some(false));
        assert_eq!(card_at(WIDTH - MARGIN - 5.0, CARD_TOP + 5.0), Some(true));
        assert_eq!((card_at(WIDTH / 2.0, CARD_TOP + 5.0), card_at(MARGIN + 5.0, 10.0)), (None, None));
    }

    /// For looking at the design: a .bmp named by SLOPCAST_VIEW_SHEET.
    #[test]
    #[ignore = "writes a picture"]
    fn saves_a_sheet() {
        let mut file = Vec::new();
        let (mut width, mut rows) = (0, 0);
        for (chosen, now) in [(false, false), (true, false)] {
            let start = std::time::Instant::now();
            let p = paint(1.11, chosen, now).unwrap();
            println!("painted in {:?}", start.elapsed());
            width = (WIDTH * 1.11) as i32;
            rows += (HEIGHT * 1.11) as i32;
            file.extend(p.pixels().iter().flat_map(|p| p.to_le_bytes()));
        }
        let mut out = b"BM".to_vec();
        for v in [54 + file.len() as i32, 0, 54, 40, width, -rows, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        out.extend(file);
        std::fs::write(std::env::var("SLOPCAST_VIEW_SHEET").unwrap(), out).unwrap();
    }

    /// The window itself, over whatever window is in front: pick with the
    /// mouse or the keys. Closes by itself after a while without the focus.
    #[test]
    #[ignore = "opens a window"]
    fn opens() {
        // SAFETY: plain calls.
        let front = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            GetForegroundWindow()
        };
        println!("picked: {:?}", pick(front, false));
    }
}
