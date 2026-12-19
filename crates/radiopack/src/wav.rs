//! WAV files as the packs hold them: 16/24-bit PCM or 32-bit float, mono
//! or stereo (more channels: the first two), any rate.
//!
//! [`Reader`] reads a file a piece at a time from any frame, so a player
//! starts at once wherever it tunes in and never holds a whole song;
//! [`decode`] reads bytes already in memory.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Where the samples are and how they are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub float: bool,
    /// The samples' first byte in the file.
    pub data_offset: u64,
    /// Their length in bytes (as far as the file goes).
    pub data_len: u64,
}

impl Header {
    /// Reads the chunks up to `data` from the start of `r`; `size` is the
    /// whole length (a declared length past it is cut to it).
    pub fn read_from<R: Read + Seek>(r: &mut R, size: u64) -> Result<Header, String> {
        let io = |e: std::io::Error| e.to_string();
        let mut riff = [0u8; 12];
        r.seek(SeekFrom::Start(0)).map_err(io)?;
        if r.read_exact(&mut riff).is_err() || &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
            return Err("not a WAV file".into());
        }
        let mut fmt = None;
        let mut at = 12u64;
        loop {
            let mut head = [0u8; 8];
            r.seek(SeekFrom::Start(at)).map_err(io)?;
            if r.read_exact(&mut head).is_err() {
                return Err(if fmt.is_none() { "no fmt chunk" } else { "no data chunk" }.into());
            }
            let len = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
            let body = at + 8;
            if &head[0..4] == b"fmt " && len >= 16 {
                let mut f = [0u8; 26];
                let n = len.min(26) as usize;
                r.read_exact(&mut f[..n]).map_err(|_| "the fmt chunk is cut short")?;
                let tag = u16::from_le_bytes([f[0], f[1]]);
                // WAVE_FORMAT_EXTENSIBLE: the sub format's first two bytes.
                let tag = if tag == 0xfffe && n >= 26 { u16::from_le_bytes([f[24], f[25]]) } else { tag };
                fmt = Some((tag, u16::from_le_bytes([f[2], f[3]]), u32::from_le_bytes([f[4], f[5], f[6], f[7]]), u16::from_le_bytes([f[14], f[15]])));
            } else if &head[0..4] == b"data" {
                let (tag, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
                let float = match (tag, bits) {
                    (1, 16 | 24) => false,
                    (3, 32) => true,
                    _ => return Err(format!("format {tag} with {bits} bits is not read (16/24-bit PCM or 32-bit float)")),
                };
                if channels == 0 || channels > 8 || rate < 8000 {
                    return Err(format!("{channels} channels at {rate} Hz is not read"));
                }
                return Ok(Header { channels, rate, bits, float, data_offset: body, data_len: len.min(size.saturating_sub(body)) });
            }
            at = body + len + (len & 1);
        }
    }

    /// Bytes per frame (all channels).
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.bits / 8) * usize::from(self.channels)
    }

    /// Whole frames in the file.
    pub fn frames(&self) -> u64 {
        self.data_len / self.frame_bytes() as u64
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    /// Whole frames of `bytes` as stereo, added to `out` (mono: both
    /// sides the same).
    pub fn to_stereo(&self, bytes: &[u8], out: &mut Vec<[f32; 2]>) {
        let width = usize::from(self.bits / 8);
        let (float, mono) = (self.float, self.channels == 1);
        let sample = |s: &[u8]| -> f32 {
            match (float, width) {
                (true, _) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                (false, 2) => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0,
                _ => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
            }
        };
        out.extend(bytes.chunks_exact(self.frame_bytes()).map(|f| {
            let l = sample(&f[0..width]);
            [l, if mono { l } else { sample(&f[width..2 * width]) }]
        }));
    }
}

/// A WAV file read a piece at a time.
pub struct Reader {
    file: BufReader<File>,
    header: Header,
    /// The next frame [`Reader::read`] gives.
    next: u64,
    bytes: Vec<u8>,
}

