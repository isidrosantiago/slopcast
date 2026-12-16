//! Script native handlers by their 64-bit ids.
//!
//! The title has no table of handlers (PATCH.md 1.2). Each handler names
//! itself: it starts `cmp dword [rcx+10h], 0; js <probe>` and the probe path
//! writes the handler's id into argument cell 0 with `mov r64, imm64`
//! (0x143e8a2d0: `mov rcx, 5C09919CEC2DCB5Dh; mov [rax], rcx`). This finds
//! every function listed in the exception directory with that shape.

use std::collections::HashMap;

use crate::image::Image;

/// `cmp dword ptr [rcx+10h], 0`: the argument count's sign test.
const ARGC_TEST: [u8; 4] = [0x83, 0x79, 0x10, 0x00];
/// How far into a handler the test may sit (bytes from its start).
const TEST_WITHIN: usize = 0x40;
/// How far after the test its `js` may sit, and the id's `mov` after the target.
const JS_WITHIN: usize = 16;
const MOV_WITHIN: usize = 48;

/// The handlers found: id -> handler RVAs (more than one: ambiguous).
#[derive(Debug, Default)]
pub struct Natives {
    pub by_id: HashMap<u64, Vec<u32>>,
}

impl Natives {
    pub fn scan(image: &Image) -> Natives {
        let mem = image.bytes();
        let mut by_id: HashMap<u64, Vec<u32>> = HashMap::new();
        for &f in &image.functions {
            if !image.is_code(f) {
                continue;
            }
            let start = f as usize;
            let Some(window) = mem.get(start..start + TEST_WITHIN + ARGC_TEST.len()) else { continue };
            let Some(k) = memchr::memmem::find(window, &ARGC_TEST) else { continue };
            let after = start + k + ARGC_TEST.len();
            let Some(target) = js_target(mem, after) else { continue };
            if !image.is_code(target as u32) {
                continue;
            }
            if let Some(id) = id_mov(mem, target) {
                by_id.entry(id).or_default().push(f);
            }
        }
        Natives { by_id }
    }

    /// The handler of `id`: `Ok(rva)`, or `Err(n)` with how many were found
    /// (0 none, 2+ ambiguous).
    pub fn handler(&self, id: u64) -> Result<u32, usize> {
        match self.by_id.get(&id).map(Vec::as_slice) {
            Some([one]) => Ok(*one),
            Some(many) => Err(many.len()),
            None => Err(0),
        }
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// The target of the first `js` within a few bytes of `from`.
fn js_target(mem: &[u8], from: usize) -> Option<usize> {
    for j in from..from + JS_WITHIN {
        match *mem.get(j)? {
            0x78 => {
                let rel = *mem.get(j + 1)? as i8;
                return Some((j as i64 + 2 + i64::from(rel)) as usize);
            }
            0x0f if *mem.get(j + 1)? == 0x88 => {
                let r = mem.get(j + 2..j + 6)?;
                let rel = i32::from_le_bytes([r[0], r[1], r[2], r[3]]);
                return Some((j as i64 + 6 + i64::from(rel)) as usize);
            }
            _ => {}
        }
    }
    None
}

/// The imm64 of the first `mov r64, imm64` (REX.W B8+r) near `from`.
fn id_mov(mem: &[u8], from: usize) -> Option<u64> {
    for q in from..from + MOV_WITHIN {
        let (rex, op) = (*mem.get(q)?, *mem.get(q + 1)?);
        if (rex == 0x48 || rex == 0x49) && (0xb8..=0xbf).contains(&op) {
            let v = mem.get(q + 2..q + 10)?;
            return Some(u64::from_le_bytes(v.try_into().ok()?));
        }
    }
    None
}
