//! The title's image as the loader lays it out: every section at its RVA.
//!
//! Built either from the exe's file (sections copied to their RVAs, the rest
//! zero, as the Windows loader maps it before relocation) or from an image
//! already mapped in this process. Signatures in this crate never read an
//! absolute address, so relocation does not matter.

use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    NotPe(&'static str),
    Truncated(&'static str),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::NotPe(why) => write!(f, "not a PE32+ image: {why}"),
            ImageError::Truncated(what) => write!(f, "file too short for its {what}"),
        }
    }
}

impl std::error::Error for ImageError {}

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub size: u32,
    pub executable: bool,
}

/// An image addressed by RVA.
pub struct Image<'a> {
    mem: Cow<'a, [u8]>,
    pub timestamp: u32,
    pub size_of_image: u32,
    pub preferred_base: u64,
    pub sections: Vec<Section>,
    /// Starts of the functions listed in the exception directory, sorted.
    pub functions: Vec<u32>,
}

const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap_or([0; 8])))
}

struct Headers {
    timestamp: u32,
    size_of_image: u32,
    size_of_headers: u32,
    preferred_base: u64,
    exception: (u32, u32),
    /// (name, rva, virtual size, file offset, file size, characteristics)
    sections: Vec<(String, u32, u32, u32, u32, u32)>,
}

fn headers(b: &[u8]) -> Result<Headers, ImageError> {
    if b.get(..2) != Some(b"MZ") {
        return Err(ImageError::NotPe("no MZ"));
    }
    let pe = u32_at(b, 0x3c).ok_or(ImageError::Truncated("DOS header"))? as usize;
    if b.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err(ImageError::NotPe("no PE signature"));
    }
    let count = u16_at(b, pe + 6).ok_or(ImageError::Truncated("file header"))? as usize;
    let timestamp = u32_at(b, pe + 8).ok_or(ImageError::Truncated("file header"))?;
    let opt_size = u16_at(b, pe + 20).ok_or(ImageError::Truncated("file header"))? as usize;
    let opt = pe + 24;
    if u16_at(b, opt) != Some(0x20b) {
        return Err(ImageError::NotPe("not PE32+"));
    }
    let preferred_base = u64_at(b, opt + 24).ok_or(ImageError::Truncated("optional header"))?;
    let size_of_image = u32_at(b, opt + 56).ok_or(ImageError::Truncated("optional header"))?;
    let size_of_headers = u32_at(b, opt + 60).ok_or(ImageError::Truncated("optional header"))?;
    let dirs = u32_at(b, opt + 108).ok_or(ImageError::Truncated("optional header"))?;
    let exception = if dirs > 3 {
        (
            u32_at(b, opt + 112 + 3 * 8).ok_or(ImageError::Truncated("data directories"))?,
            u32_at(b, opt + 112 + 3 * 8 + 4).ok_or(ImageError::Truncated("data directories"))?,
        )
    } else {
        (0, 0)
    };
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let s = opt + opt_size + i * 40;
        let raw = b.get(s..s + 40).ok_or(ImageError::Truncated("section table"))?;
        let name = String::from_utf8_lossy(&raw[..8]).trim_end_matches('\0').to_owned();
        let field = |at: usize| u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
        sections.push((name, field(12), field(8), field(20), field(16), field(36)));
    }
    Ok(Headers { timestamp, size_of_image, size_of_headers, preferred_base, exception, sections })
}

