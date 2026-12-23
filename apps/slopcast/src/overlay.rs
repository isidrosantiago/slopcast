//! The mod's window over the game's (layered, topmost, click-through): the
//! short messages for the player ([`crate::notice`]) and the research
//! probe's panel, at its top left. A mods-folder DLL has no
//! draw layer of the game's, and a window needs none.
//!
//! The panel is laid out in character columns. With
//! `SLOPCAST_PANEL_DUMP=<folder>` every panel drawn is also written there as
//! a .bmp, and its text goes to the log, so a test can check what showed.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::notice::{Canvas, Notice, SHADOW};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT, TextOutW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetClientRect, GetWindowThreadProcessId, IsWindowVisible,
    GWLP_HWNDPARENT, MSG, PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, SW_HIDE, SetWindowLongPtrW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    HWND_TOPMOST, SPI_GETCLIENTAREAANIMATION, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, SystemParametersInfoW,
    WS_POPUP,
};
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // the whole palette, though the radio draws only some of it
pub enum Band {
    Title,
    Plain,
    Selected,
    Rule,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // as Band
pub enum Tone {
    Heading,
    Text,
    Value,
    Dim,
    Now,
    Later,
}

#[derive(Clone, Debug)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// What the window shows.
#[derive(Clone)]
enum Want {
    Panel(Panel),
    Notice(Notice),
}

static WANT: Mutex<Option<Want>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static DUMP: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Every panel drawn from now on is also written into `folder` (tests).
pub fn dump_to(folder: std::path::PathBuf) {
    let _ = DUMP.set(folder);
}

/// `panel` is shown from now on (the window thread draws it within 30 ms).
pub fn show(panel: Panel) {
    want(Want::Panel(panel));
}

/// `notice` is shown, and goes by itself when its time is over.
pub fn notify(notice: Notice) {
    want(Want::Notice(notice));
}

fn want(what: Want) {
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
    GENERATION.fetch_add(1, Ordering::Release);
    start();
}

pub fn hide() {
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    GENERATION.fetch_add(1, Ordering::Release);
}

fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("slopcast overlay".into()).spawn(window_thread);
}

const CELL_W: i32 = 11;
const CELL_H: i32 = 24;
const PAD: i32 = 12;
/// The panel's opacity: the game shows a little through it.
const ALPHA: u32 = 0xe0;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The game's window, once found (the panel is owned by it).
static GAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    const WM_CLOSE: u32 = 0x0010;
    const WM_SYSCOMMAND: u32 = 0x0112;
    const SC_CLOSE: usize = 0xF060;
    // A close meant for the game that reached the panel (run 402: a tool took
    // the topmost panel for the process's main window) goes on to the game,
    // and the panel stays.
    if msg == WM_CLOSE || (msg == WM_SYSCOMMAND && w & 0xfff0 == SC_CLOSE) {
        let game = GAME.load(Ordering::Relaxed);
        if game != 0 {
            // SAFETY: posting a close to the game's own window.
            unsafe { PostMessageW(game as HWND, WM_SYSCOMMAND, SC_CLOSE, 0) };
        }
        return 0;
    }
    // SAFETY: the default handling of our own window's messages.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// The largest visible top-level window of this process other than `ours`:
/// the game's. Its client area on the screen.
fn game_rect(ours: HWND) -> Option<RECT> {
    struct Find {
        ours: HWND,
        best: Option<(i64, HWND)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the `Find` passed below.
        let f = unsafe { &mut *(data as *mut Find) };
        let mut pid = 0u32;
        // SAFETY: plain window queries.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == GetCurrentProcessId() && hwnd != f.ours && IsWindowVisible(hwnd) != 0 {
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut r);
                let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
                if f.best.is_none_or(|(a, _)| area > a) {
                    f.best = Some((area, hwnd));
                }
            }
        }
        1
    }
    let mut f = Find { ours, best: None };
    // SAFETY: the callback only reads windows; `f` outlives the call.
    unsafe { EnumWindows(Some(each), &mut f as *mut Find as LPARAM) };
    let (_, hwnd) = f.best?;
    // Owned by the game's window: never taken for the process's main window
    // (an owned window is not), and kept above the game.
    if GAME.swap(hwnd as usize, Ordering::Relaxed) != hwnd as usize {
        // SAFETY: setting our own window's owner.
        unsafe { SetWindowLongPtrW(ours, GWLP_HWNDPARENT, hwnd as isize) };
    }
    let mut r: RECT = unsafe { std::mem::zeroed() };
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: plain window queries.
    unsafe {
        GetClientRect(hwnd, &mut r);
        ClientToScreen(hwnd, &mut p);
    }
    Some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
}

