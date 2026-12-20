use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{anyhow, Context};
use async_trait::async_trait;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

/// Expected input: mono f32 PCM at 16 kHz, as sent by the browser.
pub const SAMPLE_RATE: usize = 16_000;

/// Below this RMS level the recording is treated as silence. Whisper tends to
/// hallucinate text ("Dziękuję.", subtitle credits) when fed silence.
const SILENCE_RMS: f32 = 0.005;
const NO_SPEECH_PROB: f32 = 0.6;
/// Quiet recordings are amplified so their peak reaches this level (never attenuated).
const TARGET_PEAK: f32 = 0.9;
const MAX_GAIN: f32 = 10.0;

/// Speech to text. The game code only sees this trait, so the deployment can choose where Whisper runs
/// (in this process, or a worker behind a queue; ADR 0006).
#[async_trait]
pub trait SpeechToText: Send + Sync {
    /// `hint` (the question text) helps Whisper spell names and terms from the question correctly.
    async fn transcribe(&self, audio: Vec<f32>, hint: String) -> anyhow::Result<String>;

    /// Gets Whisper ready for the first answer; only a worker behind a queue needs it (a cold start).
    async fn warm_up(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Whisper in this process; inference runs on a blocking thread.
pub struct LocalWhisper(Arc<Transcriber>);

impl LocalWhisper {
    pub fn new(transcriber: Transcriber) -> Self {
        Self(Arc::new(transcriber))
    }
}

#[async_trait]
impl SpeechToText for LocalWhisper {
    async fn transcribe(&self, audio: Vec<f32>, hint: String) -> anyhow::Result<String> {
        let transcriber = self.0.clone();
        tokio::task::spawn_blocking(move || transcriber.transcribe(&audio, &hint))
            .await
            .context("transcription task failed")?
    }
}

pub struct Transcriber {
    // whisper.cpp state is not reentrant; requests are serialized through this lock
    state: Mutex<WhisperState>,
    beam_size: i32,
}

impl Transcriber {
    pub fn load(model_path: &str, beam_size: i32) -> anyhow::Result<Self> {
        let ctx = WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
            .with_context(|| format!("cannot load whisper model {model_path}"))?;
        let state = ctx.create_state().context("cannot create whisper state")?;
        Ok(Self { state: Mutex::new(state), beam_size })
    }

    /// Runs one throwaway inference so GPU kernels are compiled before the first real answer.
    pub fn warm_up(&self) -> anyhow::Result<()> {
        let mut state = self.lock()?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("pl"));
        params.set_print_progress(false);
        state.full(params, &vec![0.0; SAMPLE_RATE * 2]).context("whisper inference failed")?;
        Ok(())
    }

    fn lock(&self) -> anyhow::Result<MutexGuard<'_, WhisperState>> {
        self.state.lock().map_err(|_| anyhow!("whisper state poisoned"))
    }

    /// `hint` (the question text) is passed as the initial prompt so names and
    /// terms from the question are spelled correctly.
    pub fn transcribe(&self, audio: &[f32], hint: &str) -> anyhow::Result<String> {
        if rms(audio) < SILENCE_RMS {
            return Ok(String::new());
        }

        let mut audio = normalize_gain(audio);
        // Whisper needs at least one second of input
        if audio.len() < SAMPLE_RATE + SAMPLE_RATE / 10 {
            audio.resize(SAMPLE_RATE + SAMPLE_RATE / 10, 0.0);
        }

        let strategy = if self.beam_size > 1 {
            SamplingStrategy::BeamSearch { beam_size: self.beam_size, patience: -1.0 }
        } else {
            SamplingStrategy::Greedy { best_of: 1 }
        };
        let mut params = FullParams::new(strategy);
        params.set_language(Some("pl"));
        params.set_initial_prompt(hint);
        params.set_no_context(true);
        params.set_single_segment(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_no_speech_thold(NO_SPEECH_PROB);
        params.set_temperature(0.0);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        let mut state = self.lock()?;
        state.full(params, &audio).context("whisper inference failed")?;

        let text = state
            .as_iter()
            .filter(|s| s.no_speech_probability() < NO_SPEECH_PROB)
            .map(|s| s.to_str_lossy().map(|t| t.into_owned()).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(text.trim().to_string())
    }
}

/// Amplifies quiet recordings so Whisper gets a consistent level; loud ones are left as they are.
fn normalize_gain(audio: &[f32]) -> Vec<f32> {
    let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let gain = if peak > 0.0 { (TARGET_PEAK / peak).clamp(1.0, MAX_GAIN) } else { 1.0 };
    audio.iter().map(|s| s * gain).collect()
}

pub fn rms(audio: &[f32]) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    (audio.iter().map(|s| s * s).sum::<f32>() / audio.len() as f32).sqrt()
}

pub fn decode_f32le(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

/// The recording as a mono 32-bit float WAV at SAMPLE_RATE: lossless, and any audio player opens it.
pub fn wav_f32(audio: &[f32]) -> Vec<u8> {
    const FORMAT_IEEE_FLOAT: u16 = 3;
    const BYTES_PER_SAMPLE: u32 = 4;
    let data_len = audio.len() as u32 * BYTES_PER_SAMPLE;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&FORMAT_IEEE_FLOAT.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE as u32 * BYTES_PER_SAMPLE).to_le_bytes()); // byte rate
    wav.extend_from_slice(&(BYTES_PER_SAMPLE as u16).to_le_bytes()); // block align
    wav.extend_from_slice(&32u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in audio {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_f32_has_a_44_byte_header_and_the_samples_unchanged() {
        let audio = [0.5f32, -0.25, 1.0];
        let wav = wav_f32(&audio);
        assert_eq!(wav.len(), 44 + audio.len() * 4);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), SAMPLE_RATE as u32);
        assert_eq!(decode_f32le(&wav[44..]), audio);
    }
}
