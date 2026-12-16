//! The signature maker (feature `make`): writes signatures for a function
//! or a global of one build, to be checked into `table.rs`.
//!
//! A signature is a run of whole instructions around a place that names the
//! target (the function's own start, a call of it, or a RIP-relative operand
//! that reads it). Masked: branch and call displacements, RIP-relative
//! displacements, and stack-frame displacements (rsp/rbp based), which move
//! when code or frames change. Kept: opcodes, registers, struct
//! displacements and immediates, which are what the mod relies on. The run
//! grows until it matches exactly once in its scope.

use std::collections::HashMap;

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind, Register};

use crate::image::Image;
use crate::natives::Natives;
use crate::pattern::Pattern;

#[derive(Debug, Clone)]
struct Insn {
    rva: u32,
    bytes: Vec<Option<u8>>,
    /// RIP-relative or branch target, and where its rel32 sits in `bytes`.
    target: Option<(u32, usize)>,
}

/// A signature found for one target.
#[derive(Debug, Clone)]
pub struct Made {
    /// `Some(id)`: searched inside that native's handler; `None`: all code.
    pub native: Option<u64>,
    pub pattern: Pattern,
    /// `None`: the target is the match itself (offset 0). `Some((disp, end))`: a rel32.
    pub rel: Option<(u32, u32)>,
    /// What the place is: "start", "call", "ref".
    pub place: &'static str,
}

impl Made {
    /// The entry's Rust source (`crate::resolve::Sig`).
    pub fn rust(&self) -> String {
        let scope = match self.native {
            Some(id) => format!("Scope::Native({id:#018x})"),
            None => "Scope::Code".to_owned(),
        };
        let pick = match self.rel {
            None => "Pick::At(0)".to_owned(),
            Some((d, e)) => format!("Pick::Rel {{ disp: {d}, end: {e} }}"),
        };
        format!("Sig {{ scope: {scope}, pattern: \"{}\", pick: {pick} }}", self.pattern)
    }
}

pub struct Maker<'i, 'a> {
    image: &'i Image<'a>,
    /// Handler RVA -> id, for scoping inside handlers.
    handlers: HashMap<u32, u64>,
}

impl<'i, 'a> Maker<'i, 'a> {
    pub fn new(image: &'i Image<'a>) -> Self {
        let natives = Natives::scan(image);
        let handlers = natives.by_id.iter().filter(|(_, v)| v.len() == 1).map(|(id, v)| (v[0], *id)).collect();
        Maker { image, handlers }
    }

    fn decode(&self, start: u32) -> Vec<Insn> {
        let end = self.image.function_end(start);
        let Some(code) = self.image.read(start, (end - start) as usize) else { return Vec::new() };
        let mut d = Decoder::with_ip(64, code, u64::from(start), DecoderOptions::NONE);
        let mut out = Vec::new();
        let mut i = Instruction::default();
        while d.can_decode() {
            d.decode_out(&mut i);
            if i.is_invalid() {
                break;
            }
            let at = (i.ip() - u64::from(start)) as usize;
            let raw = &code[at..at + i.len()];
            let mut bytes: Vec<Option<u8>> = raw.iter().map(|&b| Some(b)).collect();
            let co = d.get_constant_offsets(&i);
            let mut target = None;
            if i.is_ip_rel_memory_operand() && co.has_displacement() {
                let o = co.displacement_offset();
                for b in &mut bytes[o..o + co.displacement_size()] {
                    *b = None;
                }
                target = Some((i.ip_rel_memory_address() as u32, o));
            } else if co.has_displacement() && matches!(i.memory_base(), Register::RSP | Register::RBP | Register::ESP | Register::EBP) {
                let o = co.displacement_offset();
                for b in &mut bytes[o..o + co.displacement_size()] {
                    *b = None;
                }
            }
            let near = matches!(i.op0_kind(), OpKind::NearBranch64 | OpKind::NearBranch32 | OpKind::NearBranch16);
            if near && matches!(i.flow_control(), FlowControl::Call | FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch) {
                let n = if i.len() >= 5 { 4 } else { 1 };
                let o = i.len() - n;
                for b in &mut bytes[o..] {
                    *b = None;
                }
                if n == 4 {
                    target = Some((i.near_branch_target() as u32, o));
                }
            }
            out.push(Insn { rva: i.ip() as u32, bytes, target });
        }
        out
    }

