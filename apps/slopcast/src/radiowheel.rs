//! The radio menu as a wheel, drawn by the title's own UI, beside the
//! title's own row of stations: [`set`] says which of the two shows, from the
//! menu's next opening. The row, unless `SLOPCAST_WHEEL=1`; with
//! `SLOPCAST_WHEEL=off` nothing here is installed.
//!
//! The menu's layout is data (`ui_content.rpf`, RBF, see rbf.rs), and the
//! title's UI has the control the weapon wheel is made of,
//! `rage__fwuiRadialPanel`, which spreads any number of children over a
//! circle. No game file is changed and none of its data shipped:
//!
//! * [`load_tree`] detours the title's "stream -> parser tree". A layout
//!   with the radio menu's station row is changed in memory
//!   ([`menu_layout`]) and parsed in place of the file's bytes: beside the row
//!   comes a holder with a radial panel bound to the same list. Everything
//!   that differs between the views is bound to the holder's `Visible`.
//! * The station tile gets a second, round look for the wheel
//!   ([`tile_layout`]).
//! * [`navigate`] detours the radial panel's step. The radio menu's input
//!   sends left and right (keys and stick); the panel takes a direction as
//!   an angle, so right would always go to the item at 3 o'clock. For our
//!   wheel it goes to the next item round the circle.
//! * [`convert`] and [`list_changed`] detour the converter that makes the
//!   panel's tiles. The menu's list is a virtual one, made for scrolling
//!   panels: what the binding hands over answers this converter as a list
//!   of one, itself. For our wheel the converter gets the list inside
//!   instead ([`Items`]), which is told to hold all its items, and the
//!   tiles are made anew when it changes.
//! * [`row_convert`] and [`row_changed`] detour the row's converter: the view
//!   that does not show gets no tiles, as the two share one list.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::addr::Addr;
use crate::rbf::{self, Node, element, flag, number, pair, text, typed, whole};

/// The view the player wants, and the one the menu is in: that follows when
/// the menu's list is made anew, which it is at every opening.
static WANTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Whether the menu's layout has both views.
static READY: AtomicBool = AtomicBool::new(false);

/// Shows the stations as a wheel, or as the title's row, from the menu's next
/// opening. False when this session's menu has only the row.
pub fn set(wheel: bool) -> bool {
    WANTED.store(wheel, Ordering::Release);
    READY.load(Ordering::Acquire)
}

/// `load_tree(parser, stream) -> tree`: reads the whole stream, closes nothing.
const LOAD_TREE: Addr = Addr(0x11_5900);
/// `read(stream, to, len) -> read` and `seek(stream, position)`.
const STREAM_READ: Addr = Addr(0x51d_2260);
const STREAM_SEEK: Addr = Addr(0x11_5720);
/// `navigate(panel, out, step) -> out` of `rage::fwuiRadialPanel`.
const RADIAL_NAVIGATE: Addr = Addr(0x2a4_2b60);
/// `convert(converter, source, target) -> result` and `changed(converter,
/// source, target, event) -> result` of `rage::fwuiUIItemCreatorConversion`.
const LIST_CONVERT: Addr = Addr(0x100_c570);
const LIST_CHANGED: Addr = Addr(0x1b0_f490);
/// The same two of `rage::fwuiVirtualizingItemCreatorConversion`, the row's.
const ROW_CONVERT: Addr = Addr(0x5a5_4d30);
const ROW_CHANGED: Addr = Addr(0x22e_4180);
/// `set_visible(element, bool)`: tells the bindings too.
const SET_VISIBLE: Addr = Addr(0xb8_44a0);
/// `update(action, _, time, gate) -> sent` of `uiInputContextAnalogMoveAction`.
const ANALOG_UPDATE: Addr = Addr(0x225_1970);
/// `focus(panel, child index, item index)`.
const LIST_FOCUS: Addr = Addr(0x22e_4460);

/// How much of a file is looked at to tell whether it may be one of ours.
const HEAD: usize = 128;
/// No layout is this large.
const MAX_FILE: usize = 16 << 20;
const TILE_ID: &str = "hud_quick_select/controls/inventory_tile_small_audio";
const SUBSCREEN_ID: &str = "hud_quick_select/controls/subscreen_audio";

/// The game's stations that can show (22, and The Vault).
const GAME_STATIONS: usize = 23;
/// A tile's side, the least gap between two, and the wheel's side on screen,
/// all in the layout's units (the screen is 2160 high).
const TILE: f64 = 232.0;
const GAP: f64 = 8.0;
const WHEEL: f64 = 1840.0;
/// From the wheel's middle up to where the station's name and song start.
const TEXT_RISE: f64 = 170.0;
/// The padding between the menu's stacked parts (`SP_Inventory`'s own).
const STACK_PADDING: f64 = 32.0;
/// In a tile: the logo's side (216 in the strip), the focus frame's side and
/// thickness, and how dark the other tiles are, of 100.
const LOGO: f64 = 204.0;
const FRAME: f64 = 222.0;
const FRAME_THICKNESS: f64 = 12.0;
const DIMMED: i64 = 50;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static NAVIGATE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ANALOG_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CONVERT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CHANGED_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ROW_CONVERT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ROW_CHANGED_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The row whose converter ran since the wheel last had the list.
static ROW: AtomicUsize = AtomicUsize::new(0);
pub fn wanted() -> bool {
    std::env::var("SLOPCAST_WHEEL").as_deref() == Ok("1")
}

/// Installs the detours, in whichever view: it can change later. Call right after `addr::init`: the layout must not
/// have been read yet.
pub fn start(image: usize) {
    if std::env::var("SLOPCAST_WHEEL").as_deref() == Ok("off") {
        return;
    }
    WANTED.store(wanted(), Ordering::Release);
    ACTIVE.store(wanted(), Ordering::Release);
    if let Err(e) = install(image) {
        tracing::warn!("radio wheel: off: {e}");
    }
}

fn install(image: usize) -> Result<(), String> {
    for (name, a) in [("the tree load", LOAD_TREE), ("the stream read", STREAM_READ), ("the stream seek", STREAM_SEEK), ("the radial panel's step", RADIAL_NAVIGATE), ("the list converter", LIST_CONVERT), ("the list converter's change", LIST_CHANGED), ("the list's focus", LIST_FOCUS), ("the stick's action", ANALOG_UPDATE), ("the row's converter", ROW_CONVERT), ("the row converter's change", ROW_CHANGED), ("the visible setter", SET_VISIBLE)] {
        if image + a == 0 {
            return Err(format!("{name} (title+{a:#x}) was not found in this build"));
        }
    }
    IMAGE.store(image, Ordering::Release);
    // The layout last: without the others the wheel would be drawn but empty
    // or not usable.
    for (a, hook, original) in [
        (RADIAL_NAVIGATE, navigate as *const () as usize, &NAVIGATE_ORIGINAL),
        (LIST_CONVERT, convert as *const () as usize, &CONVERT_ORIGINAL),
        (LIST_CHANGED, list_changed as *const () as usize, &CHANGED_ORIGINAL),
        (ROW_CONVERT, row_convert as *const () as usize, &ROW_CONVERT_ORIGINAL),
        (ROW_CHANGED, row_changed as *const () as usize, &ROW_CHANGED_ORIGINAL),
        (ANALOG_UPDATE, analog as *const () as usize, &ANALOG_ORIGINAL),
        (LOAD_TREE, load_tree as *const () as usize, &LOAD_ORIGINAL),
    ] {
        let at = image + a;
        // SAFETY: a function's start in this image; the hook has its signature.
        unsafe { crate::detour::detour_found(at, at + 0x20, hook, original) }.map_err(|e| format!("title+{a:#x} not detoured: {e}"))?;
    }
    tracing::info!("radio wheel: waiting for the radio menu's layout; shows the {}", if wanted() { "wheel" } else { "row" });
    Ok(())
}

// ---- the layout ----

/// The start of the title's `fiStream`, as its read function uses it.
#[repr(C)]
struct Stream {
    device: *const Device,
    handle: usize,
    buffer: *const u8,
    /// Where in the file the buffer starts.
    start: u64,
    at: i32,
    end: i32,
    size: i32,
    rest: [u32; 13],
}

/// A device under our stream: every call answers 0 (the end of the file).
/// The reader stops at the document's end, inside the buffer, so this is
/// only there for a call nobody expects.
#[repr(C)]
struct Device {
    vtable: *const [extern "C" fn() -> usize; 96],
}

extern "C" fn nothing() -> usize {
    0
}

static NOTHING: [extern "C" fn() -> usize; 96] = [nothing; 96];

type LoadTree = extern "C" fn(usize, *const Stream) -> usize;
type StreamRead = extern "C" fn(*const Stream, *mut u8, i32) -> i32;
type StreamSeek = extern "C" fn(*const Stream, i32) -> i32;

