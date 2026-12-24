//! The short message over the game: the stations are on, hidden, or cannot
//! be shown. overlay.rs puts it on screen; this draws it.
//!
//! The picture is worked out pixel by pixel, with its own transparency: GDI
//! alone has no smooth edges. Only the letters come from GDI, drawn larger
//! and averaged. Sizes are for a game window 1080 pixels high and scale
//! with it; colours are Studio's (slopcast-studio/ui/app.css).

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS,
    DT_CALCRECT, DT_EDITCONTROL, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, FW_NORMAL, FW_SEMIBOLD,
    GdiFlush, HBITMAP, HDC, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    On,
    Off,
    Failed,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Notice {
    pub kind: Kind,
    /// After the mod's name, in the kind's colour.
    pub state: String,
    /// Under it, each wrapped to the message's width.
    pub notes: Vec<String>,
}

impl Notice {
    /// How long it stays, in seconds: a failure is there to be read.
    pub fn seconds(&self) -> f32 {
        match self.kind {
            Kind::On => 4.0,
            Kind::Off => 3.0,
            Kind::Failed => 15.0,
        }
    }

    /// Its look `t` seconds in: how far each wave is lit, and its opacity.
    /// Without `motion` it is there at once, and gone at once.
    pub fn at(&self, t: f32, motion: bool) -> ([f32; 3], u8) {
        let lit = self.kind == Kind::On;
        if !motion {
            return ([f32::from(u8::from(lit)); 3], 255);
        }
        let waves = std::array::from_fn(|i| {
            // On: from the head outwards. Off: from the outside back.
            let turn = if lit { i } else { 2 - i } as f32;
            let done = ((t - 0.12 - turn * 0.11) / 0.2).clamp(0.0, 1.0);
            let done = done * done * (3.0 - 2.0 * done);
            match self.kind {
                Kind::On => done,
                Kind::Off => 1.0 - done,
                Kind::Failed => 0.0,
            }
        });
        let shown = (t / FADE_IN).min(1.0) * ((self.seconds() - t) / FADE_OUT).clamp(0.0, 1.0);
        (waves, (shown * 255.0) as u8)
    }
}

const FADE_IN: f32 = 0.14;
const FADE_OUT: f32 = 0.25;

/// Room around the panel for its shadow.
pub const SHADOW: f32 = 18.0;
const RADIUS: f32 = 16.0;
const PAD_Y: f32 = 13.0;
const MIN_HEIGHT: f32 = 66.0;
const TEXT_LEFT: f32 = 70.0;
const TEXT_RIGHT: f32 = 24.0;
/// The narrowest the text's column is: wider than "On" and "Off" need, so
/// that the message keeps its size from one to the other.
const TEXT_MIN: f32 = 246.0;
/// The widest a note gets before it wraps.
const TEXT_WIDTH: f32 = 400.0;
const WORD_GAP: f32 = 7.0;
const TITLE: f32 = 18.0;
const NOTE: f32 = 15.0;
const NOTE_GAP: f32 = 3.0;

/// The mark (slopcast-studio/icons/mark.svg, its own units): 185 high with
/// its waves, whose centre is the head's.
const MARK: f32 = 42.0 / 185.0;
const MARK_LEFT: f32 = 38.0;
const HEAD: (f32, f32) = (128.0, 98.0);
const MIDDLE: f32 = 95.75;
/// The head without its waves, one pixel per unit: assets/notice-mark.png.
static BODY: &[u8; BODY_W * BODY_H * 4] = include_bytes!("../assets/notice-mark.rgba");
const BODY_W: usize = 96;
const BODY_H: usize = 140;
const BODY_AT: (f32, f32) = (80.0, 50.0);

pub type Colour = [f32; 3];
pub const PANEL: Colour = [19.0, 24.0, 32.0];
pub const TEXT: Colour = [232.0, 237.0, 244.0];
pub const TEXT_2: Colour = [170.0, 181.0, 196.0];
pub const GREY: Colour = [135.0, 148.0, 166.0];
pub const LIME: Colour = [158.0, 226.0, 80.0];
const RED: Colour = [255.0, 122.0, 107.0];

