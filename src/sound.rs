//! 提示音：现场合成三音小旋律，不依赖系统声音方案和外部文件。
//! 启用 = 上行琶音 C5-E5-G5；停用 = 下行琶音 G5-E5-C5。
//! 合成公式、采样率、包络与 WAV 头格式与原 C# 版 Tones 逐项一致。

use std::sync::OnceLock;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const SAMPLE_RATE: i32 = 22050;

static START_WAVE: OnceLock<Vec<u8>> = OnceLock::new();
static STOP_WAVE: OnceLock<Vec<u8>> = OnceLock::new();

pub fn start_wave() -> &'static [u8] {
    START_WAVE.get_or_init(|| build_melody(&[523.25, 659.25, 783.99], 0.13, 0.02, 0.34))
}

pub fn stop_wave() -> &'static [u8] {
    STOP_WAVE.get_or_init(|| build_melody(&[783.99, 659.25, 523.25], 0.13, 0.02, 0.34))
}

pub fn play_start() {
    play(start_wave());
}

pub fn play_stop() {
    play(stop_wave());
}

/// 停止播放并释放（对应原 Tones.Dispose）。
pub fn dispose() {
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}

fn play(wav: &'static [u8]) {
    // 没有声卡 / 音频服务被禁用时 PlaySound 静默失败，无需处理返回值
    unsafe {
        PlaySoundW(
            wav.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

fn build_melody(notes: &[f64], note_seconds: f64, gap_seconds: f64, amplitude: f64) -> Vec<u8> {
    let note_samples = (SAMPLE_RATE as f64 * note_seconds) as usize;
    let gap_samples = (SAMPLE_RATE as f64 * gap_seconds) as usize;
    let total = notes.len() * note_samples + (notes.len() - 1) * gap_samples;

    let mut samples = vec![0i16; total];
    let mut pos = 0usize;

    for &f in notes {
        for i in 0..note_samples {
            let t = i as f64 / SAMPLE_RATE as f64;

            let mut env = 1.0f64;
            const ATTACK: f64 = 0.010;
            if t < ATTACK {
                env = t / ATTACK;
            }

            let decay = (-t * 5.5).exp();

            let remaining = note_seconds - t;
            const RELEASE: f64 = 0.025;
            if remaining < RELEASE {
                let k = (remaining / RELEASE).max(0.0);
                env *= k;
            }

            let pi2 = 2.0 * std::f64::consts::PI;
            let w = (pi2 * f * t).sin()
                + 0.30 * (pi2 * 2.0 * f * t).sin()
                + 0.10 * (pi2 * 3.0 * f * t).sin();

            let v = w * decay * env * amplitude / 1.40;
            samples[pos + i] = (v * 32767.0) as i16;
        }
        pos += note_samples + gap_samples;
    }

    pack_wav(&samples)
}

fn pack_wav(samples: &[i16]) -> Vec<u8> {
    let data_size = samples.len() * 2;
    let mut wav = Vec::with_capacity(44 + data_size);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // 单声道
    wav.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    wav.extend_from_slice(&((SAMPLE_RATE * 2) as u32).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // 16 位
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data_size as u32).to_le_bytes());

    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_layout_matches_csharp() {
        let wav = start_wave();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(wav.len(), 44 + 9480 * 2);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 22050);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 9480 * 2);
        // 第一个音符开头在 attack 段内幅度很小，不应静音
        let first = i16::from_le_bytes(wav[44..46].try_into().unwrap());
        let peak = wav[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes(c.try_into().unwrap()).abs())
            .max()
            .unwrap();
        assert_eq!(first, 0);
        assert!(peak > 4000 && peak < 32767, "peak = {peak}");
    }

    #[test]
    fn start_and_stop_have_same_shape_but_different_content() {
        let a = start_wave();
        let b = stop_wave();
        assert_eq!(a.len(), b.len());
        assert_ne!(a[44..], b[44..]);
    }
}