/// In place of the title's tree load.
extern "C" fn load_tree(parser: usize, stream: *const Stream) -> usize {
    // SAFETY: the trampoline, set before the detour was written.
    let original: LoadTree = unsafe { std::mem::transmute(LOAD_ORIGINAL.load(Ordering::Acquire)) };
    let Some(bytes) = catch_unwind(AssertUnwindSafe(|| replacement(stream))).ok().flatten() else {
        return original(parser, stream);
    };
    let device = Device { vtable: &NOTHING };
    let len = bytes.len() as i32;
    let ours = Stream { device: &device, handle: 0, buffer: bytes.as_ptr(), start: 0, at: 0, end: len, size: len, rest: [0; 13] };
    original(parser, &ours)
}

/// The changed bytes of the layout in `stream`, if it is one we change; the
/// stream is left at its start otherwise.
fn replacement(stream: *const Stream) -> Option<Vec<u8>> {
    let image = IMAGE.load(Ordering::Acquire);
    if stream.is_null() || image == 0 {
        return None;
    }
    // SAFETY: the title's functions at their resolved addresses, on the
    // title's own stream and thread.
    let (read, seek) = unsafe {
        (std::mem::transmute::<usize, StreamRead>(image + STREAM_READ), std::mem::transmute::<usize, StreamSeek>(image + STREAM_SEEK))
    };
    let mut bytes = vec![0u8; 4];
    // As the title does it itself: read four bytes, go back to the start.
    let mut have = read(stream, bytes.as_mut_ptr(), 4).max(0) as usize;
    if have == 4 && bytes == b"RBF0" {
        bytes.resize(HEAD, 0);
        have += read(stream, bytes[4..].as_mut_ptr(), (HEAD - 4) as i32).max(0) as usize;
        if have == HEAD && may_be_ours(&bytes) {
            while have < MAX_FILE {
                bytes.resize(have + 0x1_0000, 0);
                let n = read(stream, bytes[have..].as_mut_ptr(), 0x1_0000);
                if n <= 0 {
                    break;
                }
                have += n as usize;
            }
            bytes.truncate(have);
            let ours = crate::radio::stations().len();
            match changed(&bytes, ours, WANTED.load(Ordering::Acquire)) {
                Ok(Some((what, new))) => {
                    if what == MENU {
                        READY.store(true, Ordering::Release);
                    }
                    tracing::info!("radio wheel: {what}: {} bytes -> {}, room for {ours} of our stations", bytes.len(), new.len());
                    return Some(new);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("radio wheel: a layout of {} bytes left as it is: {e}", bytes.len()),
            }
        }
    }
    seek(stream, 0);
    None
}

fn holds(bytes: &[u8], what: &str) -> bool {
    memchr::memmem::find(bytes, what.as_bytes()).is_some()
}

/// The whole menu's screen, the prefabs of its radio part and its tile, or
/// what the buttons do in every menu.
fn may_be_ours(head: &[u8]) -> bool {
    holds(head, "UIMovieView") || holds(head, SUBSCREEN_ID) || holds(head, TILE_ID) || holds(head, INPUTS_ROOT)
}

const MENU: &str = "the radio menu";

/// The file's new bytes and what it is; `None` for a file that is not ours.
fn changed(bytes: &[u8], ours: usize, wheel: bool) -> Result<Option<(&'static str, Vec<u8>)>, String> {
    let tile = holds(&bytes[..bytes.len().min(HEAD)], TILE_ID);
    let inputs_file = holds(&bytes[..bytes.len().min(HEAD)], INPUTS_ROOT);
    if !tile && !inputs_file && !(holds(bytes, "SV_ContentList") && holds(bytes, "VSP_ContentList")) {
        return Ok(None);
    }
    let mut doc = rbf::read(bytes)?;
    if doc.version.is_none() {
        return Err("the older RBF variant".into());
    }
    let what = if inputs_file {
        inputs(&mut doc.root).ok_or("the radio menu's inputs are not as expected")?;
        "the radio menu's inputs"
    } else if tile {
        tile_layout(&mut doc.root).ok_or("the station tile is not as expected")?;
        "the station tile"
    } else {
        menu_layout(&mut doc.root, GAME_STATIONS + ours, wheel)?;
        MENU
    };
    Ok(Some((what, doc.write()?)))
}

/// The panel's own side for `count` tiles in a circle, and the scale that
/// makes it [`WHEEL`] on screen. The tiles' centres lie on a circle one tile
/// smaller than the panel.
fn size_for(count: usize) -> (f64, f64) {
    let side = (TILE + count as f64 * (TILE + GAP) / std::f64::consts::PI).max(WHEEL).ceil();
    (side, WHEEL / side)
}

/// Our holder of the wheel, the first of the menu's stacked parts, and where
/// the bindings of a tile, in either view, find it.
const HOLDER: &str = "PAN_Slopcast_Wheel";
const HOLDER_SHOWN: &str = "hud_quick_select.Children.MV_HudQuickSelect.Children.SCRN_HudQuickSelect.Children.SUB_Audio.Children.SFZ_ContentArea.Children.VB_ContentAreaInventory.Children.PAN_ContentAreaInventory.Children.SP_Inventory.Children.PAN_Slopcast_Wheel.Visible";

/// A binding of the element's own `member` to the flag at `path`.
fn link(member: &str, path: &str, inverted: bool) -> Node {
    let kind = if path.starts_with('^') { "PATH_LOCAL" } else { "PATH_ABSOLUTE" };
    let mut parts = vec![
        element("MemberPath", vec![text("PathType", "PATH_LOCAL"), text("Path", member)]),
        element("BindingSetup", vec![text("PathType", kind), text("Path", path)]),
    ];
    if inverted {
        parts.push(typed("Converter", "rage__fwuiBoolValueConversion", vec![flag("Invert", true)]));
    }
    element("Item", parts)
}

/// Adds a binding to those `at` has, if any.
fn bind(at: &mut Node, link: Node) -> Option<()> {
    if let Some(set) = at.child_mut("BindingSet") {
        return set.child_mut("LinkRequests")?.push(link);
    }
    // Where the title has it: after the layout and the behaviours.
    let all = at.children_mut()?;
    let after = all.iter().rposition(|c| [".type", "type", "LayoutParams", "BehaviorSet"].contains(&c.name())).map_or(0, |i| i + 1);
    all.insert(after, element("BindingSet", vec![element("LinkRequests", vec![link])]));
    Some(())
}

/// The menu with both views: the wheel's holder before the row, and what is
/// the row's alone shown while the holder is not.
/// A path's `^` goes up one step, and an element's children are a step.
fn menu_layout(root: &mut Node, count: usize, shown: bool) -> Result<(), String> {
    // The screen's other parts (weapons) reuse names; the subscreen prefab
    // has no name of its own at its top.
    let audio = if root.named_mut("SUB_Audio").is_some() { root.named_mut("SUB_Audio").ok_or("no SUB_Audio")? } else { root };
    let part = |at: &mut Node, name: &str, member: &str, path: &str| {
        at.named_mut(name).and_then(|n| bind(n, link(member, path, true))).ok_or_else(|| format!("no {name}"))
    };
    let strip = audio.named_mut("SV_ContentList").ok_or("no SV_ContentList")?;
    let wheel = wheel(strip, count).ok_or("the station strip is not as expected")?;
    let up = |steps: usize| format!("{}{HOLDER}.Visible", "^.".repeat(steps));
    part(audio, "PAN_ContentListWrapper", "Visible", &up(1))?;
    part(audio, "SV_ContentList", "BehaviorSet.Behaviors.navigable.Enabled", &up(3))?;
    part(audio, "SBAR_TrayScrollBar", "Visible", &up(5))?;
    let stack = audio.named_mut("SP_Inventory").and_then(|n| n.child_mut("Children")).and_then(Node::children_mut).ok_or("no SP_Inventory")?;
    if !stack.iter().any(|c| c.child_text("Name") == Some("SUB_TrackListContainer")) {
        return Err("no track list".into());
    }
    stack.insert(0, holder(wheel, shown));
    Ok(())
}

/// The wheel's place in the stack. What is stacked below is pulled up into
/// its middle.
fn holder(wheel: Node, shown: bool) -> Node {
    let mut layout = centred(WHEEL);
    layout.insert(0, number("bottomMargin", WHEEL / 2.0 - TEXT_RISE - STACK_PADDING - WHEEL));
    layout.retain(|n| n.name() != "verticalAlignment");
    layout.push(text("verticalAlignment", "VALIGN_TOP"));
    // The track list opens over the wheel; the title dims its row for it.
    let dim = typed("Item", "UICircle", vec![
        element("LayoutParams", centred(WHEEL)),
        element("BindingSet", vec![element("LinkRequests", vec![link("Visible", "^.^.^.SUB_TrackListContainer.Visible", false)])]),
        text("Name", "CIRC_Slopcast_Dim"),
        colour("FillProperties", "COLOR_BLACK", 70, vec![]),
    ]);
    typed("Item", "rage__fwuiPanel", vec![
        element("LayoutParams", layout),
        text("Name", HOLDER),
        flag("Visible", shown),
        element("Children", vec![wheel, dim]),
    ])
}

/// The radial panel for the list of `strip`, the title's row.
fn wheel(strip: &mut Node, count: usize) -> Option<Node> {
    if strip.kind() != Some("rage__fwuiSeamlessScrollViewer") {
        return None;
    }
    let mut behaviors = strip.child("BehaviorSet")?.clone();
    behaviors.child_mut("Behaviors")?.push(typed("Item", "uiTransformationPivotBehavior", vec![
        text("horizontalPivot", "TRANSFORMATION_PIVOT_H_CENTER"),
        text("verticalPivot", "TRANSFORMATION_PIVOT_V_CENTER"),
        text("transformationToApply", "TRANSFORMATION_SCALE"),
    ]))?;
    let list = strip.named_mut("VSP_ContentList")?;
    let mut binding = list.child("BindingSet")?.clone();
    // The strip makes only the tiles in view; a wheel shows them all.
    binding.child_mut("LinkRequests")?.child_mut("Item")?.child_mut("Converter")?.set_kind("rage__fwuiUIItemCreatorConversion")?;
    binding.child_mut("LinkRequests")?.push(link("BehaviorSet.Behaviors.navigable.Enabled", "^.^.Visible", false))?;
    let (side, scale) = size_for(count);
    // Its unscaled size is larger than its place: the margins take the rest.
    let margin = (WHEEL - side) / 2.0;
    Some(typed("Item", "rage__fwuiRadialPanel", vec![
        element("LayoutParams", vec![
            number("leftMargin", margin),
            number("topMargin", margin),
            number("rightMargin", margin),
            number("bottomMargin", margin),
            number("width", side),
            number("height", side),
            text("widthContentMode", "CONTENT_MODE_RAW"),
            text("heightContentMode", "CONTENT_MODE_RAW"),
            text("horizontalAlignment", "HALIGN_CENTER"),
            text("verticalAlignment", "VALIGN_CENTER"),
        ]),
        behaviors,
        binding,
        typed("SpecializedLayoutParams", "rage__RadialPanelParams", vec![
            pair("StartEndDegrees", 0.0, 360.0),
            text("ChildrenArrangement", "COLLAPSABLE"),
            text("SelectionMethod", "ANGLE"),
        ]),
        pair("Scale", scale, scale),
        text("Name", "RPAN_Slopcast_Stations"),
    ]))
}

/// A square of this side in the middle of its parent.
fn centred(side: f64) -> Vec<Node> {
    vec![
        number("width", side),
        number("height", side),
        text("widthContentMode", "CONTENT_MODE_RAW"),
        text("heightContentMode", "CONTENT_MODE_RAW"),
        text("horizontalAlignment", "HALIGN_CENTER"),
        text("verticalAlignment", "VALIGN_CENTER"),
    ]
}

/// A shape seen while the tile's focus, read at `path`, is `focused`.
fn on_focus(kind: &str, name: &str, path: &str, focused: bool, layout: Vec<Node>, look: Vec<Node>) -> Node {
    let mut parts = vec![
        element("LayoutParams", layout),
        element("BindingSet", vec![element("LinkRequests", vec![link("Visible", path, !focused)])]),
        text("Name", name),
    ];
    parts.extend(look);
    typed("Item", kind, parts)
}

fn colour(properties: &str, colour: &str, alpha: i64, mut more: Vec<Node>) -> Node {
    more.insert(0, typed("FillParameters", "rage__fwuiSolidColorParameters", vec![text("Color", colour), whole("Alpha", alpha)]));
    element(properties, more)
}

/// Gives the tile a second look, for the wheel: the logo cut round, a frame
/// when it is focused, dimmed when it is not. The title's own look is hidden
/// meanwhile, and as it was in the row.
/// The logo is cut as the title's own round icons are: by a circle beside it
/// that masks it.
fn tile_layout(root: &mut Node) -> Option<()> {
    let tile = root.child_mut("PrefabObject")?.child_mut("Children")?;
    let square = tile.named_mut("PAN_VisualSize")?;
    let mut visual = square.clone();
    bind(square, link("Visible", HOLDER_SHOWN, true))?;
    visual.set(text("Name", "PAN_Slopcast_Logo"))?;
    // The logo's style is its size (216) and nothing else.
    let logo = visual.named_mut("IMG_Item")?.children_mut()?;
    logo.retain(|c| c.name() != "Style");
    logo.insert(1, element("LayoutParams", centred(LOGO)));
    visual.set(element("LayoutParams", centred(LOGO)))?;
    // Only what is drawn on its own can be masked.
    visual.set(element("BehaviorSet", vec![element("Behaviors", vec![typed("Item", "rage__fwuiDisplayObjectBehavior", vec![
        text("SymbolName", "flash.display.Sprite"),
    ])])]))?;
    visual.child_mut("Children")?.push(on_focus(
        "UIRectangle",
        "RECT_Dimmed",
        "^.^.^.^.^.^.BehaviorSet.Behaviors.focusable.Focused",
        false,
        vec![
            text("widthContentMode", "CONTENT_MODE_AUTO"),
            text("heightContentMode", "CONTENT_MODE_AUTO"),
            text("horizontalAlignment", "HALIGN_STRETCH"),
            text("verticalAlignment", "VALIGN_STRETCH"),
        ],
        vec![colour("FillProperties", "COLOR_BLACK", DIMMED, vec![])],
    ))?;
    let mask = typed("Item", "UICircle", vec![
        element("LayoutParams", centred(LOGO)),
        element("BehaviorSet", vec![element("Behaviors", vec![typed("Item", "uiMaskBehavior", vec![
            element("Context", vec![text("Path", "^.PAN_Slopcast_Logo")]),
        ])])]),
        text("Name", "CIRC_Logo_Mask"),
    ]);
    let frame = on_focus(
        "UICircle",
        "CIRC_Focus_Outline",
        "^.^.^.^.BehaviorSet.Behaviors.focusable.Focused",
        true,
        centred(FRAME),
        vec![
            colour("StrokeProperties", "COLOR_PURE_WHITE", 100, vec![number("Thickness", FRAME_THICKNESS)]),
            colour("FillProperties", "COLOR_PURE_WHITE", 0, vec![]),
        ],
    );
    tile.push(typed("Item", "rage__fwuiPanel", vec![
        element("LayoutParams", centred(TILE)),
        element("BindingSet", vec![element("LinkRequests", vec![link("Visible", HOLDER_SHOWN, false)])]),
        text("Name", "PAN_Slopcast_Round"),
        element("Children", vec![visual, mask, frame]),
    ]))
}

const INPUTS_ROOT: &str = "rage__fwuiInputContextCollection";
const STICK: &str = "INPUT_HUD_QUICK_SELECT_STICK_";

/// Adds to the radio menu what the wheel needs: the right stick (and the
/// mouse, which larp makes one) points at a station as it does at a weapon,
/// read as [`analog`] does, and the d-pad changes pages. The title's own steps
/// and pages with the stick stay; [`aim`] turns them off for the wheel.
fn inputs(root: &mut Node) -> Option<()> {
    let menus = root.child_mut("Resources")?.children_mut()?;
    let menu = menus.iter_mut().find(|m| m.child_text("ID") == Some("HUD_QUICK_SELECT_MENU_AUDIO"))?;
    let actions = menu.child_mut("navigationActions")?;
    let all = actions.children();
    let on_tray = |a: &&Node| a.child("Message").and_then(|m| m.child_text("NavigationId")) == Some("AudioMenuTray");
    let steps = all.iter().find(on_tray)?.child("xAxisElements")?.children();
    if steps.iter().filter(|e| e.child_text("inputType").is_some_and(|t| t.starts_with(STICK))).count() != 2 {
        return None;
    }
    let mut pages = all.iter().find(|a| a.child("Message").is_some_and(|m| m.child("NavigationId").is_none()))?.clone();
    let mut turned = 0;
    for e in pages.child_mut("yAxisElements")?.children_mut()? {
        let to = match e.child_text("inputType")?.strip_prefix(STICK)? {
            "UP" => "INPUT_HUD_QUICK_SELECT_AUDIO_UP",
            "DOWN" => "INPUT_HUD_QUICK_SELECT_AUDIO_DOWN",
            _ => return None,
        };
        e.set(text("inputType", to))?;
        turned += 1;
    }
    if turned != 2 {
        return None;
    }
    pages.set(text("inputGroup", "INPUTGROUP_GAME_MENU_UD"))?;
    actions.push(pages)?;
    actions.push(typed("Item", "uiInputContextAnalogMoveAction", vec![
        flag("UseRawValues", true),
        typed("Message", "rage__fwuiInputMessageAnalogInput", vec![text("NavigationId", "AudioMenuTray")]),
        text("inputGroup", "INPUTGROUP_HUD_QUICK_SELECT_RSTICK_ALL"),
        flag("inputExclusive", false),
        text("xInputType", "INPUT_HUD_QUICK_SELECT_STICK_RIGHT"),
        text("yInputType", "INPUT_HUD_QUICK_SELECT_STICK_DOWN"),
    ]))
}

// ---- the stick ----

/// In an analog action: its message, its two inputs' numbers, whether it
/// takes the values as they are, and the values it last sent; its size, and
/// `send(action, values, time) -> sent` in its vtable.
const ACTION_MESSAGE: usize = 0x8;
const ACTION_X: usize = 0x24;
const ACTION_Y: usize = 0x28;
const ACTION_RAW: usize = 0x2c;
const ACTION_SENT: usize = 0x30;
const ACTION_SIZE: usize = 0x38;
const ACTION_SEND: usize = 0x58;
/// How far the stick is pushed before it points at anything.
const POINTS_FROM: f32 = 0.5;

/// The whole right stick's two inputs are numbered this far under its right half.
const WHOLE_X: i32 = 21;
const WHOLE_Y: i32 = 20;

/// In the title's controls: where each input's control is (`{u16 index, u8
/// generation, u8}` by input number), and the menus' lists of inputs that
/// are on (`{u32 capacity, u32 count, pointer}` of [`MENU_SIZE`]).
const PAD_CONTROLS: usize = 0x304;
const PAD_INPUTS: usize = 0x2a50;
const PAD_GENERATION: usize = 0x2a45;
/// Set, the title works out again which inputs are on (else only when the
/// menus change).
const PAD_CHANGED: usize = 0x2a47;
const PAD_MENUS: usize = 0x27d0;
/// A menu's: its list of controls (`{u32 capacity, u32 count, *u16}`) first,
/// its name's hash.
const MENU_SIZE: usize = 0x98;
const MENU_NAME: usize = 0x84;
/// `HudQuickSelectMenuAudio`.
const RADIO_MENU: u32 = 0x2fa3_a5a7;
/// The calls in [`ANALOG_UPDATE`] that answer the controls it reads: for an
/// action whose +0x14 is set, and for the others.
const ACTION_PLAYER: usize = 0x14;
const PAD_CALLS: [usize; 2] = [0x8e, 0x85];
static AXES_LOGGED: AtomicBool = AtomicBool::new(false);

type Time = [u64; 4];
type Analog = extern "C" fn(usize, usize, *const Time, *const [usize; 2]) -> u32;
type Send = extern "C" fn(usize, *const [f32; 2], *const Time) -> u32;

extern "C" fn sent(_action: usize, _values: *const [f32; 2], _time: *const Time) -> u32 {
    1
}

extern "C" fn open(_context: usize, _message: *const u32, _: usize) -> bool {
    true
}

/// In place of the analog action's update. Ours names the right and down
/// halves of the stick, which read 0 until pushed halfway: it turns the whole
/// axes on instead ([`aim`]) and reads those. In the row it does nothing.
/// The four halves' numbers follow each other: left, right, up, down; no
/// other action has two inputs that far apart.
extern "C" fn analog(action: usize, unknown: usize, time: *const Time, gate: *const [usize; 2]) -> u32 {
    // SAFETY: the title's own action, on its thread; the trampoline, set
    // before the detour was written.
    unsafe {
        let original: Analog = std::mem::transmute(ANALOG_ORIGINAL.load(Ordering::Acquire));
        let at = |offset: usize| ((action + offset) as *const i32).read();
        let (right, down) = (at(ACTION_X), at(ACTION_Y));
        if right <= WHOLE_X || down != right + 2 {
            return original(action, unknown, time, gate);
        }
        let pad = controls(action);
        let wheel = ACTIVE.load(Ordering::Acquire);
        // As the title asks whether anyone takes the message now.
        let message = ((action + ACTION_MESSAGE) as *const usize).read();
        let mut id = 0u32;
        if message != 0 {
            let name: extern "C" fn(usize, *mut u32) = std::mem::transmute(method(message, 0x8));
            name(message, &mut id);
        }
        let [context, ask] = gate.read();
        let taken = wheel && if context != 0 {
            std::mem::transmute::<usize, extern "C" fn(usize, *const u32, usize) -> bool>(ask)(context, &id, 0)
        } else {
            std::mem::transmute::<usize, extern "C" fn(*const u32, usize) -> bool>(ask)(&id, 0)
        };
        // The row and the track list step with the stick, as the title has it.
        let on = pad.map(|pad| aim(pad, right, taken));
        if !taken {
            return 0;
        }
        // The title's update reads two inputs into the action it is given.
        let read = |x: i32, y: i32| -> [f32; 2] {
            let mut table = [0usize; 16];
            table[ACTION_SEND / 8] = sent as *const () as usize;
            let mut copy = [0u64; ACTION_SIZE / 8];
            std::ptr::copy_nonoverlapping(action as *const u64, copy.as_mut_ptr(), copy.len());
            let own = copy.as_mut_ptr() as usize;
            (own as *mut usize).write(table.as_ptr() as usize);
            ((own + ACTION_MESSAGE) as *mut usize).write(0);
            ((own + ACTION_X) as *mut i32).write(x);
            ((own + ACTION_Y) as *mut i32).write(y);
            ((own + ACTION_RAW) as *mut u8).write(1);
            ((own + ACTION_SENT) as *mut [f32; 2]).write([0.0; 2]);
            let gate = [1, open as *const () as usize];
            original(own, unknown, time, &gate);
            ((own + ACTION_SENT) as *const [f32; 2]).read()
        };
        if pad.is_some() {
            crate::radiomouse::open();
            if on != Some(Ok(false)) && !AXES_LOGGED.swap(true, Ordering::Relaxed) {
                tracing::info!("radio wheel: the whole stick in the radio menu: {on:?}");
            }
        }
        let whole = read(right - WHOLE_X, right - WHOLE_Y);
        let stick = if whole == [0.0; 2] { halves(read(right, down), read(right - 1, right + 1)) } else { whole };
        // The stick first (larp's own mouse, with its key held, is one too).
        let to = if let Some(to) = direction(stick, POINTS_FROM) {
            crate::radiomouse::set(to);
            to
        } else if let Some(to) = pad.and_then(|_| crate::radiomouse::moved()).and_then(|at| direction(at, 0.0)) {
            to
        } else {
            return 0;
        };
        let send: Send = std::mem::transmute(method(action, ACTION_SEND));
        let time = time.read_unaligned();
        send(action, &to, &time)
    }
}

/// The title's controls the action reads, as its update asks for them.
///
/// # Safety
/// `action` is the title's.
unsafe fn controls(action: usize) -> Option<usize> {
    let image = IMAGE.load(Ordering::Acquire);
    if image == 0 {
        return None;
    }
    // SAFETY: inside the title's function, as its signature found it.
    unsafe {
        let own = ((action + ACTION_PLAYER) as *const u32).read() != 0;
        let call = image + ANALOG_UPDATE + PAD_CALLS[own as usize];
        if (call as *const u8).read() != 0xe8 {
            return None;
        }
        let to = (call + 5).wrapping_add_signed(((call + 1) as *const i32).read_unaligned() as isize);
        let pad = std::mem::transmute::<usize, extern "C" fn(u8) -> usize>(to)(1);
        (pad != 0).then_some(pad)
    }
}

/// Has the radio menu read the whole stick (`whole`) or its four halves, as
/// the title does: an input that is not in the menu's own list of controls
/// reads 0, so the ones not wanted go and the others take the room at its end.
/// `right` is the right half's input. `Ok(true)` when the list changed.
///
/// # Safety
/// `pad` is the title's controls, on the thread that updates them.
unsafe fn aim(pad: usize, right: i32, whole: bool) -> Result<bool, &'static str> {
    // SAFETY: the title's own lists, each inside its count.
    unsafe {
        let controls = u32_at(pad + PAD_CONTROLS);
        let generation = ((pad + PAD_GENERATION) as *const u8).read();
        let control = |input: i32| {
            let [low, high, of, _] = u32_at(pad + PAD_INPUTS + 4 * input as usize).to_le_bytes();
            let c = u16::from_le_bytes([low, high]);
            if of != generation || u32::from(c) >= controls { Err("the stick has no control") } else { Ok(c) }
        };
        let axes = [control(right - WHOLE_X)?, control(right - WHOLE_Y)?];
        // Left, right, up, down.
        let parts = [control(right - 1)?, control(right)?, control(right + 1)?, control(right + 2)?];
        let (on, off): (&[u16], &[u16]) = if whole { (&axes, &parts) } else { (&parts, &axes) };
        let (menus, count) = (u64_at(pad + PAD_MENUS + 8) as usize, u32_at(pad + PAD_MENUS + 4) as usize);
        if menus == 0 || count > 4096 {
            return Err("no menus");
        }
        let menu = (0..count).map(|i| menus + i * MENU_SIZE).find(|m| u32_at(m + MENU_NAME) == RADIO_MENU).ok_or("no radio menu")?;
        let (room, held, list) = (u32_at(menu), u32_at(menu + 4), u64_at(menu + 8) as *mut u16);
        if list.is_null() || held > room || room > 4096 {
            return Err("the radio menu's list is not as expected");
        }
        let old = std::slice::from_raw_parts(list, held as usize).to_vec();
        let mut new: Vec<u16> = old.iter().copied().filter(|c| !off.contains(c)).collect();
        for &c in on {
            if !new.contains(&c) {
                new.push(c);
            }
        }
        if new == old {
            return Ok(false);
        }
        if new.len() > room as usize {
            return Err("no room in the radio menu's list");
        }
        for (i, control) in new.iter().enumerate() {
            list.add(i).write(*control);
        }
        // The count after what it counts: the title may be reading the list.
        (*((menu + 4) as *const AtomicU32)).store(new.len() as u32, Ordering::Release);
        (*((pad + PAD_CHANGED) as *const AtomicU8)).store(1, Ordering::Release);
        Ok(true)
    }
}

