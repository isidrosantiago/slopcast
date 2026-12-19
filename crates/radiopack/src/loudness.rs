//! Loudness as ITU-R BS.1770 measures it (K-weighted, in LUFS; gated:
//! -70 LUFS absolute, -10 LU relative), shared by the mod (its level meter
//! and its songs' level) and the creator app, which measures each track
//! when it saves a pack (`lufs` in station.json) so the mod need not read
//! a whole song before it plays it.

use std::path::Path;

/// One biquad, transposed direct form II.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// BS.1770's K-weighting at `rate`: the head's shelf, then the high-pass
/// (the standard's two filters from their analog prototypes, as
/// libebur128 makes them; at 48 kHz they are the standard's coefficients).
pub fn k_weighting(rate: u32) -> [Biquad; 2] {
    let rate = f64::from(rate.max(8000));
    let (f0, gain_db, q) = (1_681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], z: [0.0; 2] };
    [shelf, high_pass]
}

/// A mean square as LUFS.
pub fn lufs(mean_square: f64) -> f64 {
    if mean_square > 0.0 { -0.691 + 10.0 * mean_square.log10() } else { f64::NEG_INFINITY }
}

/// The gated loudness of 400 ms blocks' mean squares, and the blocks kept.
pub fn integrated(blocks: &[f64]) -> Option<(f64, usize)> {
    let absolute = 10f64.powf((-70.0 + 0.691) / 10.0);
    let loud: Vec<f64> = blocks.iter().copied().filter(|&b| b > absolute).collect();
    if loud.is_empty() {
        return None;
    }
    let relative = loud.iter().sum::<f64>() / loud.len() as f64 / 10.0;
    let kept: Vec<f64> = loud.into_iter().filter(|&b| b > relative).collect();
    (!kept.is_empty()).then(|| (lufs(kept.iter().sum::<f64>() / kept.len() as f64), kept.len()))
}

/// A song's integrated loudness, fed a piece at a time.
pub struct Meter {
    filters: [[Biquad; 2]; 2],
    /// Frames per 100 ms sub-block, and the one being summed.
    sub: usize,
    energy: f64,
    frames: usize,
    subs: Vec<f64>,
}

impl Meter {
    pub fn new(rate: u32) -> Meter {
        Meter { filters: [k_weighting(rate), k_weighting(rate)], sub: (rate as usize / 10).max(1), energy: 0.0, frames: 0, subs: Vec::new() }
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        for f in frames {
            for (c, [s1, s2]) in self.filters.iter_mut().enumerate() {
                let y = s2.run(s1.run(f64::from(f[c])));
                self.energy += y * y;
            }
            self.frames += 1;
            if self.frames == self.sub {
                self.subs.push(self.energy / self.sub as f64);
                (self.energy, self.frames) = (0.0, 0);
            }
        }
    }

    /// The loudness in LUFS (None: silent, or under 400 ms).
    pub fn finish(&self) -> Option<f64> {
        let blocks: Vec<f64> = self.subs.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
        integrated(&blocks).map(|(l, _)| l)
    }
}

/// The integrated loudness of frames in memory.
pub fn measure(frames: &[[f32; 2]], rate: u32) -> Option<f64> {
    let mut m = Meter::new(rate);
    m.push(frames);
    m.finish()
}

/// The integrated loudness of a WAV file, read a second at a time.
pub fn measure_file(path: &Path) -> Result<Option<f64>, String> {
    let mut r = crate::wav::Reader::open(path)?;
    let mut m = Meter::new(r.header().rate);
    let second = r.header().rate as usize;
    let mut buf = Vec::with_capacity(second);
    loop {
        buf.clear();
        if r.read(second, &mut buf)? == 0 {
            return Ok(m.finish());
        }
        m.push(&buf);
    }
}

/// `lufs` rounded as station.json keeps it (a tenth of a LU).
pub fn rounded(lufs: f64) -> f64 {
    (lufs * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amplitude: f64, seconds: f64, rate: u32) -> Vec<[f32; 2]> {
        (0..(seconds * f64::from(rate)) as usize)
            .map(|i| {
                let v = (amplitude * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin()) as f32;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn the_filters_at_48_khz_are_the_standards() {
        let [shelf, high_pass] = k_weighting(48_000);
        let want = [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85, -1.690_659_293_182_41, 0.732_480_774_215_85];
        let got = [shelf.b[0], shelf.b[1], shelf.b[2], shelf.a[0], shelf.a[1]];
        assert!(want.iter().zip(got).all(|(w, g)| (w - g).abs() < 1e-9), "{got:?}");
        assert!((high_pass.a[0] + 1.990_047_454_833_98).abs() < 1e-9 && (high_pass.a[1] - 0.990_072_250_366_21).abs() < 1e-9);
    }

    #[test]
    fn a_full_scale_sine_measures_about_0_lufs_at_both_rates() {
        for rate in [44_100, 48_000] {
            let l = measure(&sine(997.0, 1.0, 5.0, rate), rate).expect("not silent");
            assert!(l.abs() < 0.15, "{rate}: {l}");
        }
        assert!(measure(&vec![[0.0; 2]; 48_000], 48_000).is_none());
    }

    #[test]
    fn pieces_measure_as_the_whole_and_a_file_as_its_frames() {
        let s = sine(440.0, 0.3, 3.0, 48_000);
        let mut m = Meter::new(48_000);
        for piece in s.chunks(777) {
            m.push(piece);
        }
        assert_eq!(m.finish(), measure(&s, 48_000));
        let data: Vec<u8> = s.iter().flat_map(|f| ((f[0] * 32767.0) as i16).to_le_bytes()).collect();
        let path = std::env::temp_dir().join(format!("radiopack-loudness-{}.wav", std::process::id()));
        std::fs::write(&path, crate::wav::make(1, 1, 48_000, 16, &data)).unwrap();
        let from_file = measure_file(&path).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!((from_file - measure(&s, 48_000).unwrap()).abs() < 0.01, "{from_file}");
    }
}
