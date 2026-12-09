/// Génère un extrait WAV PCM 16 bits (mélodie simple, déterministe).
pub fn synthesize_wav(seed: u32, duration_secs: f32, sample_rate: u32, channels: u16) -> Vec<u8> {
    let channels = channels.max(1);
    let frames = (duration_secs.max(0.05) * sample_rate as f32) as usize;
    let mut pcm = Vec::with_capacity(frames * channels as usize);
    for frame in 0..frames {
        let t = frame as f32 / sample_rate as f32;
        let sample = melody(seed, t);
        let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        for _ in 0..channels {
            pcm.push(value);
        }
    }
    wrap_wav(&pcm, channels, sample_rate)
}

fn melody(seed: u32, t: f32) -> f32 {
    const SCALE: [f32; 7] = [196.0, 220.0, 246.94, 261.63, 293.66, 329.63, 392.0];
    let octave = 1.0 + (seed % 3) as f32 * 0.5;
    let step = ((t * 1.6) as usize + seed as usize) % SCALE.len();
    let freq = SCALE[step] * octave;
    let local = (t * 1.6).fract();
    let env = if local < 0.04 {
        local / 0.04
    } else {
        (1.0 - local).powf(1.15)
    };
    let phase = 2.0 * std::f32::consts::PI * freq * t;
    (phase.sin() * 0.72 + (phase * 2.0).sin() * 0.18) * env * 0.55
}

fn wrap_wav(pcm: &[i16], channels: u16, sample_rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_riff() {
        let wav = synthesize_wav(3, 0.2, 8_000, 1);
        assert!(wav.starts_with(b"RIFF"));
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 44);
    }
}