/// The stick from its halves (right and down, left and up).
fn halves([right, down]: [f32; 2], [left, up]: [f32; 2]) -> [f32; 2] {
    [right.abs() - left.abs(), down.abs() - up.abs()]
}

/// The stick's direction, one long; `None` near its middle.
fn direction([x, y]: [f32; 2], from: f32) -> Option<[f32; 2]> {
    let pushed = x.hypot(y);
    (pushed > 0.0 && pushed >= from).then(|| [x / pushed, y / pushed])
}

// ---- the list ----

/// The classes the title's `as(object, &class)` (second of a vtable) is
/// asked for: a panel, and a virtual list.
const CLASS_PANEL: u32 = 0x3600_e583;
const CLASS_VIRTUAL_LIST: u32 = 0x858e_e7c3;
/// A list's events: emptied, its place moved, and filled by the script.
const LIST_EMPTIED: u32 = 0x1d5a_0c8f;
const LIST_MOVED: u32 = 0x3c2d_8b24;
const LIST_FILLED: u32 = 0x3da6_f61e;
/// The current item's index in that event.
const EVENT_ITEM: usize = 0x10;
/// In a virtual list: how many items it holds and how many there are, and
/// "hold all of them" in its vtable.
const LIST_HELD: usize = 0xfc;
const LIST_TOTAL: usize = 0x120;
/// The first item it holds and the one after the last (two u32).
const LIST_WINDOW: usize = 0x110;
const LIST_HOLD_ALL: usize = 0x38;
/// `wants_path(list) -> bool` and `set_path(list, path)` in its vtable, and
/// `path(source, out)` in the binding source's. A script's list makes the
/// path of every item's data from its own; the strip's converter tells it,
/// the plain one does not, and then the tiles find no data (no logos).
const LIST_WANTS_PATH: usize = 0x90;
const LIST_SET_PATH: usize = 0x98;
const SOURCE_PATH: usize = 0x80;
/// `item(list, index, then)` in its vtable: calls `then` with the item.
const LIST_ITEM: usize = 0x10;
/// The class of the plain list the converter asks its source for.
const CLASS_LIST: u32 = 0x8044_c160;
/// The step's place in a panel's vtable: what tells a radial panel.
const PANEL_NAVIGATE: usize = 0x308;
/// More stations than any menu has; past it the numbers are not a list's.
const MAX_ITEMS: u32 = 512;
/// The converter's answer "nothing done".
const UNCHANGED: usize = 1;