/// A bitmap in memory with 32 bits a pixel, all zero when made.
pub struct Bitmap {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pub bits: *mut u32,
    pub len: usize,
}

impl Bitmap {
    /// None if Windows refuses.
    pub fn new(size: SIZE) -> Option<Bitmap> {
        // SAFETY: plain calls; what is made is freed here or when dropped.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = size.cx;
            info.bmiHeader.biHeight = -size.cy; // the top row first
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if dc.is_null() || bitmap.is_null() {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            Some(Bitmap { dc, bitmap, old: SelectObject(dc, bitmap), bits: bits.cast(), len: (size.cx * size.cy) as usize })
        }
    }

    pub fn pixels(&self) -> &[u32] {
        // SAFETY: the bitmap's own memory, of that size.
        unsafe { std::slice::from_raw_parts(self.bits, self.len) }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: made in `new`, freed once.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// Text in one font: measured, or drawn white into a bitmap.
pub struct Text {
    wide: Vec<u16>,
    height: i32,
    weight: u32,
    wraps: bool,
}

impl Text {
    pub fn new(text: &str, height: i32, weight: u32, wraps: bool) -> Text {
        Text { wide: text.encode_utf16().collect(), height, weight, wraps }
    }

    /// Draws it with its corner at `x`, `y` and at most `width` wide, or
    /// (`only_measure`) nothing. Its size.
    pub fn draw(&self, dc: HDC, x: i32, y: i32, width: i32, only_measure: bool) -> (i32, i32) {
        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let how = DT_NOPREFIX | if self.wraps { DT_WORDBREAK | DT_EDITCONTROL } else { DT_SINGLELINE };
        // SAFETY: plain calls with our own bitmap, font and text.
        unsafe {
            let font = CreateFontW(-self.height, 0, 0, 0, self.weight as i32, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY.into(), 0, face.as_ptr());
            let old = SelectObject(dc, font);
            let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
            DrawTextW(dc, self.wide.as_ptr(), self.wide.len() as i32, &mut r, how | DT_CALCRECT);
            let size = (r.right, r.bottom);
            if !only_measure {
                let mut place = RECT { left: x, top: y, right: x + size.0.max(width), bottom: y + size.1 };
                DrawTextW(dc, self.wide.as_ptr(), self.wide.len() as i32, &mut place, how);
            }
            SelectObject(dc, old);
            DeleteObject(font);
            size
        }
    }
}

/// One message laid out for one size of game window.
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    /// Premultiplied, as Windows takes them.
    pub pixels: Vec<u32>,
    scale: f32,
    kind: Kind,
    /// How much of each pixel the letters cover, 0 to 1.
    letters: Vec<f32>,
    /// Where the state's words start, and where the title's line ends.
    word: i32,
    title_end: i32,
}

impl Canvas {
    /// None if Windows refuses.
    pub fn new(notice: &Notice, scale: f32) -> Option<Canvas> {
        // The letters are drawn this many times larger.
        let fine = if scale < 2.0 { 4 } else { 2 };
        let px = |v: f32| (v * scale).round() as i32;
        let large = |v: f32| px(v) * fine;
        let up = |v: i32| (v + fine - 1) / fine;
        let ruler = Bitmap::new(SIZE { cx: 1, cy: 1 })?;

        let name = Text::new("Slopcast", large(TITLE), FW_NORMAL, false);
        let state = Text::new(&notice.state, large(TITLE), FW_SEMIBOLD, false);
        let notes: Vec<Text> = notice.notes.iter().map(|n| Text::new(n, large(NOTE), FW_NORMAL, true)).collect();
        let (name_w, title_h) = name.draw(ruler.dc, 0, 0, 0, true);
        let word = px(SHADOW + TEXT_LEFT) + up(name_w) + px(WORD_GAP);
        let mut right = word + up(state.draw(ruler.dc, 0, 0, 0, true).0);
        let mut text_h = title_h;
        let sizes: Vec<(i32, i32)> = notes.iter().map(|n| n.draw(ruler.dc, 0, 0, large(TEXT_WIDTH), true)).collect();
        for (w, h) in &sizes {
            right = right.max(px(SHADOW + TEXT_LEFT) + up(*w));
            text_h += large(NOTE_GAP) + h;
        }
        let width = right.max(px(SHADOW + TEXT_LEFT + TEXT_MIN)) + px(TEXT_RIGHT + SHADOW);
        let panel_h = (up(text_h) + 2 * px(PAD_Y)).max(px(MIN_HEIGHT));
        let height = panel_h + 2 * px(SHADOW);

        // White on the new bitmap's black: the brightness is the cover.
        let sheet = Bitmap::new(SIZE { cx: width * fine, cy: height * fine })?;
        // SAFETY: plain calls with our own bitmap.
        unsafe {
            SetBkMode(sheet.dc, TRANSPARENT as i32);
            SetTextColor(sheet.dc, 0x00ff_ffff);
        }
        let left = large(SHADOW + TEXT_LEFT);
        let mut y = (height * fine - text_h) / 2;
        name.draw(sheet.dc, left, y, 0, false);
        state.draw(sheet.dc, word * fine, y, 0, false);
        y += title_h;
        let title_end = y / fine;
        for (note, (_, h)) in notes.iter().zip(&sizes) {
            y += large(NOTE_GAP);
            note.draw(sheet.dc, left, y, large(TEXT_WIDTH), false);
            y += h;
        }
        // SAFETY: waits for GDI's drawing.
        unsafe { GdiFlush() };
        let mut letters = vec![0.0f32; (width * height) as usize];
        let (across, step) = ((width * fine) as usize, fine as usize);
        for (i, p) in sheet.pixels().iter().enumerate() {
            letters[i / across / step * width as usize + i % across / step] += (p & 255) as f32 / (255 * fine * fine) as f32;
        }
        Some(Canvas { width, height, pixels: vec![0; letters.len()], scale, kind: notice.kind, letters, word, title_end })
    }