impl<'a> Image<'a> {
    /// Lays the exe's `file` out as the loader would. Copies; the file is
    /// only read.
    pub fn from_file(file: &[u8]) -> Result<Image<'static>, ImageError> {
        let h = headers(file)?;
        let mut mem = vec![0u8; h.size_of_image as usize];
        let head = (h.size_of_headers as usize).min(file.len()).min(mem.len());
        mem[..head].copy_from_slice(&file[..head]);
        // The file's bytes of each section; the rest of its virtual size stays zero.
        for (_, rva, _, at, fsize, _) in &h.sections {
            let len = *fsize as usize;
            let (rva, at) = (*rva as usize, *at as usize);
            let Some(src) = file.get(at..at + len.min(file.len().saturating_sub(at))) else { continue };
            let end = (rva + src.len()).min(mem.len());
            if rva < end {
                mem[rva..end].copy_from_slice(&src[..end - rva]);
            }
        }
        Ok(Image::finish(Cow::Owned(mem), h))
    }

    /// An image already mapped in this process at `base`, borrowed as it is.
    ///
    /// # Safety
    /// `base` is a mapped PE image whose `SizeOfImage` bytes are all readable
    /// for `'a`, and nothing writes the bytes a signature reads meanwhile.
    pub unsafe fn from_mapped(base: *const u8) -> Result<Image<'a>, ImageError> {
        // SAFETY: by contract the headers are readable; the first page holds them.
        let head = unsafe { std::slice::from_raw_parts(base, 0x1000) };
        let size = headers(head)?.size_of_image as usize;
        // SAFETY: by contract.
        let mem = unsafe { std::slice::from_raw_parts(base, size) };
        let h = headers(mem)?;
        Ok(Image::finish(Cow::Borrowed(mem), h))
    }

    fn finish(mem: Cow<'a, [u8]>, h: Headers) -> Image<'a> {
        let mut functions = Vec::new();
        let (at, size) = (h.exception.0 as usize, h.exception.1 as usize);
        if let Some(table) = mem.get(at..at + size) {
            functions = table.chunks_exact(12).map(|e| u32::from_le_bytes([e[0], e[1], e[2], e[3]])).filter(|&r| r != 0).collect();
            functions.sort_unstable();
            functions.dedup();
        }
        let sections = h
            .sections
            .iter()
            .map(|(name, rva, vsize, _, fsize, ch)| Section {
                name: name.clone(),
                rva: *rva,
                size: (*vsize).max(*fsize).min(h.size_of_image.saturating_sub(*rva)),
                executable: ch & IMAGE_SCN_MEM_EXECUTE != 0,
            })
            .collect();
        Image {
            mem,
            timestamp: h.timestamp,
            size_of_image: h.size_of_image,
            preferred_base: h.preferred_base,
            sections,
            functions,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.mem
    }

    pub fn read(&self, rva: u32, len: usize) -> Option<&[u8]> {
        self.mem.get(rva as usize..rva as usize + len)
    }

    pub fn i32_at(&self, rva: u32) -> Option<i32> {
        self.read(rva, 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn u64_at(&self, rva: u32) -> Option<u64> {
        u64_at(&self.mem, rva as usize)
    }

    /// The executable sections' ranges as (start, end) RVAs.
    pub fn code_ranges(&self) -> Vec<(u32, u32)> {
        self.sections.iter().filter(|s| s.executable && s.size > 0).map(|s| (s.rva, s.rva + s.size)).collect()
    }

    pub fn is_code(&self, rva: u32) -> bool {
        self.sections.iter().any(|s| s.executable && (s.rva..s.rva + s.size).contains(&rva))
    }

    /// The start of the listed function holding `rva`, if `rva` is in code.
    pub fn function_of(&self, rva: u32) -> Option<u32> {
        if !self.is_code(rva) {
            return None;
        }
        let i = self.functions.partition_point(|&f| f <= rva);
        (i > 0).then(|| self.functions[i - 1])
    }

    /// The start of the next listed function after `start`, or the end of
    /// its section: a bound for searching inside one function.
    pub fn function_end(&self, start: u32) -> u32 {
        let i = self.functions.partition_point(|&f| f <= start);
        let next = self.functions.get(i).copied().unwrap_or(u32::MAX);
        let section_end = self.sections.iter().find(|s| (s.rva..s.rva + s.size).contains(&start)).map_or(start, |s| s.rva + s.size);
        next.min(section_end)
    }
}