fn color(tone: Tone) -> u32 {
    // COLORREF is 0x00BBGGRR.
    match tone {
        Tone::Heading => 0x00ff_ffff,
        Tone::Text => 0x00dc_dcdc,
        Tone::Value => 0x00c8_c832, // the app's teal
        Tone::Dim => 0x0096_9696,
        Tone::Now => 0x00f0_f0f0,
        Tone::Later => 0x0078_c8f0,
    }
}

/// Draws `panel` into premultiplied BGRA pixels: (width, height, pixels).
fn render(panel: &Panel) -> (i32, i32, Vec<u32>) {
    let (cell_w, cell_h) = (CELL_W, CELL_H);
    let w = i32::from(panel.columns) * cell_w + 2 * PAD;
    let h = panel.rows.len() as i32 * cell_h + 2 * PAD;
    let mut pixels = vec![0u32; (w * h) as usize];
    // SAFETY: GDI on a memory DC and a DIB of our own, freed below.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let old_bmp = SelectObject(dc, dib);
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        // Background and bands (0x00RRGGBB in the DIB).
        px.fill(0x0016_1a1e);
        for (r, row) in panel.rows.iter().enumerate() {
            let y0 = PAD + r as i32 * cell_h;
            let fill = match row.band {
                Band::Selected => Some((0x0030_3a40, 0, cell_h)),
                Band::Title => Some((0x0022_282c, 0, cell_h)),
                Band::Rule => Some((0x0040_4448, cell_h / 2, cell_h / 2 + 1)),
                Band::Plain => None,
            };
            if let Some((c, from, to)) = fill {
                for y in (y0 + from)..(y0 + to).min(h) {
                    px[(y * w + PAD / 2) as usize..(y * w + w - PAD / 2) as usize].fill(c);
                }
            }
        }
        let face = wide("Consolas");
        let font = CreateFontW(-(cell_h - 6), 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        for (r, row) in panel.rows.iter().enumerate() {
            for s in &row.spans {
                SetTextColor(dc, color(s.tone));
                let text: Vec<u16> = s.text.encode_utf16().collect();
                TextOutW(dc, PAD + i32::from(s.column) * cell_w, PAD + r as i32 * cell_h + 3, text.as_ptr(), text.len() as i32);
            }
        }
        pixels.copy_from_slice(px);
        SelectObject(dc, old_font);
        DeleteObject(font);
        SelectObject(dc, old_bmp);
        DeleteObject(dib);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
    // GDI leaves alpha at 0: one opacity for the whole panel, premultiplied.
    for p in &mut pixels {
        let (r, g, b) = ((*p >> 16) & 0xff, (*p >> 8) & 0xff, *p & 0xff);
        *p = ALPHA << 24 | (r * ALPHA / 255) << 16 | (g * ALPHA / 255) << 8 | (b * ALPHA / 255);
    }
    (w, h, pixels)
}

fn text_of(panel: &Panel) -> String {
    panel
        .rows
        .iter()
        .map(|r| {
            let mut line = String::new();
            for s in &r.spans {
                while line.chars().count() < s.column as usize {
                    line.push(' ');
                }
                line.push_str(&s.text);
            }
            line
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn dump_bmp(folder: &str, n: u64, w: i32, h: i32, px: &[u32]) {
    let mut out = Vec::with_capacity(54 + px.len() * 4);
    let size = 54 + px.len() as u32 * 4;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for p in px {
        out.extend_from_slice(&p.to_le_bytes());
    }
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::write(std::path::Path::new(folder).join(format!("panel-{n:04}.bmp")), out);
}

/// The game's window, if the player is in it and not in another one.
pub fn in_front() -> Option<HWND> {
    #[cfg(test)]
    return Some(tests::FRONT.load(Ordering::Relaxed) as HWND).filter(|w| !w.is_null());
    #[cfg(not(test))]
    {
        let mut pid = 0;
        // SAFETY: plain calls; no window leaves 0.
        unsafe {
            let window = GetForegroundWindow();
            GetWindowThreadProcessId(window, &mut pid);
            (pid == GetCurrentProcessId()).then_some(window)
        }
    }
}

/// A window's client area on the screen; none while it is minimized.
fn client_area(window: HWND) -> Option<RECT> {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: plain window queries.
    let ok = unsafe { GetClientRect(window, &mut r) != 0 && ClientToScreen(window, &mut p) != 0 };
    (ok && r.right > 0 && r.bottom > 0).then_some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
}

/// Shows our window above every other, without the focus. Asked for again
/// and again: the game puts itself on top when the player comes back to it.
fn raise(hwnd: HWND) {
    // SAFETY: our own window.
    unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
}

/// How often a message on screen is put back on top.
const RAISE_EVERY: Duration = Duration::from_millis(200);

/// A message on screen.
struct Shown {
    generation: u64,
    /// How long the player has had it in view, in seconds: it waits while
    /// they are in another window.
    seen: f32,
    last: std::time::Instant,
    raised: Option<std::time::Instant>,
    motion: bool,
    notice: Notice,
    canvas: Canvas,
    /// The waves painted last.
    waves: Option<[f32; 3]>,
}

/// From a message to the top and left edges of a game window 1080 high.
const MARGIN: f32 = 24.0;

impl Shown {
    /// Lays the message out for the game's window; none if there is none.
    fn new(notice: Notice, generation: u64, game: RECT) -> Option<Shown> {
        let scale = ((game.bottom - game.top) as f32 / 1080.0).clamp(0.7, 4.0);
        let canvas = Canvas::new(&notice, scale)?;
        let mut motion = 1i32;
        // SAFETY: fills `motion`: off if the player turned animations off.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut motion).cast(), 0) };
        Some(Shown { generation, seen: 0.0, last: std::time::Instant::now(), raised: None, motion: motion != 0, notice, canvas, waves: None })
    }

    /// Puts it on screen as it is now; false when its time is over.
    fn update(&mut self, hwnd: HWND, game: RECT) -> bool {
        self.seen += self.last.elapsed().as_secs_f32();
        self.last = std::time::Instant::now();
        let t = self.seen;
        if t >= self.notice.seconds() {
            return false;
        }
        let (waves, alpha) = self.notice.at(t, self.motion);
        if self.waves != Some(waves) {
            self.canvas.paint(waves);
            self.waves = Some(waves);
        }
        let scale = ((game.bottom - game.top) as f32 / 1080.0).clamp(0.7, 4.0);
        let inset = ((MARGIN - SHADOW) * scale) as i32;
        let c = &self.canvas;
        present(hwnd, game.left + inset, game.top + inset, c.width, c.height, &c.pixels, alpha);
        // After its picture, so an old one is never seen.
        if self.raised.is_none_or(|r| r.elapsed() >= RAISE_EVERY) {
            raise(hwnd);
            self.raised = Some(std::time::Instant::now());
        }
        true
    }
}

fn window_thread() {
    // Real pixels on this thread: else Windows stretches what is drawn, and
    // blurs it, where the display is scaled.
    // SAFETY: a plain call for this thread, before it makes its window.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let class = wide("slopcast-panel");
    // SAFETY: a window class and window of our own, used on this thread only.
    let hwnd = unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        tracing::warn!("overlay: no window could be made; the mod's panels are not drawn");
        return;
    }
    let dump = DUMP.get().map(|d| d.display().to_string());
    let (mut drawn, mut shown, mut dumped) = (u64::MAX, false, 0u64);
    let mut last: Option<(i32, i32, Vec<u32>)> = None;
    let mut ticks = 0u32;
    let mut message: Option<Shown> = None;
    loop {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: our thread's message queue.
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let generation = GENERATION.load(Ordering::Acquire);
        ticks = ticks.wrapping_add(1);
        let notice = match &*WANT.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Want::Notice(n)) => Some(n.clone()),
            _ => None,
        };
        if let Some(n) = notice {
            last = None;
            if let Some((window, game)) = in_front().and_then(|w| Some((w, client_area(w)?))) {
                GAME.store(window as usize, Ordering::Relaxed);
                if message.as_ref().is_none_or(|m| m.generation != generation) {
                    tracing::info!("overlay: {:?}: Slopcast {}", n.kind, n.state);
                    message = Shown::new(n, generation, game);
                }
                let stays = message.as_mut().is_some_and(|m| m.update(hwnd, game));
                shown |= stays;
                if !stays {
                    // Over: unless another came meanwhile.
                    let mut want = WANT.lock().unwrap_or_else(|e| e.into_inner());
                    if GENERATION.load(Ordering::Acquire) == generation {
                        *want = None;
                        GENERATION.fetch_add(1, Ordering::Release);
                    }
                }
            } else {
                // The player is in another window: out of the way until they
                // are back.
                if let Some(m) = &mut message {
                    m.last = std::time::Instant::now();
                    m.raised = None;
                }
                if shown {
                    // SAFETY: our window.
                    unsafe { ShowWindow(hwnd, SW_HIDE) };
                    shown = false;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        message = None;
        // Redraw on a change, and follow the game's window every half second.
        if generation != drawn || (shown && ticks % 16 == 0) {
            let panel = WANT.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match panel {
                None | Some(Want::Notice(_)) => {
                    if shown {
                        // SAFETY: our window.
                        unsafe { ShowWindow(hwnd, SW_HIDE) };
                        shown = false;
                    }
                    last = None;
                }
                Some(Want::Panel(p)) => {
                    if generation != drawn || last.is_none() {
                        let r = render(&p);
                        if let Some(folder) = &dump {
                            dumped += 1;
                            dump_bmp(folder, dumped, r.0, r.1, &r.2);
                            tracing::info!("overlay: panel {dumped}: {}", text_of(&p));
                        }
                        last = Some(r);
                    }
                    if let (Some((w, h, px)), Some(game)) = (&last, game_rect(hwnd)) {
                        present(hwnd, game.left + 32, game.top + 32, *w, *h, px, 255);
                        if !shown {
                            // SAFETY: our window.
                            unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                            shown = true;
                        }
                    }
                }
            }
            drawn = generation;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn present(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, px: &[u32], alpha: u8) {
    // SAFETY: GDI objects of our own, freed here; the window is ours.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if !dib.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
            let old = SelectObject(dc, dib);
            let at = POINT { x, y };
            let size = SIZE { cx: w, cy: h };
            let from = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(hwnd, screen, &at, &size, dc, &from, 0, &blend, ULW_ALPHA);
            SelectObject(dc, old);
            DeleteObject(dib);
        }
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notice::Kind;

    /// The window the player is in, for [`in_front`].
    pub static FRONT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Over a window of our own in the game's place: the message waits for
    /// the player, shows without the focus, steps aside while they are in
    /// another window, comes back above the game, and goes by itself.
    #[test]
    #[ignore = "opens a window on the screen"]
    fn a_message_shows_over_the_game_and_goes() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GW_HWNDPREV, GetForegroundWindow, GetWindow, WS_VISIBLE};
        let (class, panel) = (wide("STATIC"), wide("slopcast-panel"));
        // SAFETY: plain calls on windows of our own.
        unsafe {
            let game = CreateWindowExW(WS_EX_NOACTIVATE, class.as_ptr(), class.as_ptr(), WS_POPUP | WS_VISIBLE, 100, 100, 1280, 720, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!game.is_null());
            let notice = Notice { kind: Kind::On, state: "On".into(), notes: vec!["3 stations in the car's radio menu".into()] };
            let time = notice.seconds();
            notify(notice);
            std::thread::sleep(Duration::from_millis(500));
            let ours = FindWindowW(panel.as_ptr(), std::ptr::null());
            let visible = || IsWindowVisible(ours) != 0;
            assert!(!ours.is_null() && !visible(), "nobody in the game yet");
            FRONT.store(game as usize, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1000));
            assert!(visible());
            assert_ne!(GetForegroundWindow(), ours);
            // Away for longer than the message lasts.
            FRONT.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            assert!(!visible());
            std::thread::sleep(Duration::from_secs_f32(time));
            // Back, with the game on top of everything as it does.
            SetWindowPos(game, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            FRONT.store(game as usize, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            SetWindowPos(game, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            std::thread::sleep(Duration::from_millis(400));
            assert!(visible());
            let mut above = GetWindow(game, GW_HWNDPREV);
            while !above.is_null() && above != ours {
                above = GetWindow(above, GW_HWNDPREV);
            }
            assert_eq!(above, ours, "above the game again");
            std::thread::sleep(Duration::from_secs_f32(time));
            assert_eq!(IsWindowVisible(ours), 0);
        }
    }
}
