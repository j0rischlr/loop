//! Égaliseur audio 10 bandes (filtres biquad) et analyseur de spectre FFT 512 points.
//!
//! 100 % Rust sûr (`#![forbid(unsafe_code)]`), sans allocation sur le fil audio.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

pub const BAND_COUNT: usize = 10;
pub const MIN_GAIN_DB: f32 = -12.0;
pub const MAX_GAIN_DB: f32 = 12.0;

pub const BAND_FREQS: [f32; BAND_COUNT] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub struct EqPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub gains: [f32; BAND_COUNT],
}

pub const EQ_PRESETS: [EqPreset; 8] = [
    EqPreset {
        id: "flat",
        label: "Plat",
        gains: [0.0; BAND_COUNT],
    },
    EqPreset {
        id: "bass",
        label: "Basses +",
        gains: [6.5, 5.5, 4.0, 2.0, 0.5, 0.0, 0.0, 0.5, 1.0, 1.0],
    },
    EqPreset {
        id: "vocal",
        label: "Voix",
        gains: [-2.0, -1.5, -0.5, 1.5, 3.5, 4.5, 3.5, 2.0, 0.5, -0.5],
    },
    EqPreset {
        id: "rock",
        label: "Rock",
        gains: [4.5, 3.5, 2.0, 0.5, -1.0, -0.5, 1.5, 3.5, 4.5, 4.0],
    },
    EqPreset {
        id: "electro",
        label: "Électro",
        gains: [5.5, 4.5, 2.0, 0.0, -1.5, 0.5, 2.0, 3.5, 4.5, 5.0],
    },
    EqPreset {
        id: "acoustic",
        label: "Acoustique",
        gains: [2.5, 2.0, 1.0, 0.5, 1.5, 1.5, 2.5, 3.0, 2.5, 1.5],
    },
    EqPreset {
        id: "jazz",
        label: "Jazz",
        gains: [3.0, 2.0, 1.0, 1.5, -1.0, -1.0, 0.5, 2.0, 3.0, 3.5],
    },
    EqPreset {
        id: "night",
        label: "Nuit",
        gains: [-3.5, -2.0, 0.0, 1.5, 2.5, 2.5, 1.5, 0.0, -2.0, -3.5],
    },
];

pub fn preset_gains(id: &str) -> Option<[f32; BAND_COUNT]> {
    EQ_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .map(|p| p.gains)
}

pub fn clamp_gain(gain_db: f32) -> f32 {
    if gain_db.is_finite() {
        gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB)
    } else {
        0.0
    }
}

/// État partagé lock-free entre l'interface et le fil audio.
pub struct EqShared {
    enabled: AtomicBool,
    gains_bits: [AtomicU32; BAND_COUNT],
    version: AtomicU64,
    spectrum_bits: [AtomicU32; BAND_COUNT],
    peaks_bits: [AtomicU32; BAND_COUNT],
}

impl EqShared {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            gains_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            version: AtomicU64::new(1),
            spectrum_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            peaks_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn gains(&self) -> [f32; BAND_COUNT] {
        std::array::from_fn(|i| f32::from_bits(self.gains_bits[i].load(Ordering::Relaxed)))
    }

