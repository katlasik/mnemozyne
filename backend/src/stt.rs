use std::sync::{Mutex, MutexGuard};

use anyhow::{anyhow, Context};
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
/// Beam search is noticeably more accurate than greedy decoding and cheap on clips this short.
const DEFAULT_BEAM_SIZE: i32 = 5;

pub struct Transcriber {
    // whisper.cpp state is not reentrant; requests are serialized through this lock
    state: Mutex<WhisperState>,
    beam_size: i32,
}

impl Transcriber {
    pub fn load(model_path: &str) -> anyhow::Result<Self> {
        let ctx = WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
            .with_context(|| format!("cannot load whisper model {model_path}"))?;
        let state = ctx.create_state().context("cannot create whisper state")?;
        let beam_size = std::env::var("WHISPER_BEAM")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_BEAM_SIZE);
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

fn rms(audio: &[f32]) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    (audio.iter().map(|s| s * s).sum::<f32>() / audio.len() as f32).sqrt()
}

pub fn decode_f32le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}