/// The title's path in its data: a pointer to the names' hashes and their
/// count, the hashes (48 at most), and the count again.
#[repr(C, align(16))]
struct Path([u32; 64]);

type Convert = extern "C" fn(usize, usize, usize, usize) -> usize;

thread_local! {
    /// Our own call has the list say it changed: that event is not another.
    static FILLING: Cell<bool> = const { Cell::new(false) };
}

/// A plain list of a virtual one's first `count` items, laid out as the
/// converter calls it: a source it asks for its list, and that list.
#[repr(C)]
struct Items {
    source: *const [usize; 8],
    items: *const [usize; 8],
    list: usize,
    count: u32,
}

/// Where `Items::items` is: the object the converter has as the list.
const ITEMS_AT: usize = std::mem::offset_of!(Items, items);

impl Items {
    fn new(list: usize, count: u32) -> (Self, Box<[[usize; 8]; 2]>) {
        let none = nothing as *const () as usize;
        let mut tables = Box::new([[none; 8]; 2]);
        tables[0][1] = items_as as *const () as usize;
        tables[1][1] = items_count as *const () as usize;
        tables[1][2] = items_item as *const () as usize;
        tables[1][4] = items_each as *const () as usize;
        (Items { source: &tables[0], items: &tables[1], list, count }, tables)
    }
}