    /// Draws all of it, with each wave lit that far.
    pub fn paint(&mut self, waves: [f32; 3]) {
        let Canvas { scale, width, height, word, title_end, .. } = *self;
        let (half_w, half_h) = (width as f32 / scale / 2.0 - SHADOW, height as f32 / scale / 2.0 - SHADOW);
        // The cover of a pixel this far outside an edge.
        let cover = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
        let panel = |x: f32, y: f32| {
            let (qx, qy) = ((x - half_w).abs() - half_w + RADIUS, (y - half_h).abs() - half_h + RADIUS);
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - RADIUS
        };
        let state_colour = match self.kind {
            Kind::On => LIME,
            Kind::Off => TEXT,
            Kind::Failed => RED,
        };
        // The head goes grey as its waves go out.
        let life = waves.iter().sum::<f32>() / 3.0;
        let life = if self.kind == Kind::On { 1.0 } else { life };

        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let (column, row) = (i as i32 % width, i as i32 / width);
            let x = (column as f32 + 0.5) / scale - SHADOW;
            let y = (row as f32 + 0.5) / scale - SHADOW;
            let mut out = [0.0; 4];

            let shade = 1.0 - ((panel(x, y - 4.0) + 4.0) / 18.0).clamp(0.0, 1.0);
            over(&mut out, [0.0; 3], 0.45 * shade * shade);
            let edge = panel(x, y);
            over(&mut out, PANEL, 0.95 * cover(edge));
            // A thin light rim, to keep the shape on a dark picture.
            over(&mut out, TEXT, 0.12 * cover(edge) * (1.0 - cover(edge + 1.0)));

            if x < TEXT_LEFT {
                let (mx, my) = ((x - MARK_LEFT) / MARK + HEAD.0, (y - half_h) / MARK + MIDDLE);
                let (colour, alpha) = body(mx, my, 1.0 / (MARK * scale));
                let grey = (colour[0] * 0.3 + colour[1] * 0.59 + colour[2] * 0.11) * 0.8;
                over(&mut out, mix([grey, grey * 1.05, grey * 1.14], colour, life), alpha);
                for (n, lit) in waves.iter().enumerate() {
                    let c = cover(wave(mx, my, 58.0 + 16.0 * n as f32) * MARK);
                    over(&mut out, mix(GREY, LIME, *lit), c * (0.22 + 0.78 * lit));
                }
            }
            let colour = if row >= title_end { TEXT_2 } else if column >= word { state_colour } else { TEXT };
            over(&mut out, colour, self.letters[i]);

            let [r, g, b, a] = out.map(|v| v.round() as u32);
            *pixel = a << 24 | r << 16 | g << 8 | b;
        }
    }
}

