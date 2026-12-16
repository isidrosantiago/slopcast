//! Byte patterns with wildcards: "48 8B 0D ?? ?? ?? ?? E8 ?? ?? ?? ??".

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// `None` is a wildcard byte.
    pub bytes: Vec<Option<u8>>,
}

impl Pattern {
    /// Parses hex bytes and `??` (or `?`) wildcards separated by spaces.
    pub fn parse(text: &str) -> Result<Pattern, String> {
        let mut bytes = Vec::new();
        for t in text.split_ascii_whitespace() {
            if t.chars().all(|c| c == '?') {
                bytes.push(None);
            } else {
                bytes.push(Some(u8::from_str_radix(t, 16).map_err(|_| format!("bad byte {t:?} in pattern"))?));
            }
        }
        if bytes.is_empty() || bytes.iter().all(Option::is_none) {
            return Err("empty pattern".into());
        }
        Ok(Pattern { bytes })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Bytes that must match (not wildcards).
    pub fn fixed(&self) -> usize {
        self.bytes.iter().filter(|b| b.is_some()).count()
    }

    pub fn matches_at(&self, hay: &[u8], at: usize) -> bool {
        hay.get(at..at + self.bytes.len()).is_some_and(|w| w.iter().zip(&self.bytes).all(|(h, p)| p.is_none_or(|p| p == *h)))
    }

    /// The longest run of fixed bytes: (offset in the pattern, bytes).
    fn anchor(&self) -> (usize, Vec<u8>) {
        let (mut best, mut start, mut run) = ((0, 0), 0, 0);
        for (i, b) in self.bytes.iter().enumerate() {
            if b.is_some() {
                if run == 0 {
                    start = i;
                }
                run += 1;
                if run > best.1 {
                    best = (start, run);
                }
            } else {
                run = 0;
            }
        }
        let bytes = self.bytes[best.0..best.0 + best.1].iter().map(|b| b.unwrap_or(0)).collect();
        (best.0, bytes)
    }

    /// Offsets in `hay` where the pattern matches, at most `limit` of them.
    pub fn find(&self, hay: &[u8], limit: usize) -> Vec<usize> {
        let (offset, anchor) = self.anchor();
        let mut out = Vec::new();
        for hit in memchr::memmem::find_iter(hay, &anchor) {
            if hit < offset {
                continue;
            }
            let at = hit - offset;
            if self.matches_at(hay, at) {
                out.push(at);
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }
}

impl std::fmt::Display for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, b) in self.bytes.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            match b {
                Some(b) => write!(f, "{b:02X}")?,
                None => f.write_str("??")?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_find() {
        let p = Pattern::parse("48 8B ?? 10 ??").unwrap();
        assert_eq!(p.len(), 5);
        assert_eq!(p.fixed(), 3);
        let hay = [0x90, 0x48, 0x8b, 0x05, 0x10, 0x00, 0x48, 0x8b, 0x01, 0x11, 0x00, 0x48, 0x8b, 0x0d, 0x10, 0xff];
        assert_eq!(p.find(&hay, 10), vec![1, 11]);
        assert_eq!(p.to_string(), "48 8B ?? 10 ??");
        assert!(Pattern::parse("?? ??").is_err());
        assert!(Pattern::parse("4G").is_err());
    }
}