extern "C" fn items_as(this: usize, class: *const u32) -> usize {
    // SAFETY: the converter's call on the `Items` it was given.
    if unsafe { class.read() } == CLASS_LIST { this + ITEMS_AT } else { 0 }
}

/// # Safety
/// `at` is the list part of a live `Items`.
unsafe fn items_of<'a>(at: usize) -> &'a Items {
    // SAFETY: the caller's.
    unsafe { &*((at - ITEMS_AT) as *const Items) }
}

extern "C" fn items_count(at: usize) -> u32 {
    // SAFETY: the converter's call on the list `items_as` gave it.
    unsafe { items_of(at) }.count
}

extern "C" fn items_item(at: usize, index: u32, then: usize) {
    // SAFETY: as above; the call is the virtual list's own.
    unsafe {
        let list = items_of(at).list;
        let f = (((list as *const usize).read() + LIST_ITEM) as *const usize).read();
        std::mem::transmute::<usize, extern "C" fn(usize, u32, usize)>(f)(list, index, then);
    }
}

extern "C" fn items_each(at: usize, then: usize) {
    (0..items_count(at)).for_each(|i| items_item(at, i, then));
}

/// `object` as `class`, 0 when it is not one.
///
/// # Safety
/// A live object of the title's UI.
unsafe fn cast(object: usize, class: u32) -> usize {
    if object == 0 {
        return 0;
    }
    // SAFETY: the caller's; the function only reads the class it is given.
    unsafe {
        let f = ((object as *const usize).read() as *const usize).add(1).read();
        std::mem::transmute::<usize, extern "C" fn(usize, *const u32) -> usize>(f)(object, &class)
    }
}

/// Whether `panel` is our wheel: a radial panel that selects by angle.
///
/// # Safety
/// A live panel of the title's UI.
unsafe fn is_wheel(panel: usize) -> bool {
    let step = IMAGE.load(Ordering::Acquire) + RADIAL_NAVIGATE;
    // SAFETY: the caller's; every panel's vtable is longer than this slot.
    unsafe {
        if (((panel as *const usize).read() + PANEL_NAVIGATE) as *const usize).read() != step {
            return false;
        }
        let params = ((panel + PANEL_PARAMS) as *const usize).read();
        params != 0 && ((params + PARAMS_SELECTION) as *const u32).read() == BY_ANGLE
    }
}

/// Our wheel and its virtual list, when that is what is converted.
///
/// # Safety
/// The converter's own arguments.
unsafe fn wheel_and_list(source: usize, target: usize) -> Option<(usize, usize)> {
    // SAFETY: the caller's.
    unsafe {
        let panel = cast(target, CLASS_PANEL);
        if panel == 0 || !is_wheel(panel) {
            return None;
        }
        let list = cast(source, CLASS_VIRTUAL_LIST);
        (list != 0).then_some((panel, list))
    }
}

/// How many items `list` holds and how many there are.
///
/// # Safety
/// A live virtual list.
unsafe fn held(list: usize) -> (u32, u32) {
    // SAFETY: the caller's.
    unsafe { (((list + LIST_HELD) as *const u32).read(), ((list + LIST_TOTAL) as *const u32).read()) }
}

/// The function at `slot` of `object`'s vtable.
///
/// # Safety
/// A live object whose vtable has that slot.
unsafe fn method(object: usize, slot: usize) -> usize {
    // SAFETY: the caller's.
    unsafe { (((object as *const usize).read() + slot) as *const usize).read() }
}