    pub fn set_gains(&self, gains: [f32; BAND_COUNT]) {
        for (i, g) in gains.iter().enumerate() {
            self.gains_bits[i].store(clamp_gain(*g).to_bits(), Ordering::Relaxed);
        }
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn set_band(&self, index: usize, gain_db: f32) {
        if index < BAND_COUNT {
            self.gains_bits[index].store(clamp_gain(gain_db).to_bits(), Ordering::Relaxed);
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn store_spectrum(&self, levels: &[f32; BAND_COUNT], peaks: &[f32; BAND_COUNT]) {
        for i in 0..BAND_COUNT {
            self.spectrum_bits[i].store(levels[i].to_bits(), Ordering::Relaxed);
            self.peaks_bits[i].store(peaks[i].to_bits(), Ordering::Relaxed);
        }
    }

    pub fn read_spectrum(&self) -> ([f32; BAND_COUNT], [f32; BAND_COUNT]) {
        let levels = std::array::from_fn(|i| {
            f32::from_bits(self.spectrum_bits[i].load(Ordering::Relaxed))
        });
        let peaks =
            std::array::from_fn(|i| f32::from_bits(self.peaks_bits[i].load(Ordering::Relaxed)));
        (levels, peaks)
    }
}

impl Default for EqShared {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    const fn bypass() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn peaking(freq: f32, sample_rate: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.01 || freq >= sample_rate * 0.49 {
            return Self::bypass();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    fn low_shelf(freq: f32, sample_rate: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.01 || freq >= sample_rate * 0.49 {
            return Self::bypass();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }

    fn high_shelf(freq: f32, sample_rate: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.01 || freq >= sample_rate * 0.49 {
            return Self::bypass();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (2.0 * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: &BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

/// Processeur biquad 10 bandes par canal avec soft-clipping.
pub struct EqProcessor {
    sample_rate: f32,
    channels: usize,
    coeffs: [BiquadCoeffs; BAND_COUNT],
    states: Vec<[BiquadState; BAND_COUNT]>,
    enabled: bool,
    last_version: u64,
}

impl EqProcessor {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        let ch = (channels as usize).max(1);
        Self {
            sample_rate: (sample_rate as f32).max(8000.0),
            channels: ch,
            coeffs: [BiquadCoeffs::bypass(); BAND_COUNT],
            states: vec![[BiquadState::default(); BAND_COUNT]; ch],
            enabled: false,
            last_version: 0,
        }
    }

    pub fn sync(&mut self, shared: &EqShared) {
        let ver = shared.version();
        if ver == self.last_version {
            return;
        }
        self.last_version = ver;
        self.enabled = shared.is_enabled();
        let gains = shared.gains();
        self.set_gains(gains);
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_gains(&mut self, gains: [f32; BAND_COUNT]) {
        for i in 0..BAND_COUNT {
            let freq = BAND_FREQS[i];
            let gain = clamp_gain(gains[i]);
            self.coeffs[i] = match i {
                0 => BiquadCoeffs::low_shelf(freq, self.sample_rate, 0.707, gain),
                9 => BiquadCoeffs::high_shelf(freq, self.sample_rate, 0.707, gain),
                _ => BiquadCoeffs::peaking(freq, self.sample_rate, 1.41, gain),
            };
        }
    }

    pub fn reset_state(&mut self) {
        for ch_states in &mut self.states {
            *ch_states = [BiquadState::default(); BAND_COUNT];
        }
    }

    #[inline]
    pub fn process(&mut self, channel: usize, sample: f32) -> f32 {
        if !self.enabled {
            return sample;
        }
        let ch = channel % self.channels;
        let mut y = sample;
        let states = &mut self.states[ch];
        for i in 0..BAND_COUNT {
            y = states[i].process(y, &self.coeffs[i]);
        }
        soft_clip(y)
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let abs = x.abs();
    if abs <= 0.92 {
        x
    } else {
        let excess = (abs - 0.92) / 0.08;
        let shaped = 0.92 + 0.08 * excess.tanh();
        x.signum() * shaped.min(1.0)
    }
}

const FFT_SIZE: usize = 512;

/// Analyseur de spectre FFT 512 points (fenêtre de Hann + radix-2) sur 10 bandes.
pub struct SpectrumAnalyzer {
    sample_rate: f32,
    buffer: [f32; FFT_SIZE],
    write_pos: usize,
    samples_since_fft: usize,
    hann: [f32; FFT_SIZE],
    real: [f32; FFT_SIZE],
    imag: [f32; FFT_SIZE],
    smooth: [f32; BAND_COUNT],
    peaks: [f32; BAND_COUNT],
    peak_hold: [u8; BAND_COUNT],
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: u32) -> Self {
        let mut hann = [0.0f32; FFT_SIZE];
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }
        Self {
            sample_rate: (sample_rate as f32).max(8000.0),
            buffer: [0.0; FFT_SIZE],
            write_pos: 0,
            samples_since_fft: 0,
            hann,
            real: [0.0; FFT_SIZE],
            imag: [0.0; FFT_SIZE],
            smooth: [0.0; BAND_COUNT],
            peaks: [0.0; BAND_COUNT],
            peak_hold: [0; BAND_COUNT],
        }
    }

    pub fn push(&mut self, mono_sample: f32) -> Option<([f32; BAND_COUNT], [f32; BAND_COUNT])> {
        self.buffer[self.write_pos] = mono_sample;
        self.write_pos = (self.write_pos + 1) % FFT_SIZE;
        self.samples_since_fft += 1;

        if self.samples_since_fft < 256 {
            return None;
        }
        self.samples_since_fft = 0;
        self.compute_bands();
        Some((self.smooth, self.peaks))
    }

    fn compute_bands(&mut self) {
        for i in 0..FFT_SIZE {
            let idx = (self.write_pos + i) % FFT_SIZE;
            self.real[i] = self.buffer[idx] * self.hann[i];
            self.imag[i] = 0.0;
        }

        fft_radix2(&mut self.real, &mut self.imag);

        let bin_hz = self.sample_rate / FFT_SIZE as f32;
        let max_bin = FFT_SIZE / 2 - 1;

        for band in 0..BAND_COUNT {
            let center = BAND_FREQS[band];
            let low_hz = if band == 0 {
                20.0
            } else {
                (BAND_FREQS[band - 1] * center).sqrt()
            };
            let high_hz = if band == BAND_COUNT - 1 {
                self.sample_rate * 0.48
            } else {
                (center * BAND_FREQS[band + 1]).sqrt()
            };

            let b_start = ((low_hz / bin_hz).floor() as usize).clamp(1, max_bin);
            let b_end = ((high_hz / bin_hz).ceil() as usize).clamp(b_start, max_bin);

            let mut sum_sq = 0.0f32;
            let mut count = 0usize;
            for b in b_start..=b_end {
                let mag = (self.real[b] * self.real[b] + self.imag[b] * self.imag[b]).sqrt()
                    / (FFT_SIZE as f32 * 0.25);
                sum_sq += mag * mag;
                count += 1;
            }
            let rms = if count > 0 {
                (sum_sq / count as f32).sqrt()
            } else {
                0.0
            };
            let db = 20.0 * (rms + 1e-6).log10();
            let norm = ((db + 54.0) / 54.0).clamp(0.0, 1.0);

            let alpha = if norm > self.smooth[band] { 0.55 } else { 0.20 };
            self.smooth[band] += alpha * (norm - self.smooth[band]);

            if self.smooth[band] >= self.peaks[band] {
                self.peaks[band] = self.smooth[band];
                self.peak_hold[band] = 10;
            } else if self.peak_hold[band] > 0 {
                self.peak_hold[band] -= 1;
            } else {
                self.peaks[band] = (self.peaks[band] - 0.025).max(self.smooth[band]);
            }
        }
    }
}

fn fft_radix2(real: &mut [f32; FFT_SIZE], imag: &mut [f32; FFT_SIZE]) {
    let mut j = 0usize;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            real.swap(i, j);
            imag.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= FFT_SIZE {
        let half = len / 2;
        let angle = -2.0 * PI / len as f32;
        let wlen_r = angle.cos();
        let wlen_i = angle.sin();
        let mut i = 0;
        while i < FFT_SIZE {
            let mut wr = 1.0f32;
            let mut wi = 0.0f32;
            for k in 0..half {
                let u_r = real[i + k];
                let u_i = imag[i + k];
                let t_r = real[i + k + half] * wr - imag[i + k + half] * wi;
                let t_i = real[i + k + half] * wi + imag[i + k + half] * wr;
                real[i + k] = u_r + t_r;
                imag[i + k] = u_i + t_i;
                real[i + k + half] = u_r - t_r;
                imag[i + k + half] = u_i - t_i;
                let next_wr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = next_wr;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_or_disabled_eq_is_transparent() {
        let mut eq = EqProcessor::new(44_100, 1);
        eq.set_enabled(false);
        assert!((eq.process(0, 0.42) - 0.42).abs() < 1e-6);

        eq.set_enabled(true);
        eq.set_gains([0.0; BAND_COUNT]);
        for i in 0..100 {
            let x = (i as f32 * 0.1).sin() * 0.5;
            assert!((eq.process(0, x) - x).abs() < 1e-5);
        }
    }

    #[test]
    fn bass_boost_increases_low_freq_energy() {
        let sr = 44_100u32;
        let mut eq = EqProcessor::new(sr, 1);
        eq.set_enabled(true);
        let mut gains = [0.0; BAND_COUNT];
        gains[1] = 12.0; // +12 dB à 64 Hz
        eq.set_gains(gains);

        let mut low_out_sq = 0.0f32;
        let mut high_out_sq = 0.0f32;
        for i in 0..4000 {
            let t = i as f32 / sr as f32;
            let low = (2.0 * PI * 64.0 * t).sin() * 0.2;
            let y = eq.process(0, low);
            if i >= 1000 {
                low_out_sq += y * y;
            }
        }
        eq.reset_state();
        for i in 0..4000 {
            let t = i as f32 / sr as f32;
            let high = (2.0 * PI * 4000.0 * t).sin() * 0.2;
            let y = eq.process(0, high);
            if i >= 1000 {
                high_out_sq += y * y;
            }
        }
        assert!(low_out_sq > high_out_sq * 4.0);
    }

    #[test]
    fn soft_clipper_bounds_extreme_boost() {
        let mut eq = EqProcessor::new(44_100, 1);
        eq.set_enabled(true);
        eq.set_gains([MAX_GAIN_DB; BAND_COUNT]);
        for i in 0..500 {
            let x = if i % 2 == 0 { 0.95 } else { -0.95 };
            let y = eq.process(0, x);
            assert!(y.abs() <= 1.0, "sortie hors bornes: {y}");
        }
    }

    #[test]
    fn spectrum_analyzer_detects_1khz_tone() {
        let sr = 44_100u32;
        let mut analyzer = SpectrumAnalyzer::new(sr);
        let mut last = None;
        for i in 0..1024 {
            let t = i as f32 / sr as f32;
            let s = (2.0 * PI * 1000.0 * t).sin() * 0.5;
            if let Some(res) = analyzer.push(s) {
                last = Some(res);
            }
        }
        let (levels, _) = last.expect("la FFT doit produire des niveaux");
        let max_band = levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(idx, _)| idx)
            .unwrap();
        assert_eq!(max_band, 5); // 1000 Hz = bande 5
    }
}
