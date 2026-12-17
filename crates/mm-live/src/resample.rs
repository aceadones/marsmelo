//! Mono sample-rate conversion for mic and speaker audio (linear interpolation, with a box
//! average first when going down a lot, so speech is not full of aliasing). Stateful across
//! chunks, so a stream cut into pieces comes out as if it was converted whole.

use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct Resampler {
    ratio: f64,
    taps: usize,
    window: VecDeque<f32>,
    prev: f32,
    pos: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let ratio = from.max(1) as f64 / to.max(1) as f64;
        let taps = if ratio >= 1.5 { ratio.round() as usize } else { 1 };
        Resampler { ratio, taps, window: VecDeque::new(), prev: 0.0, pos: 0.0 }
    }

    pub fn is_identity(&self) -> bool {
        (self.ratio - 1.0).abs() < f64::EPSILON
    }

    fn prefilter(&mut self, x: f32) -> f32 {
        if self.taps <= 1 {
            return x;
        }
        self.window.push_back(x);
        if self.window.len() > self.taps {
            self.window.pop_front();
        }
        self.window.iter().sum::<f32>() / self.window.len() as f32
    }

    /// Convert one chunk, appending to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.is_identity() {
            out.extend_from_slice(input);
            return;
        }
        let filtered: Vec<f32> = input.iter().map(|&x| self.prefilter(x)).collect();
        let len = filtered.len() as f64;
        // Position 0 is the first sample of this chunk; -1 is the last of the previous one.
        let mut p = self.pos;
        while p < len - 1.0 {
            let i = p.floor();
            let frac = (p - i) as f32;
            let a = if i < 0.0 { self.prev } else { filtered[i as usize] };
            let b = filtered[(i + 1.0) as usize];
            out.push(a + (b - a) * frac);
            p += self.ratio;
        }
        self.pos = p - len;
        self.prev = *filtered.last().unwrap();
    }
}

pub fn i16_le_to_f32(pcm: &[u8]) -> Vec<f32> {
    pcm.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

pub fn f32_to_i16_le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.5).collect()
    }

    #[test]
    fn lengths_follow_the_ratio() {
        let mut down = Resampler::new(48_000, 16_000);
        let mut out = vec![];
        down.process(&sine(48_000, 440.0, 4800), &mut out);
        assert!((out.len() as i64 - 1600).abs() <= 2, "{}", out.len());
        let mut up = Resampler::new(24_000, 48_000);
        let mut out = vec![];
        up.process(&sine(24_000, 440.0, 2400), &mut out);
        assert!((out.len() as i64 - 4800).abs() <= 2, "{}", out.len());
    }

    #[test]
    fn the_signal_keeps_its_loudness() {
        let mut r = Resampler::new(44_100, 16_000);
        let mut out = vec![];
        r.process(&sine(44_100, 300.0, 44_100), &mut out);
        let peak = out.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((0.42..=0.52).contains(&peak), "{peak}");
    }

    #[test]
    fn chunked_equals_whole() {
        let x = sine(48_000, 220.0, 9600);
        let mut whole = vec![];
        Resampler::new(48_000, 16_000).process(&x, &mut whole);
        let mut parts = vec![];
        let mut r = Resampler::new(48_000, 16_000);
        for c in x.chunks(777) {
            r.process(c, &mut parts);
        }
        assert!((whole.len() as i64 - parts.len() as i64).abs() <= 1);
        for (a, b) in whole.iter().zip(&parts) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn same_rate_passes_through() {
        let mut r = Resampler::new(16_000, 16_000);
        let mut out = vec![];
        r.process(&[0.1, 0.2, 0.3], &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn pcm_round_trip() {
        let pcm: Vec<u8> = [0i16, 1000, -1000, i16::MAX].iter().flat_map(|s| s.to_le_bytes()).collect();
        let back = f32_to_i16_le(&i16_le_to_f32(&pcm));
        for (a, b) in pcm.chunks(2).zip(back.chunks(2)) {
            let (a, b) = (i16::from_le_bytes([a[0], a[1]]) as i32, i16::from_le_bytes([b[0], b[1]]) as i32);
            assert!((a - b).abs() <= 1);
        }
    }
}