/// Tells `list` where its data is, as the strip's converter does before it
/// asks for the items.
///
/// # Safety
/// The converter's own source, and the virtual list it gave.
unsafe fn tell_path(source: usize, list: usize) {
    // SAFETY: the caller's; these are the title's calls at this place, with
    // the zeroed path it gives them (0xd4 bytes; ours is larger).
    unsafe {
        let wants: extern "C" fn(usize) -> u8 = std::mem::transmute(method(list, LIST_WANTS_PATH));
        if wants(list) == 0 {
            return;
        }
        let mut path = Path([0; 64]);
        let get: extern "C" fn(usize, *mut Path) -> usize = std::mem::transmute(method(source, SOURCE_PATH));
        get(source, &mut path);
        let set: extern "C" fn(usize, *const Path) = std::mem::transmute(method(list, LIST_SET_PATH));
        set(list, &path);
    }
}

/// Has the converter make the wheel's tiles anew: for every item of `list`,
/// or none (`empty`). `refill` has the list make its items again first.
///
/// # Safety
/// The converter's own arguments, and what [`wheel_and_list`] gave for them.
unsafe fn fill(conv: usize, target: usize, extra: usize, list: usize, empty: bool, refill: bool) -> usize {
    FILLING.set(true);
    // SAFETY: the caller's; the call is the one the title's converter for
    // virtual lists makes at this place.
    let result = unsafe {
        let (have, all) = held(list);
        if !empty && (refill || have < all) && all <= MAX_ITEMS {
            // After the row it may hold a part, which "all" would not widen.
            if have < all {
                ((list + LIST_WINDOW) as *mut u64).write_unaligned(0);
            }
            std::mem::transmute::<usize, extern "C" fn(usize) -> u32>(method(list, LIST_HOLD_ALL))(list);
        }
        let original: Convert = std::mem::transmute(CONVERT_ORIGINAL.load(Ordering::Acquire));
        let (items, _tables) = Items::new(list, if empty { 0 } else { held(list).1.min(MAX_ITEMS) });
        original(conv, &raw const items as usize, target, extra)
    };
    FILLING.set(false);
    result
}

/// In place of the list converter's first run.
extern "C" fn convert(conv: usize, source: usize, target: usize, extra: usize) -> usize {
    // SAFETY: the title's own arguments, live for the call.
    unsafe {
        if !FILLING.get()
            && let Some((_, list)) = wheel_and_list(source, target)
        {
            follow();
            tell_path(source, list);
            let empty = !ACTIVE.load(Ordering::Acquire);
            return fill(conv, target, extra, list, empty, !empty);
        }
        std::mem::transmute::<usize, Convert>(CONVERT_ORIGINAL.load(Ordering::Acquire))(conv, source, target, extra)
    }
}

/// In place of the list converter's run for a change of the list.
extern "C" fn list_changed(conv: usize, source: usize, target: usize, event: usize) -> usize {
    // SAFETY: the title's own arguments, live for the call.
    unsafe {
        let Some((panel, list)) = wheel_and_list(source, target) else {
            return std::mem::transmute::<usize, Convert>(CHANGED_ORIGINAL.load(Ordering::Acquire))(conv, source, target, event);
        };
        if FILLING.get() {
            return UNCHANGED;
        }
        let kind = kind_of(event);
        if kind == LIST_EMPTIED {
            follow();
            show(panel);
        }
        let (have, all) = held(list);
        let tiles = ((panel + PANEL_COUNT) as *const i32).read();
        if !ACTIVE.load(Ordering::Acquire) {
            if tiles > 0 {
                fill(conv, target, 0, list, true, false);
            }
            return UNCHANGED;
        }
        // Filled, and the tiles are all there: they show it by themselves.
        // What is left is the focus, on the current station.
        // Emptied, its tiles go now: they show items that are no more. The
        // event after it makes the new ones.
        match kind {
            LIST_MOVED => return UNCHANGED,
            LIST_FILLED if have >= all && tiles == all as i32 => {}
            _ => {
                fill(conv, target, 0, list, kind == LIST_EMPTIED, false);
            }
        }
        if kind == LIST_FILLED {
            let item = ((event + EVENT_ITEM) as *const u32).read();
            if item < held(list).1 {
                let focus: extern "C" fn(usize, u32, u32) = std::mem::transmute(IMAGE.load(Ordering::Acquire) + LIST_FOCUS);
                focus(panel, item, item);
            }
        }
        2
    }
}

/// # Safety
/// A list's event.
unsafe fn kind_of(event: usize) -> u32 {
    let mut kind = 0u32;
    // SAFETY: the caller's; the event's own "what are you".
    unsafe { std::mem::transmute::<usize, extern "C" fn(usize, *mut u32) -> usize>(method(event, 0x8))(event, &mut kind) };
    kind
}

fn u64_at(at: usize) -> u64 {
    crate::radiologohook::read::<8>(at).map_or(0, u64::from_le_bytes)
}

fn u32_at(at: usize) -> u32 {
    crate::radiologohook::read::<4>(at).map_or(0, u32::from_le_bytes)
}

// ---- which view shows ----

/// An element's parent, and its own `Visible` (not whether its parents show).
const PARENT: usize = 0x70;
const VISIBLE: usize = 0x154;
/// The row is three parts down in the stack, the wheel two.
const DEPTH: usize = 4;

/// The menu goes to the view the player wants.
fn follow() {
    let wheel = WANTED.load(Ordering::Acquire);
    if ACTIVE.swap(wheel, Ordering::AcqRel) != wheel {
        tracing::info!("radio wheel: the menu shows the {}", if wheel { "wheel" } else { "row" });
    }
}

/// The children of a panel; none when it has more than the menu's parts have.
fn children_of(panel: usize) -> Vec<usize> {
    let count = u32_at(panel + PANEL_COUNT) as usize;
    let list = u64_at(panel + PANEL_CHILDREN) as usize;
    if list == 0 || count > 16 { Vec::new() } else { (0..count).map(|i| u64_at(list + 8 * i) as usize).collect() }
}

/// The wheel's holder, from the wheel or the row up: the part of the stack
/// whose first child is the wheel. `None` for a list of another menu.
///
/// # Safety
/// A live panel of the title's UI.
unsafe fn holder_of(panel: usize) -> Option<usize> {
    let mut at = panel;
    for _ in 0..DEPTH {
        at = u64_at(at + PARENT) as usize;
        // SAFETY: a live element's parents and children are live elements.
        let stack = unsafe { cast(at, CLASS_PANEL) };
        if stack == 0 {
            // A scroll viewer is no panel; past the top there is nothing.
            if at == 0 {
                return None;
            }
            continue;
        }
        for part in children_of(stack) {
            // SAFETY: as above.
            unsafe {
                let part = cast(part, CLASS_PANEL);
                if part == 0 {
                    continue;
                }
                if let Some(&first) = children_of(part).first() {
                    let first = cast(first, CLASS_PANEL);
                    if first != 0 && is_wheel(first) {
                        return Some(part);
                    }
                }
            }
        }
    }
    None
}

/// Shows the view the menu is in; the layout's bindings follow the holder.
///
/// # Safety
/// The wheel or the row, live, on the UI's thread.
unsafe fn show(panel: usize) {
    let wheel = ACTIVE.load(Ordering::Acquire);
    // SAFETY: the caller's.
    unsafe {
        let Some(holder) = holder_of(panel) else { return };
        if ((holder + VISIBLE) as *const u8).read() != u8::from(wheel) {
            let set: extern "C" fn(usize, bool) = std::mem::transmute(IMAGE.load(Ordering::Acquire) + SET_VISIBLE);
            set(holder, wheel);
        }
    }
}

/// What a converter answers when it did its work.
const CHANGED: usize = 2;

/// In place of the row converter's first run: none while the wheel shows.
extern "C" fn row_convert(conv: usize, source: usize, target: usize, extra: usize) -> usize {
    // SAFETY: the title's own arguments, live for the call.
    unsafe {
        let panel = cast(target, CLASS_PANEL);
        if panel != 0 && READY.load(Ordering::Acquire) && holder_of(panel).is_some() {
            follow();
            if ACTIVE.load(Ordering::Acquire) {
                return CHANGED;
            }
            ROW.store(panel, Ordering::Release);
        }
        std::mem::transmute::<usize, Convert>(ROW_CONVERT_ORIGINAL.load(Ordering::Acquire))(conv, source, target, extra)
    }
}

/// What the row does with a list's event.
#[derive(Debug, PartialEq)]
enum Row {
    /// The title's own.
    Title,
    /// Its converter's first run, which the wheel kept from it.
    Start,
    Nothing,
}

