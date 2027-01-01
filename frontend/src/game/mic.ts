// Microphone capture for Whisper: mono f32 at 16 kHz, with a simple voice-activity detector that
// ends the answer early once the player has spoken and gone quiet.

export const WHISPER_RATE = 16000;
// Early stop: once the player has spoken, this much quiet ends the answer before the time is up.
export const SPEECH_RMS = 0.02; // a 128-sample chunk this loud counts as speech
export const MIN_SPEECH_MS = 150; // ignore clicks and breaths shorter than this
export const END_SILENCE_MS = 700; // long enough for the pauses in "trias, jura, kreda"

type Vad = (level: number, chunkMs: number) => void;

export class Mic {
  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  /** Samples are only kept while this is set (i.e. while recording). */
  private chunks: Float32Array[] | null = null;
  private vad: Vad | null = null;

  constructor(private readonly onLevel: (level: number) => void) {}

  /** Opens the microphone once per game; throws if access is denied. */
  async open() {
    if (this.ctx) return;
    const stream = await navigator.mediaDevices.getUserMedia({
      // Browser noise suppression smears consonants, which hurts Whisper more than the noise itself.
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: false },
    });
    // Ask the browser for 16 kHz directly: its resampler is far cleaner than our box filter,
    // which stays only as a fallback for browsers that refuse a custom rate.
    let ctx: AudioContext | undefined;
    let source: MediaStreamAudioSourceNode;
    try {
      ctx = new AudioContext({ sampleRate: WHISPER_RATE });
      source = ctx.createMediaStreamSource(stream);
    } catch (e) {
      console.warn("16 kHz AudioContext unavailable, resampling in JS", e);
      void ctx?.close();
      ctx = new AudioContext();
      source = ctx.createMediaStreamSource(stream);
    }
    await ctx.audioWorklet.addModule("/recorder-worklet.js");
    const node = new AudioWorkletNode(ctx, "recorder");
    const sampleRate = ctx.sampleRate;
    node.port.onmessage = (e: MessageEvent<Float32Array>) => {
      const level = rms(e.data);
      this.onLevel(level);
      if (this.chunks) {
        this.chunks.push(e.data);
        this.vad?.(level, (e.data.length / sampleRate) * 1000);
      }
    };
    source.connect(node);
    this.ctx = ctx;
    this.stream = stream;
  }

  /**
   * Records until `ms` (+ `tailMs`) pass, the player stops talking, or `abort` settles.
   * Returns 16 kHz samples; the caller decides whether an aborted recording is used.
   */
  async record(ms: number, tailMs: number, abort: Promise<unknown>): Promise<Float32Array<ArrayBuffer>> {
    const ctx = this.ctx;
    if (!ctx) throw new Error("microphone not open");
    await ctx.resume();
    this.chunks = [];
    // keep listening briefly after the time is up so a word said right at the deadline isn't cut off
    await Promise.race([sleep(ms + tailMs), abort, this.endOfSpeech()]);
    const chunks = this.chunks;
    this.chunks = null;
    this.vad = null;
    return downsample(concat(chunks), ctx.sampleRate, WHISPER_RATE);
  }

  /** Resolves once speech has been heard and then followed by END_SILENCE_MS of quiet. */
  private endOfSpeech(): Promise<void> {
    return new Promise((resolve) => {
      const detector = speechEndDetector(() => {
        this.vad = null;
        resolve();
      });
      this.vad = detector;
    });
  }

  close() {
    this.chunks = null;
    this.vad = null;
    this.stream?.getTracks().forEach((t) => t.stop());
    void this.ctx?.close();
    this.stream = null;
    this.ctx = null;
  }
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** The samples per chunk the recorder worklet sends, by which `heardSpeech` measures. */
const CHUNK_SAMPLES = 128;

/** Whether a recording at `rate` holds at least MIN_SPEECH_MS of speech, by the same levels as the end detector. */
export function heardSpeech(samples: Float32Array, rate = WHISPER_RATE): boolean {
  let speechMs = 0;
  for (let start = 0; start < samples.length; start += CHUNK_SAMPLES) {
    const chunk = samples.subarray(start, start + CHUNK_SAMPLES);
    if (rms(chunk) >= SPEECH_RMS) speechMs += (chunk.length / rate) * 1000;
  }
  return speechMs >= MIN_SPEECH_MS;
}

/** Feeds on (level, chunk duration) pairs; calls `onEnd` once after speech then enough silence. */
export function speechEndDetector(onEnd: () => void): Vad {
  let speechMs = 0;
  let silenceMs = 0;
  let done = false;
  return (level, chunkMs) => {
    if (done) return;
    if (level >= SPEECH_RMS) {
      speechMs += chunkMs;
      silenceMs = 0;
    } else if (speechMs >= MIN_SPEECH_MS) {
      silenceMs += chunkMs;
      if (silenceMs >= END_SILENCE_MS) {
        done = true;
        onEnd();
      }
    }
  };
}

export function rms(samples: Float32Array): number {
  let sum = 0;
  for (const s of samples) sum += s * s;
  return Math.sqrt(sum / samples.length);
}

export function concat(chunks: Float32Array[]): Float32Array<ArrayBuffer> {
  const out = new Float32Array(chunks.reduce((n, c) => n + c.length, 0));
  let offset = 0;
  for (const c of chunks) {
    out.set(c, offset);
    offset += c.length;
  }
  return out;
}

/** Box-filter decimation: averages each source window into one output sample. */
export function downsample(input: Float32Array<ArrayBuffer>, fromRate: number, toRate: number): Float32Array<ArrayBuffer> {
  if (fromRate === toRate) return input;
  const ratio = fromRate / toRate;
  const out = new Float32Array(Math.floor(input.length / ratio));
  for (let i = 0; i < out.length; i++) {
    const start = Math.floor(i * ratio);
    const end = Math.min(Math.floor((i + 1) * ratio), input.length);
    let sum = 0;
    for (let j = start; j < end; j++) sum += input[j];
    out[i] = sum / Math.max(1, end - start);
  }
  return out;
}
