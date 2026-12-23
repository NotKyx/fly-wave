//! Converts sample rates with a windowed sinc, off the audio callback.
//!
//! Music is mostly 44.1 kHz and outputs run at 48 kHz or more. Drawing straight
//! lines between samples dulls the highs and adds tones that are not in the
//! song; this keeps both below what can be heard.

/// Source samples on each side of an output sample when the rate goes up.
const HALF: usize = 48;
/// Exact steps for the usual rates; odd ones interpolate between this many.
const PHASES: u64 = 1024;
const BETA: f64 = 9.;

pub(crate) struct Resampler {
    src: u64,
    dst: u64,
    half: usize,
    phases: u64,
    /// `phases + 1` rows of `2 * half` weights.
    table: Vec<f32>,
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1., 1., 1.);
    while term > sum * 1e-12 {
        term *= (x / (2. * k)).powi(2);
        sum += term;
        k += 1.;
    }
    sum
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    pub fn new(src: u32, dst: u32) -> Self {
        let (src, dst) = (src.max(1) as u64, dst.max(1) as u64);
        if src == dst {
            return Self { src, dst, half: 0, phases: 1, table: Vec::new() };
        }
        // Going down, the filter also has to remove what no longer fits.
        let shrink = (dst as f64 / src as f64).min(1.);
        let half = (HALF as f64 / shrink).ceil().min(1024.) as usize;
        let phases = (dst / gcd(src, dst)).min(PHASES);
        let cut = shrink * 0.948;
        let mut table = Vec::with_capacity((phases as usize + 1) * half * 2);
        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let row: Vec<f64> = (0..half * 2)
                .map(|k| {
                    let t = k as f64 - (half - 1) as f64 - frac;
                    let x = std::f64::consts::PI * t * cut;
                    let sinc = if x.abs() < 1e-9 { 1. } else { x.sin() / x };
                    let w = 1. - (t / half as f64).powi(2);
                    sinc * if w > 0. { bessel(BETA * w.sqrt()) } else { 0. }
                })
                .collect();
            // Every row lets the same level through.
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Self { src, dst, half, phases, table }
    }
    /// Frames of the source needed before a position.
    pub fn before(&self) -> usize {
        self.half.saturating_sub(1)
    }
    /// Frames needed after it.
    pub fn after(&self) -> usize {
        self.half
    }
    /// One output frame, at source frame `first + before()` and `phase / dst`
    /// of the way to the next. `frames` holds interleaved source samples.
    #[inline]
    pub fn frame(&self, frames: &[f32], channels: usize, first: usize, phase: u64, out: &mut [f32]) {
        let start = first * channels;
        if self.half == 0 {
            for (c, o) in out.iter_mut().enumerate() {
                *o = frames[start + c % channels];
            }
            return;
        }
        let width = self.half * 2;
        let (row, rest) = (phase * self.phases / self.dst, phase * self.phases % self.dst);
        let at = row as usize * width;
        let window = &frames[start..start + width * channels];
        weigh(window, &self.table[at..at + width], channels, out);
        if rest != 0 {
            let part = rest as f32 / self.dst as f32;
            let mut next = [0f32; 32];
            let next = &mut next[..out.len().min(32)];
            weigh(window, &self.table[at + width..at + width * 2], channels, next);
            for (o, n) in out.iter_mut().zip(next) {
                *o += (*n - *o) * part;
            }
        }
    }
    /// A whole piece of sound at the new rate.
    pub fn all(&self, source: Vec<f32>, channels: usize) -> Vec<f32> {
        let frames = source.len() / channels;
        if self.half == 0 || frames == 0 {
            return source;
        }
        let mut padded = vec![0.; self.before() * channels];
        padded.extend_from_slice(&source[..frames * channels]);
        padded.resize(padded.len() + (self.after() + 1) * channels, 0.);
        let total = (frames as u64 * self.dst / self.src) as usize;
        let mut out = vec![0.; total * channels];
        for (n, frame) in out.chunks_exact_mut(channels).enumerate() {
            let at = n as u64 * self.src;
            self.frame(&padded, channels, (at / self.dst) as usize, at % self.dst, frame);
        }
        out
    }
}