fn row_does(wheel: bool, started: bool, emptied: bool, tiles: i32) -> Row {
    match (wheel, emptied) {
        // Its tiles go with the list's items, whoever has the list next.
        (_, true) if tiles > 0 => Row::Title,
        (true, _) => Row::Nothing,
        (false, _) if started => Row::Title,
        (false, true) => Row::Nothing,
        (false, false) => Row::Start,
    }
}

/// In place of the row converter's run for a change of the list.
extern "C" fn row_changed(conv: usize, source: usize, target: usize, event: usize) -> usize {
    // SAFETY: the title's own arguments, live for the call.
    unsafe {
        let original: Convert = std::mem::transmute(ROW_CHANGED_ORIGINAL.load(Ordering::Acquire));
        let panel = cast(target, CLASS_PANEL);
        if panel == 0 || !READY.load(Ordering::Acquire) || holder_of(panel).is_none() {
            return original(conv, source, target, event);
        }
        let emptied = kind_of(event) == LIST_EMPTIED;
        if emptied {
            follow();
            show(panel);
        }
        let wheel = ACTIVE.load(Ordering::Acquire);
        if wheel {
            ROW.store(0, Ordering::Release);
        }
        let tiles = ((panel + PANEL_COUNT) as *const i32).read();
        match row_does(wheel, ROW.load(Ordering::Acquire) == panel, emptied, tiles) {
            Row::Title => original(conv, source, target, event),
            Row::Nothing => UNCHANGED,
            Row::Start => {
                // First: the converter has the list tell of changes itself.
                ROW.store(panel, Ordering::Release);
                let start: Convert = std::mem::transmute(ROW_CONVERT_ORIGINAL.load(Ordering::Acquire));
                start(conv, source, target, 0)
            }
        }
    }
}

// ---- the step ----

/// The panel's child count (i32) and array, a child's shown flag, and the
/// panel's layout parameters with their selection method.
const PANEL_COUNT: usize = 0x16c;
const PANEL_CHILDREN: usize = 0x170;
const CHILD_SHOWN: usize = 0x155;
const PANEL_PARAMS: usize = 0xe8;
const PARAMS_SELECTION: usize = 0x30;
/// `ANGLE`: only our wheel; the title's weapon wheels are `EXPLICIT` (1).
const BY_ANGLE: u32 = 0;

/// What the title passes for a step: the navigation's record of its focus
/// (not the focused child), the direction, and the focused column, which our
/// steps and the title's own request for the first focus set to the index.
#[repr(C)]
struct Step {
    focus: usize,
    unknown: i32,
    x: i32,
    y: i32,
    column: i32,
}

/// The focused child's index in the focus record; negative when unknown.
const FOCUS_INDEX: usize = 0xd8;

/// Where a step goes: the child, and its index as item, column and row.
#[repr(C)]
#[derive(Debug, PartialEq)]
struct Target {
    child: usize,
    index: [i32; 4],
}

type Navigate = extern "C" fn(usize, *mut Target, *const Step) -> *mut Target;

/// In place of the radial panel's step.
extern "C" fn navigate(panel: usize, out: *mut Target, step: *const Step) -> *mut Target {
    // SAFETY: the title's own panel and step, live for the call.
    unsafe {
        let params = ((panel + PANEL_PARAMS) as *const usize).read();
        if params == 0 || ((params + PARAMS_SELECTION) as *const u32).read() != BY_ANGLE {
            let original: Navigate = std::mem::transmute(NAVIGATE_ORIGINAL.load(Ordering::Acquire));
            return original(panel, out, step);
        }
        let count = ((panel + PANEL_COUNT) as *const i32).read().max(0) as usize;
        let list = ((panel + PANEL_CHILDREN) as *const *const usize).read();
        let children: &[usize] = if list.is_null() || count == 0 { &[] } else { std::slice::from_raw_parts(list, count) };
        let shown = |c: usize| c != 0 && ((c + CHILD_SHOWN) as *const u8).read() == 1;
        let index = if (*step).focus == 0 { -1 } else { (((*step).focus + FOCUS_INDEX) as *const i32).read() };
        let column = (*step).column;
        let from = [index, column].into_iter().filter_map(|i| usize::try_from(i).ok()).find(|&i| i < count);
        let to = next(children, shown, from, (*step).x);
        out.write(match to {
            Some(i) => Target { child: children[i], index: [i as i32; 4] },
            None => Target { child: 0, index: [-1; 4] },
        });
    }
    out
}