    /// Places in code that name `target`: (function start, instruction index).
    fn places(&self, target: u32, is_function: bool) -> Vec<(u32, usize, &'static str)> {
        let mut out = Vec::new();
        if is_function && self.image.functions.binary_search(&target).is_ok() {
            out.push((target, 0, "start"));
        }
        let mem = self.image.bytes();
        let mut seen_functions = Vec::new();
        for (start, end) in self.image.code_ranges() {
            let (s, e) = (start as usize, end as usize);
            for at in s..e.saturating_sub(4) {
                let rel = i32::from_le_bytes([mem[at], mem[at + 1], mem[at + 2], mem[at + 3]]);
                // The instruction ends 4, 5 or 8 bytes after its rel32 (none,
                // imm8 or imm32 after the displacement).
                let hit = [4i64, 5, 8].iter().any(|&tail| at as i64 + tail + i64::from(rel) == i64::from(target));
                if !hit {
                    continue;
                }
                if let Some(f) = self.image.function_of(at as u32)
                    && !seen_functions.contains(&f)
                {
                    seen_functions.push(f);
                }
            }
        }
        for f in seen_functions {
            for (n, insn) in self.decode(f).iter().enumerate() {
                if insn.target.is_some_and(|(t, _)| t == target) {
                    let kind = if is_function { "call" } else { "ref" };
                    out.push((f, n, kind));
                }
            }
        }
        out
    }

    fn count(&self, p: &Pattern, scope: Option<u32>) -> usize {
        match scope {
            Some(f) => {
                let end = self.image.function_end(f) as usize + p.len();
                p.find(&self.image.bytes()[f as usize..end.min(self.image.bytes().len())], 2).len()
            }
            None => self
                .image
                .code_ranges()
                .iter()
                .map(|&(s, e)| p.find(&self.image.bytes()[s as usize..(e as usize).min(self.image.bytes().len())], 2).len())
                .sum(),
        }
    }

    /// Signatures for `target`, best first: inside a native's handler when
    /// the place is in one, else over all code; shortest unique run.
    pub fn make(&self, target: u32, is_function: bool, want: usize) -> Vec<Made> {
        let mut made = Vec::new();
        let mut places = self.places(target, is_function);
        // Places in handlers first, then the function's own start, then the rest.
        places.sort_by_key(|(f, _, kind)| (!self.handlers.contains_key(f), *kind != "start"));
        for (f, n, place) in places {
            let insns = self.decode(f);
            let native = self.handlers.get(&f).copied();
            let scope = native.map(|_| f);
            let min_fixed = if native.is_some() { 8 } else { 12 };
            let mut found = None;
            'grow: for len in 1..=24usize {
                for before in 0..=len.min(n) {
                    let after = len - before;
                    if n + after > insns.len() || after == 0 {
                        continue;
                    }
                    let run = &insns[n - before..n + after];
                    let pattern = Pattern { bytes: run.iter().flat_map(|i| i.bytes.iter().copied()).collect() };
                    // A pattern may not start or end with a wildcard.
                    if pattern.bytes.first().is_none_or(Option::is_none) || pattern.fixed() < min_fixed {
                        continue;
                    }
                    if self.count(&pattern, scope) == 1 {
                        let off = (insns[n].rva - run[0].rva) as usize;
                        let rel = if place == "start" {
                            None
                        } else {
                            let (_, o) = insns[n].target.unwrap_or((0, 0));
                            Some(((off + o) as u32, (off + insns[n].bytes.len()) as u32))
                        };
                        found = Some(Made { native, pattern, rel, place });
                        break 'grow;
                    }
                }
            }
            if let Some(m) = found {
                made.push(m);
                if made.len() >= want {
                    break;
                }
            }
        }
        made
    }
}