/// Four frames at a time, which the compiler turns into vector code.
#[inline]
fn weigh(window: &[f32], weights: &[f32], channels: usize, out: &mut [f32]) {
    if channels == 2 {
        let mut sum = [0f32; 8];
        for (x, w) in window.chunks_exact(8).zip(weights.chunks_exact(4)) {
            for i in 0..8 {
                sum[i] += x[i] * w[i / 2];
            }
        }
        let done = weights.len() / 4 * 4;
        for (x, w) in window[done * 2..].chunks_exact(2).zip(&weights[done..]) {
            sum[0] += x[0] * w;
            sum[1] += x[1] * w;
        }
        let both = [sum[0] + sum[2] + sum[4] + sum[6], sum[1] + sum[3] + sum[5] + sum[7]];
        for (c, o) in out.iter_mut().enumerate() {
            *o = both[c % 2];
        }
        return;
    }
    if channels == 1 {
        let mut sum = [0f32; 8];
        for (x, w) in window.chunks_exact(8).zip(weights.chunks_exact(8)) {
            for i in 0..8 {
                sum[i] += x[i] * w[i];
            }
        }
        let done = weights.len() / 8 * 8;
        let rest: f32 = window[done..].iter().zip(&weights[done..]).map(|(x, w)| x * w).sum();
        out.fill(sum.iter().sum::<f32>() + rest);
        return;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let c = c % channels;
        *o = window.chunks_exact(channels).zip(weights).map(|(x, w)| x[c] * w).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// Level of `freq` in dB, and of everything else against it.
    fn measure(x: &[f32], freq: f64, rate: f64) -> (f64, f64) {
        let x = &x[x.len() / 8..x.len() / 8 * 7];
        // A window, so the ends of the piece do not count as noise.
        let n = x.len() as f64;
        let win = |i: usize| 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let fit = |f: f64| {
            let (mut a, mut b) = (0., 0.);
            for (i, s) in x.iter().enumerate() {
                let (sin, cos) = (TAU * f * i as f64 / rate).sin_cos();
                a += *s as f64 * sin * win(i);
                b += *s as f64 * cos * win(i);
            }
            (a * 4. / n, b * 4. / n)
        };
        let (a, b) = fit(freq);
        let mut rest = 0.;
        for (i, s) in x.iter().enumerate() {
            let (sin, cos) = (TAU * freq * i as f64 / rate).sin_cos();
            rest += ((*s as f64 - a * sin - b * cos) * win(i)).powi(2);
        }
        let level = (a * a + b * b).sqrt();
        (20. * level.log10(), 10. * (rest / n * 2. / (level * level)).log10())
    }

    fn tone(freq: f64, rate: f64) -> Vec<f32> {
        (0..(rate * 0.25) as usize)
            .flat_map(|i| {
                let s = (TAU * freq * i as f64 / rate).sin() as f32;
                [s, -s]
            })
            .collect()
    }

    #[test]
    fn tones_keep_their_level_and_stay_clean() {
        for (src, dst) in [(44_100, 48_000), (44_100, 192_000), (24_000, 48_000), (96_000, 48_000), (44_100, 47_999)] {
            let r = Resampler::new(src, dst);
            for freq in [100., 1_000., 0.4 * src.min(dst) as f64] {
                let out = r.all(tone(freq, src as f64), 2);
                let left: Vec<f32> = out.iter().step_by(2).copied().collect();
                let (level, rest) = measure(&left, freq, dst as f64);
                assert!(level.abs() < 0.05, "{src}->{dst} {freq} Hz: {level} dB");
                assert!(rest < -80., "{src}->{dst} {freq} Hz: noise {rest} dB");
                assert!(out.chunks(2).all(|f| (f[0] + f[1]).abs() < 1e-5));
            }
        }
    }

    #[test]
    fn what_does_not_fit_is_removed_and_equal_rates_are_untouched() {
        let out = Resampler::new(96_000, 44_100).all(tone(30_000., 96_000.), 2);
        let middle = &out[out.len() / 4..out.len() / 4 * 3];
        assert!(middle.iter().all(|s| s.abs() < 1e-4));
        let song = tone(997., 48_000.);
        assert_eq!(Resampler::new(48_000, 48_000).all(song.clone(), 2), song);
    }

    /// Ten seconds of voice for a 192 kHz output, the most work there is.
    #[test]
    #[ignore = "a measurement; run it with --release"]
    fn speed() {
        let voice: Vec<f32> = tone(440., 44_100.).into_iter().step_by(2).cycle().take(441_000).collect();
        let at = std::time::Instant::now();
        let r = Resampler::new(44_100, 192_000);
        let table = at.elapsed();
        let mono = r.all(voice.clone(), 1);
        let one = at.elapsed() - table;
        let stereo = r.all(voice.iter().flat_map(|s| [*s, *s]).collect(), 2);
        eprintln!("table {table:.1?}, mono {one:.1?}, stereo {:.1?}", at.elapsed() - table - one);
        assert!(mono.iter().zip(stereo.chunks(2)).all(|(m, s)| (m - s[0]).abs() < 1e-5));
    }

    /// What the straight lines did, for comparison.
    #[test]
    fn it_is_cleaner_than_straight_lines() {
        let (src, dst) = (44_100f64, 48_000f64);
        let song = tone(15_000., src);
        let lines: Vec<f32> = (0..(song.len() / 2 - 2) * 48 / 45)
            .map(|n| {
                let at = n as f64 * src / dst;
                let (i, part) = (at as usize, at.fract() as f32);
                song[i * 2] + (song[i * 2 + 2] - song[i * 2]) * part
            })
            .collect();
        let sinc: Vec<f32> = Resampler::new(44_100, 48_000).all(song, 2).into_iter().step_by(2).collect();
        let ((old, noise), (new, clean)) = (measure(&lines, 15_000., dst), measure(&sinc, 15_000., dst));
        eprintln!("15 kHz: before {old:.1} dB, noise {noise:.1} dB; now {new:.2} dB, noise {clean:.1} dB");
        assert!(old < -1.5 && noise > -30. && new > -0.05 && clean < -80.);
    }
}