/// The shown child one step on from `from` in the direction of `x`, round the circle; the first
/// (or last) one when none of them has the focus.
fn next(children: &[usize], shown: impl Fn(usize) -> bool, from: Option<usize>, x: i32) -> Option<usize> {
    let n = children.len();
    if x == 0 || n == 0 {
        return None;
    }
    let forward = x > 0;
    let from = from.unwrap_or(if forward { n - 1 } else { 0 });
    (1..=n).map(|k| if forward { (from + k) % n } else { (from + n - k) % n }).find(|&i| shown(children[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_goes_round_the_circle_over_hidden_tiles() {
        let c = [10, 11, 12, 13];
        let all = |_| true;
        assert_eq!(next(&c, all, Some(0), 1), Some(1));
        assert_eq!(next(&c, all, Some(3), 1), Some(0));
        assert_eq!(next(&c, all, Some(0), -1), Some(3));
        assert_eq!(next(&c, |x| x != 11, Some(0), 1), Some(2));
        assert_eq!(next(&c, all, None, 1), Some(0));
        assert_eq!(next(&c, all, None, -1), Some(3));
        assert_eq!(next(&c, all, Some(0), 0), None);
        assert_eq!(next(&c, |_| false, Some(0), 1), None);
        assert_eq!(next(&[], all, None, 1), None);
    }

    /// The whole hook on a panel and a focus record laid out as the title's:
    /// a step from each tile, and from the column when there is no index.
    #[test]
    fn a_step_starts_at_the_focused_tile() {
        let mut child = [0u8; 0x160];
        child[CHILD_SHOWN] = 1;
        let children = [child.as_ptr() as usize; 25];
        let params = [0u8; 0x40];
        let mut panel = [0u64; 0x40];
        let mut focus = [0u64; 0x20];
        panel[PANEL_PARAMS / 8] = params.as_ptr() as u64;
        panel[PANEL_CHILDREN / 8] = children.as_ptr() as u64;
        // The count is the upper half of the word before the array.
        panel[PANEL_COUNT / 8] = 25 << 32;
        for (index, column, x, want) in [(0, 0, 1, 1), (7, 3, 1, 8), (7, 3, -1, 6), (24, 24, 1, 0), (0, 0, -1, 24), (-1, 9, 1, 10), (-1, -1, 1, 0)] {
            focus[FOCUS_INDEX / 8] = u64::from(index as u32);
            let step = Step { focus: focus.as_ptr() as usize, unknown: 0, x, y: 0, column };
            let mut out = Target { child: 1, index: [9; 4] };
            navigate(panel.as_ptr() as usize, &mut out, &step);
            assert_eq!(out.index, [want; 4], "from {index}/{column} by {x}");
        }
    }

    #[test]
    fn the_tiles_of_any_count_fit_without_touching() {
        for n in [1, 23, 30, 54, 77] {
            let (side, scale) = size_for(n);
            assert!((side * scale - WHEEL).abs() < 0.01);
            let chord = (side - TILE) * (std::f64::consts::PI / n as f64).sin();
            assert!(n < 8 || chord > TILE, "{n}: {chord}");
        }
    }

    #[test]
    fn the_stream_is_laid_out_as_the_title_reads_it() {
        use std::mem::offset_of;
        assert_eq!((offset_of!(Stream, buffer), offset_of!(Stream, start), offset_of!(Stream, at), offset_of!(Stream, end), offset_of!(Stream, size)), (0x10, 0x18, 0x20, 0x24, 0x28));
        assert_eq!((offset_of!(Step, x), offset_of!(Step, y), offset_of!(Step, column), size_of::<Target>()), (0xc, 0x10, 0x14, 0x18));
    }

    /// A virtual list as the title's: count and item in its vtable, items
    /// given to a `{context, function}` pair.
    extern "C" fn fake_item(_list: usize, index: u32, then: usize) {
        // SAFETY: the pair the test passes.
        unsafe {
            let [context, f] = (then as *const [usize; 2]).read();
            std::mem::transmute::<usize, extern "C" fn(usize, usize)>(f)(context, 100 + index as usize);
        }
    }

    extern "C" fn take(context: usize, item: usize) {
        // SAFETY: the vector the test passes.
        unsafe { (*(context as *mut Vec<usize>)).push(item) }
    }

    #[test]
    fn the_converter_is_given_every_item_of_the_list_inside() {
        let table = [0usize, 0, fake_item as *const () as usize];
        let list = &raw const table;
        let at = &raw const list as usize;
        for n in [0u32, 1, 5, 25] {
            let (items, _tables) = Items::new(at, n);
            let mut got: Vec<usize> = Vec::new();
            let then = [&raw mut got as usize, take as *const () as usize];
            // As the converter calls it, through the vtables.
            // SAFETY: the objects above, live here.
            unsafe {
                let source = &raw const items as usize;
                assert_eq!(cast(source, CLASS_VIRTUAL_LIST), 0);
                let plain = cast(source, CLASS_LIST);
                let slot = |i: usize| ((plain as *const usize).read() as *const usize).add(i).read();
                assert_eq!(std::mem::transmute::<usize, extern "C" fn(usize) -> u32>(slot(1))(plain), n);
                std::mem::transmute::<usize, extern "C" fn(usize, usize)>(slot(4))(plain, &raw const then as usize);
                if n > 3 {
                    std::mem::transmute::<usize, extern "C" fn(usize, u32, usize)>(slot(2))(plain, 3, &raw const then as usize);
                }
            }
            let mut want: Vec<usize> = (0..n as usize).map(|i| 100 + i).collect();
            if n > 3 {
                want.push(103);
            }
            assert_eq!(got, want);
        }
    }

    #[test]
    fn another_file_is_left_alone() {
        let doc = rbf::Document { version: Some(1), root: element("UIMovieView", vec![text("Name", "MV_Other")]) };
        assert_eq!(changed(&doc.write().unwrap(), 0, true), Ok(None));
    }

    #[test]
    fn a_stick_reaches_every_station_and_a_small_push_none() {
        assert_eq!(direction([0.3, 0.3], POINTS_FROM), None);
        for i in 0..25 {
            let (sin, cos) = (i as f32 * std::f32::consts::TAU / 25.0).sin_cos();
            let [x, y] = direction([0.7 * sin, -0.7 * cos], POINTS_FROM).unwrap();
            assert!((x - sin).abs() < 1e-3 && (y + cos).abs() < 1e-3);
        }
        assert_eq!(halves([0.0, 0.6], [0.7, 0.0]), [-0.7, 0.6]);
    }

    #[test]
    fn the_menu_reads_the_whole_stick_or_its_halves() {
        let mut pad = vec![0u64; 0x3000 / 8];
        let mut menus = vec![0u8; MENU_SIZE * 3];
        // Left, right, up, down are 41..45; the whole stick 51, 52.
        let mut list = [5u16, 41, 42, 6, 43, 44];
        let at = pad.as_mut_ptr() as usize;
        let menu = menus.as_mut_ptr() as usize + 2 * MENU_SIZE;
        let right = WHOLE_X + 3;
        // SAFETY: inside the test's own memory.
        unsafe {
            let put = |to: usize, value: u32| (to as *mut u32).write_unaligned(value);
            let held = || std::slice::from_raw_parts(u64_at(menu + 8) as *const u16, u32_at(menu + 4) as usize).to_vec();
            assert!(aim(at, right, true).is_err());
            put(at + PAD_CONTROLS, 100);
            ((at + PAD_GENERATION) as *mut u8).write(2);
            for (input, control) in [(right - WHOLE_X, 51), (right - WHOLE_Y, 52), (right - 1, 41), (right, 42), (right + 1, 43), (right + 2, 44)] {
                put(at + PAD_INPUTS + 4 * input as usize, 0x2_0000 | control);
            }
            put(at + PAD_MENUS + 4, 3);
            ((at + PAD_MENUS + 8) as *mut usize).write(menus.as_mut_ptr() as usize);
            assert_eq!(aim(at, right, true), Err("no radio menu"));
            put(menu + MENU_NAME, RADIO_MENU);
            put(menu, 6);
            put(menu + 4, 6);
            ((menu + 8) as *mut *mut u16).write(list.as_mut_ptr());
            assert_eq!(aim(at, right, false), Ok(false));
            assert_eq!(aim(at, right, true), Ok(true));
            assert_eq!(aim(at, right, true), Ok(false));
            assert_eq!(held(), [5, 6, 51, 52]);
            assert_eq!(((at + PAD_CHANGED) as *const u8).read(), 1);
            assert_eq!(aim(at, right, false), Ok(true));
            assert_eq!(held(), [5, 6, 41, 42, 43, 44]);
            put(menu, 5);
            put(menu + 4, 2);
            assert_eq!(aim(at, right, false), Err("no room in the radio menu's list"));
        }
    }

    #[test]
    fn the_row_leaves_the_list_to_the_wheel_and_takes_it_back() {
        // Row to wheel: emptied, then nothing.
        assert_eq!(row_does(true, true, true, 25), Row::Title);
        assert_eq!(row_does(true, false, false, 0), Row::Nothing);
        // Wheel to row: starts once the list has its new items.
        assert_eq!(row_does(false, false, true, 0), Row::Nothing);
        assert_eq!(row_does(false, false, false, 0), Row::Start);
        assert_eq!(row_does(false, true, false, 11), Row::Title);
    }

    /// The title's update as far as the hook uses it: asks the gate, reads
    /// the inputs by number, sends them when any is pushed.
    extern "C" fn fake_update(action: usize, _: usize, time: *const Time, gate: *const [usize; 2]) -> u32 {
        // SAFETY: the actions of the test and the hook.
        unsafe {
            let [context, ask] = gate.read();
            assert!(std::mem::transmute::<usize, extern "C" fn(usize, *const u32, usize) -> bool>(ask)(context, &0, 0));
            let value = |offset: usize| match ((action + offset) as *const i32).read() {
                19 => 0.8f32,
                20 | 63 => 0.6,
                _ => 0.0,
            };
            let values = [value(ACTION_X), value(ACTION_Y)];
            if values == [0.0; 2] {
                return 0;
            }
            let send: Send = std::mem::transmute(method(action, ACTION_SEND));
            let answer = send(action, &values, time);
            ((action + ACTION_SENT) as *mut [f32; 2]).write(values);
            answer
        }
    }

    extern "C" fn keep(action: usize, values: *const [f32; 2], time: *const Time) -> u32 {
        // SAFETY: as above.
        unsafe {
            assert_eq!(time.read(), [1, 2, 3, 4]);
            ((action + ACTION_SENT) as *mut [f32; 2]).write(values.read());
        }
        2
    }

    #[test]
    fn our_action_sends_the_whole_stick_and_others_are_the_titles() {
        ACTIVE.store(true, Ordering::Release);
        ANALOG_ORIGINAL.store(fake_update as *const () as usize, Ordering::Release);
        let mut table = [0usize; 16];
        table[ACTION_SEND / 8] = keep as *const () as usize;
        let gate = [1, open as *const () as usize];
        // 19 and 20 the whole stick over right 40; 63 another's.
        for (x, y, want) in [(40, 42, [0.8f32, 0.6]), (63, 64, [0.6, 0.0])] {
            let mut action = [0u64; ACTION_SIZE / 8];
            action[0] = table.as_ptr() as u64;
            let at = action.as_mut_ptr() as usize;
            // SAFETY: inside the action.
            unsafe {
                ((at + ACTION_X) as *mut [i32; 2]).write([x, y]);
                assert_eq!(analog(at, 0, &[1, 2, 3, 4], &gate), 2);
                let got = ((at + ACTION_SENT) as *const [f32; 2]).read();
                assert!((got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3, "{got:?}");
            }
        }
    }

    /// The owner's own layouts, extracted read-only: `SLOPCAST_UI_DIR` names
    /// the folder of `ui_content.rpf`'s entries, `SLOPCAST_UI_OUT` one to
    /// write the changed ones to. Skipped without them.
    #[test]
    fn the_titles_layouts_are_changed_and_no_others() {
        let Ok(dir) = std::env::var("SLOPCAST_UI_DIR") else { return };
        let mut found = Vec::new();
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap().path();
            let bytes = std::fs::read(&f).unwrap();
            if !bytes.starts_with(b"RBF0") {
                continue;
            }
            assert_eq!(rbf::read(&bytes).unwrap().write().unwrap(), bytes, "{}", f.display());
            if bytes.len() < HEAD || !may_be_ours(&bytes[..HEAD]) {
                continue;
            }
            if let Some((what, new)) = changed(&bytes, 5, false).unwrap() {
                rbf::read(&new).unwrap();
                if let Ok(out) = std::env::var("SLOPCAST_UI_OUT") {
                    std::fs::write(std::path::Path::new(&out).join(f.file_name().unwrap()), &new).unwrap();
                }
                found.push(what);
            }
        }
        found.sort_unstable();
        assert_eq!(found, ["the radio menu", "the radio menu", "the radio menu's inputs", "the station tile"]);
    }
}