/// The distance to one of the mark's waves, right and left of the head: an
/// arc from 22 to 58 degrees off straight up, 9 wide with round ends.
fn wave(x: f32, y: f32, radius: f32) -> f32 {
    let (dx, dy) = ((x - HEAD.0).abs(), HEAD.1 - y);
    let angle = dx.atan2(dy).clamp(22f32.to_radians(), 58f32.to_radians());
    (dx - radius * angle.sin()).hypot(dy - radius * angle.cos()) - 4.5
}

/// The head's colour and cover over a square `across` wide around `x`, `y`.
fn body(x: f32, y: f32, across: f32) -> (Colour, f32) {
    let (left, top) = (x - BODY_AT.0 - across / 2.0, y - BODY_AT.1 - across / 2.0);
    if left > BODY_W as f32 || top > BODY_H as f32 || left + across < 0.0 || top + across < 0.0 {
        return ([0.0; 3], 0.0);
    }
    let (mut sum, mut alpha) = ([0.0f32; 3], 0.0f32);
    // A grid of samples, one or more to each pixel of the picture.
    let n = (across.ceil() as i32).clamp(1, 12);
    for sy in 0..n {
        for sx in 0..n {
            let px = (left + (sx as f32 + 0.5) * across / n as f32).floor();
            let py = (top + (sy as f32 + 0.5) * across / n as f32).floor();
            if px < 0.0 || py < 0.0 || px >= BODY_W as f32 || py >= BODY_H as f32 {
                continue;
            }
            let p = &BODY[(py as usize * BODY_W + px as usize) * 4..][..4];
            let a = f32::from(p[3]) / 255.0;
            for (s, c) in sum.iter_mut().zip(p) {
                *s += f32::from(*c) * a;
            }
            alpha += a;
        }
    }
    if alpha == 0.0 { ([0.0; 3], 0.0) } else { (sum.map(|s| s / alpha), alpha / (n * n) as f32) }
}

/// Puts a colour over what is there. The colours are already times the alpha.
pub fn over(under: &mut [f32; 4], colour: Colour, alpha: f32) {
    let [r, g, b] = colour;
    for (u, c) in under.iter_mut().zip([r, g, b, 255.0]) {
        *u = c * alpha + *u * (1.0 - alpha);
    }
}