impl Reader {
    /// Opens `path` and reads its header; the first frame is next.
    pub fn open(path: &Path) -> Result<Reader, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let mut file = BufReader::with_capacity(1 << 16, file);
        let header = Header::read_from(&mut file, size)?;
        file.seek(SeekFrom::Start(header.data_offset)).map_err(|e| e.to_string())?;
        Ok(Reader { file, header, next: 0, bytes: Vec::new() })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The next frame `read` gives.
    pub fn position(&self) -> u64 {
        self.next
    }

    /// Makes `frame` (at most the end) the next one read.
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let frame = frame.min(self.header.frames());
        let at = self.header.data_offset + frame * self.header.frame_bytes() as u64;
        self.file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        self.next = frame;
        Ok(())
    }

    /// Up to `frames` more frames as stereo, added to `out`; the number
    /// added (0: the end).
    pub fn read(&mut self, frames: usize, out: &mut Vec<[f32; 2]>) -> Result<usize, String> {
        let n = (frames as u64).min(self.header.frames() - self.next) as usize;
        self.bytes.resize(n * self.header.frame_bytes(), 0);
        self.file.read_exact(&mut self.bytes).map_err(|e| e.to_string())?;
        self.header.to_stereo(&self.bytes, out);
        self.next += n as u64;
        Ok(n)
    }
}

/// A whole WAV file in memory as stereo frames, and its header.
pub fn decode(bytes: &[u8]) -> Result<(Header, Vec<[f32; 2]>), String> {
    let header = Header::read_from(&mut std::io::Cursor::new(bytes), bytes.len() as u64)?;
    let start = header.data_offset as usize;
    let mut frames = Vec::with_capacity(header.frames() as usize);
    header.to_stereo(&bytes[start..start + header.data_len as usize], &mut frames);
    Ok((header, frames))
}

/// A WAV file of `data` (for tests here and in the users of this crate).
#[doc(hidden)]
pub fn make(tag: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&tag.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * u32::from(channels) * u32::from(bits / 8)).to_le_bytes());
    b.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(data);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_bit_stereo_and_mono_decode() {
        let (h, f) = decode(&make(1, 2, 44100, 16, &[0x00, 0x40, 0x00, 0xc0])).unwrap();
        assert_eq!(h.rate, 44100);
        assert_eq!(f, vec![[0.5, -0.5]]);
        assert_eq!(decode(&make(1, 1, 22050, 16, &[0x00, 0x40])).unwrap().1, vec![[0.5, 0.5]]);
    }

    #[test]
    fn float_and_24_bit_decode_and_others_are_refused() {
        assert_eq!(decode(&make(3, 1, 48000, 32, &0.25f32.to_le_bytes())).unwrap().1, vec![[0.25, 0.25]]);
        assert_eq!(decode(&make(1, 1, 48000, 24, &[0x00, 0x00, 0x40])).unwrap().1, vec![[0.5, 0.5]]);
        assert!(decode(&make(1, 1, 48000, 8, &[0x80])).is_err());
        assert!(decode(b"not a wav").is_err());
    }

    #[test]
    fn the_reader_reads_in_pieces_from_any_frame() {
        let data: Vec<u8> = (0..100i16).flat_map(|i| [(i * 100).to_le_bytes(), (-i * 100).to_le_bytes()].concat()).collect();
        let path = std::env::temp_dir().join(format!("radiopack-wav-{}.wav", std::process::id()));
        std::fs::write(&path, make(1, 2, 48000, 16, &data)).unwrap();
        let whole = decode(&std::fs::read(&path).unwrap()).unwrap().1;
        let mut r = Reader::open(&path).unwrap();
        assert_eq!(r.header().frames(), 100);
        let mut got = Vec::new();
        while r.read(7, &mut got).unwrap() > 0 {}
        assert_eq!(got, whole);
        r.seek(90).unwrap();
        let mut tail = Vec::new();
        assert_eq!(r.read(50, &mut tail).unwrap(), 10);
        assert_eq!(tail, whole[90..]);
        r.seek(1000).unwrap();
        assert_eq!(r.read(5, &mut tail).unwrap(), 0);
        drop(r);
        std::fs::remove_file(&path).unwrap();
    }
}
