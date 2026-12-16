//! Resolving the mod's address list against one image, with a report.

use std::collections::HashMap;

use crate::image::Image;
use crate::natives::Natives;
use crate::pattern::Pattern;

/// Where a signature is searched.
#[derive(Debug, Clone, Copy)]
pub enum Scope {
    /// Every executable section.
    Code,
    /// Inside the handler of this native (from its start to the next listed
    /// function): a small, stable place, found by id first.
    Native(u64),
    /// Inside the function an earlier entry of the list resolved to.
    Entry(&'static str),
}

/// How the address is read from a match at `m`.
#[derive(Debug, Clone, Copy)]
pub enum Pick {
    /// `m + offset`.
    At(u32),
    /// A rel32 at `m + disp` whose instruction ends at `m + end` (a call,
    /// a jump or a RIP-relative operand).
    Rel { disp: u32, end: u32 },
}

#[derive(Debug, Clone, Copy)]
pub struct Sig {
    pub scope: Scope,
    pub pattern: &'static str,
    pub pick: Pick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A script native's handler, found by its id.
    Native,
    /// The verified script dispatch instruction inside the interpreter.
    PhoneDispatch,
    /// The start of a listed function.
    Function,
    /// A global variable in a data section.
    Global,
    /// A table of code pointers in a read-only data section.
    Vtable,
}

#[derive(Debug, Clone, Copy)]
pub enum How {
    /// Only the measured game build has a layout for the parking records.
    GameBuild(u32),
    Native(u64),
    /// Tried in order; the first that matches exactly once wins.
    Sigs(&'static [Sig]),
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub name: &'static str,
    /// The RVA in build 1794606036 that the mod's source uses as this
    /// entry's key. Never used as an address once resolution is on.
    pub legacy: u32,
    /// The mod's part that needs it; a part with a missing entry is refused.
    pub group: &'static str,
    pub kind: Kind,
    pub how: How,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// No match (or no handler with the id).
    NotFound,
    /// More than one match (or handler): refused.
    Ambiguous(usize),
    /// Matched once, but the result is not what the kind says.
    BadTarget(String),
    /// Its scope's entry or native was not found.
    NoScope,
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::NotFound => f.write_str("not found"),
            Miss::Ambiguous(n) => write!(f, "ambiguous ({n} matches)"),
            Miss::BadTarget(why) => write!(f, "bad target: {why}"),
            Miss::NoScope => f.write_str("its scope was not found"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub entry: Entry,
    pub result: Result<u32, Miss>,
    /// Which signature won (index), or the native id.
    pub via: String,
}

pub struct Report {
    pub timestamp: u32,
    pub size_of_image: u32,
    pub handlers: usize,
    pub entries: Vec<Resolved>,
}

impl Report {
    pub fn found(&self) -> usize {
        self.entries.iter().filter(|r| r.result.is_ok()).count()
    }

    /// The resolved RVA of the entry whose legacy key is `legacy`.
    pub fn by_legacy(&self) -> HashMap<u32, u32> {
        self.entries.iter().filter_map(|r| r.result.as_ref().ok().map(|&rva| (r.entry.legacy, rva))).collect()
    }

    /// Groups with at least one entry not found.
    pub fn refused_groups(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = self.entries.iter().filter(|r| r.result.is_err()).map(|r| r.entry.group).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// One line per entry: name, group, legacy, resolved, match.
    pub fn table(&self) -> String {
        let mut s = format!(
            "image timestamp {:#x}, SizeOfImage {:#x}, {} native handlers; {} of {} entries found\n",
            self.timestamp,
            self.size_of_image,
            self.handlers,
            self.found(),
            self.entries.len()
        );
        for r in &self.entries {
            let (got, same) = match &r.result {
                Ok(rva) => (format!("{rva:#x}"), if *rva == r.entry.legacy { "same" } else { "differs" }),
                Err(m) => (m.to_string(), "-"),
            };
            s += &format!(
                "{}\t{}\t{:?}\t{:#x}\t{}\t{}\t{}\n",
                r.entry.name, r.entry.group, r.entry.kind, r.entry.legacy, got, same, r.via
            );
        }
        s
    }
}

/// Resolves `entries` in order against `image`.
pub fn resolve(image: &Image, entries: &[Entry]) -> Report {
    let natives = Natives::scan(image);
    let mut done: HashMap<&'static str, u32> = HashMap::new();
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let (result, via) = match e.how {
            How::GameBuild(version) => (
                if image.timestamp == version { Ok(e.legacy) } else { Err(Miss::NotFound) },
                format!("game build {version}"),
            ),
            How::Native(id) => (natives.handler(id).map_err(|n| if n == 0 { Miss::NotFound } else { Miss::Ambiguous(n) }), format!("id {id:#018x}")),
            How::Sigs(sigs) => {
                let mut last = Err(Miss::NotFound);
                let mut via = String::from("-");
                for (i, sig) in sigs.iter().enumerate() {
                    last = run_sig(image, &natives, &done, sig);
                    if last.is_ok() {
                        via = format!("sig {i}");
                        break;
                    }
                }
                (last, via)
            }
        };
        let result = result.and_then(|rva| check(image, e.kind, rva).map(|()| rva));
        if let Ok(rva) = result {
            done.insert(e.name, rva);
        }
        out.push(Resolved { entry: *e, result, via });
    }
    Report { timestamp: image.timestamp, size_of_image: image.size_of_image, handlers: natives.len(), entries: out }
}

fn run_sig(image: &Image, natives: &Natives, done: &HashMap<&'static str, u32>, sig: &Sig) -> Result<u32, Miss> {
    let pattern = Pattern::parse(sig.pattern).map_err(Miss::BadTarget)?;
    let ranges: Vec<(u32, u32)> = match sig.scope {
        Scope::Code => image.code_ranges(),
        Scope::Native(id) => {
            let h = natives.handler(id).map_err(|_| Miss::NoScope)?;
            vec![(h, image.function_end(h))]
        }
        Scope::Entry(name) => {
            let f = *done.get(name).ok_or(Miss::NoScope)?;
            vec![(f, image.function_end(f))]
        }
    };
    let mut hits = Vec::new();
    for (start, end) in ranges {
        // A match may run past a function's end by the pattern's length.
        let end = (end as usize + pattern.len()).min(image.bytes().len());
        let hay = &image.bytes()[start as usize..end];
        for at in pattern.find(hay, 2) {
            hits.push(start + at as u32);
        }
        if hits.len() > 1 {
            break;
        }
    }
    match hits.as_slice() {
        [] => Err(Miss::NotFound),
        [m] => pick(image, *m, sig.pick),
        many => Err(Miss::Ambiguous(many.len())),
    }
}

fn pick(image: &Image, m: u32, p: Pick) -> Result<u32, Miss> {
    match p {
        Pick::At(o) => Ok(m + o),
        Pick::Rel { disp, end } => {
            let rel = image.i32_at(m + disp).ok_or(Miss::BadTarget("rel32 outside the image".into()))?;
            let to = i64::from(m + end) + i64::from(rel);
            u32::try_from(to).ok().filter(|&t| t < image.size_of_image).ok_or(Miss::BadTarget(format!("{to:#x} outside the image")))
        }
    }
}

/// The cheap checks a kind allows.
fn check(image: &Image, kind: Kind, rva: u32) -> Result<(), Miss> {
    let section = image.sections.iter().find(|s| (s.rva..s.rva + s.size).contains(&rva));
    match (kind, section) {
        (_, None) => Err(Miss::BadTarget(format!("{rva:#x} in no section"))),
        (Kind::Native | Kind::Function, Some(s)) => {
            if !s.executable {
                Err(Miss::BadTarget(format!("{rva:#x} not in code")))
            } else if image.functions.binary_search(&rva).is_err()
                // Leaf functions have no unwind entry (UNLOCK, FIND_ITEM):
                // then the byte before must be padding or a return.
                && !image.read(rva.wrapping_sub(1), 1).is_some_and(|b| matches!(b[0], 0xcc | 0xc3 | 0x90))
            {
                Err(Miss::BadTarget(format!("{rva:#x} is not a function's start")))
            } else {
                Ok(())
            }
        }
        (Kind::PhoneDispatch, Some(s)) => {
            // This is a call within a function. Validate the entire dispatch
            // sequence, including the context setup immediately before it.
            let at = rva as usize;
            let expected = [0x48, 0x8d, 0x8c, 0x24, 0xa8, 0, 0, 0, 0xc5, 0xf8, 0x77, 0x41, 0xff, 0xd7];
            if s.executable && at >= 8 && image.bytes().get(at - 8..at + 6) == Some(&expected[..]) {
                Ok(())
            } else {
                Err(Miss::BadTarget(format!("{rva:#x} is not the expected script dispatch")))
            }
        }
        (Kind::Global, Some(s)) => {
            if s.executable {
                Err(Miss::BadTarget(format!("{rva:#x} in code, not data")))
            } else {
                Ok(())
            }
        }
        (Kind::Vtable, Some(s)) => {
            // Its first slot points at code (the file's absolute address,
            // relative to the preferred base; live images are rebased the same).
            let first = image.u64_at(rva).unwrap_or(0);
            let live_base = image.bytes().as_ptr() as u64;
            let slot = [image.preferred_base, live_base]
                .into_iter()
                .filter_map(|b| first.checked_sub(b))
                .find(|&r| r < u64::from(image.size_of_image) && image.is_code(r as u32));
            if s.executable || slot.is_none() {
                Err(Miss::BadTarget(format!("{rva:#x} is not a table of code pointers")))
            } else {
                Ok(())
            }
        }
    }
}