pub fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(kind: Kind) -> Notice {
        match kind {
            Kind::On => Notice { kind, state: "On".into(), notes: vec!["3 stations in the car's radio menu".into()] },
            Kind::Off => Notice { kind, state: "Off".into(), notes: vec!["F11 brings your stations back".into()] },
            Kind::Failed => Notice {
                kind,
                state: "Can't show your stations".into(),
                notes: vec!["None could be shown: ae41bfee is not hidden (flag byte 0x00); 8d7f685c is not hidden (flag byte 0x00)".into(), r"The log is in mods\slopcast\slopcast.log".into()],
            },
        }
    }

    #[test]
    fn no_colour_is_brighter_than_its_alpha() {
        for kind in [Kind::On, Kind::Off, Kind::Failed] {
            let mut c = Canvas::new(&notice(kind), 1.0).unwrap();
            c.paint([1.0, 0.5, 0.0]);
            assert!(c.pixels.iter().all(|p| [16, 8, 0].iter().all(|s| p >> s & 255 <= p >> 24)));
            assert!(c.pixels.iter().any(|p| p >> 24 > 200));
        }
    }

    #[test]
    fn a_long_note_wraps_and_stays_inside() {
        let short = Canvas::new(&notice(Kind::On), 1.0).unwrap();
        let long = Canvas::new(&notice(Kind::Failed), 1.0).unwrap();
        assert!(long.height > short.height);
        assert!(long.width as f32 <= 2.0 * SHADOW + TEXT_LEFT + TEXT_WIDTH + TEXT_RIGHT + 2.0, "{}", long.width);
    }

    #[test]
    fn on_and_off_are_one_size() {
        for scale in [0.7, 1.0, 1.33, 2.0] {
            let size = |n: &Notice| Canvas::new(n, scale).map(|c| (c.width, c.height)).unwrap();
            let off = size(&notice(Kind::Off));
            for stations in ["1 station", "3 stations", "54 stations"] {
                let on = Notice { notes: vec![format!("{stations} in the car's radio menu")], ..notice(Kind::On) };
                assert_eq!(size(&on), off, "{stations} at {scale}x");
            }
        }
    }

    #[test]
    fn it_fades_and_its_waves_follow_the_kind() {
        let on = notice(Kind::On);
        assert_eq!(on.at(0.0, true), ([0.0; 3], 0));
        assert_eq!(on.at(2.0, true), ([1.0; 3], 255));
        assert_eq!(on.at(on.seconds(), true).1, 0);
        assert_eq!(notice(Kind::Off).at(2.0, true).0, [0.0; 3]);
        assert_eq!(on.at(0.0, false), ([1.0; 3], 255), "no motion: there at once");
    }

    /// For looking at the design: each message on its way and settled, over
    /// dark and light, in the file SLOPCAST_NOTICE_SHEET names.
    #[test]
    #[ignore = "writes a picture"]
    fn saves_a_sheet() {
        let (width, height) = (1500usize, 1130usize);
        let mut sheet: Vec<u32> = (0..width * height).map(|i| if i % width < width / 2 { 0x2a3a48 } else { 0xd8c8b0 }).collect();
        let mut top = 6;
        for (kind, t, scale) in [(Kind::On, 0.3, 1.0), (Kind::On, 2.0, 1.0), (Kind::Off, 2.0, 1.0), (Kind::Failed, 2.0, 1.0), (Kind::On, 2.0, 1.5), (Kind::Off, 0.38, 1.5), (Kind::Failed, 2.0, 1.33)] {
            let n = notice(kind);
            let start = std::time::Instant::now();
            let mut c = Canvas::new(&n, scale).unwrap();
            let made = start.elapsed();
            c.paint(n.at(t, true).0);
            println!("{kind:?} {scale}x {}x{}: made in {made:?}, painted in {:?}", c.width, c.height, start.elapsed() - made);
            for left in [6, width / 2 + 6] {
                for (i, &p) in c.pixels.iter().enumerate() {
                    let under = &mut sheet[(top + i / c.width as usize) * width + left + i % c.width as usize];
                    let keep = 255 - (p >> 24);
                    *under = [16, 8, 0].iter().map(|s| ((p >> s & 255) + (*under >> s & 255) * keep / 255) << s).sum();
                }
            }
            top += c.height as usize + 4;
        }
        let mut file = b"BM".to_vec();
        for v in [54 + (width * height * 4) as i32, 0, 54, 40, width as i32, -(height as i32), 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            file.extend(v.to_le_bytes());
        }
        file.extend(sheet.iter().flat_map(|p| p.to_le_bytes()));
        std::fs::write(std::env::var("SLOPCAST_NOTICE_SHEET").unwrap(), file).unwrap();
    }
}
