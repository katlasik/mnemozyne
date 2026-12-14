// Speech output: Piper (neural, local) via /api/tts, falling back to the browser's own speech
// synthesis for the rest of the session if Piper is unavailable. Also plays the verdict tones.

import { SPEECH_LANGUAGE } from "../i18n";

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

interface Tone {
  freq: number;
  endFreq?: number;
  start: number;
  dur: number;
}

/** Ranks system voices: local over online (online voices send the text away), then quality. */
export function voiceScore(v: Pick<SpeechSynthesisVoice, "name" | "lang" | "localService">): number {
  const name = v.name.toLowerCase();
  let score = 0;
  if (/premium/.test(name)) score += 4;
  if (/enhanced|ulepszon|neural|natural/.test(name)) score += 3;
  if (v.localService) score += 10;
  if (v.lang === SPEECH_LANGUAGE) score += 1;
  return score;
}

export class Speech {
  private piperAvailable = true;
  private readonly cache = new Map<string, Promise<Blob | null>>();
  /** Source node while Piper audio is playing. */
  private currentAudio: AudioBufferSourceNode | null = null;
  /** Holds utterances being spoken so Chrome doesn't garbage-collect them and drop their onend. */
  private readonly utterances = new Set<SpeechSynthesisUtterance>();
  /**
   * Created on the Start click: an AudioContext unlocked by a user gesture plays later audio
   * without tripping autoplay rules (Safari blocks Audio.play() outside a gesture).
   */
  private ctx: AudioContext | null = null;
  private voice: SpeechSynthesisVoice | null = null;

  /** `silenced()` true means: don't start new sound (the game is paused or stopped). */
  constructor(private readonly silenced: () => boolean) {
    this.pickVoice();
    speechSynthesis.addEventListener("voiceschanged", this.pickVoice);
  }

  /** Must run synchronously inside a user gesture. */
  unlock() {
    if (!this.ctx) this.ctx = new AudioContext();
    void this.ctx.resume();
  }

  private pickVoice = () => {
    const voices = speechSynthesis
      .getVoices()
      .filter((v) => v.lang.toLowerCase().startsWith("pl"))
      .sort((a, b) => voiceScore(b) - voiceScore(a));
    this.voice = voices[0] ?? null;
  };

  fetch(text: string): Promise<Blob | null> {
    if (!this.piperAvailable) return Promise.resolve(null);
    let p = this.cache.get(text);
    if (!p) {
      p = fetch("/api/tts", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text }),
      })
        .then((res) => {
          if (!res.ok) throw new Error(`tts ${res.status}`);
          return res.blob();
        })
        .catch((e) => {
          console.warn("Piper unavailable, using browser voice", e);
          this.piperAvailable = false;
          this.cache.delete(text);
          return null;
        });
      this.cache.set(text, p);
    }
    return p;
  }

  /** Starts synthesizing in the background so the next question plays without a gap. */
  prefetch(text: string | undefined) {
    if (text) void this.fetch(text);
  }

  stop() {
    speechSynthesis.cancel();
    this.currentAudio?.stop(); // fires onended, which resolves speak()
  }

  async speak(text: string): Promise<void> {
    this.stop();
    if (this.silenced()) return;
    const wav = await this.fetch(text);
    this.cache.delete(text); // each text is spoken once; keep the cache small
    if (this.silenced()) return;
    if (wav && this.ctx) {
      try {
        return await this.playBuffer(await this.ctx.decodeAudioData(await wav.arrayBuffer()));
      } catch (e) {
        console.warn("cannot play Piper audio, using browser voice", e);
      }
    }
    return this.speakWithBrowser(text);
  }

  private playBuffer(buffer: AudioBuffer): Promise<void> {
    const ctx = this.ctx!;
    return new Promise((resolve) => {
      const src = ctx.createBufferSource();
      src.buffer = buffer;
      src.connect(ctx.destination);
      src.onended = () => {
        if (this.currentAudio === src) this.currentAudio = null;
        resolve();
      };
      this.currentAudio = src;
      src.start();
    });
  }

  private speakWithBrowser(text: string): Promise<void> {
    return new Promise((resolve) => {
      const u = new SpeechSynthesisUtterance(text);
      u.lang = SPEECH_LANGUAGE;
      if (this.voice) u.voice = this.voice;
      const done = () => {
        this.utterances.delete(u);
        resolve();
      };
      u.onend = done;
      u.onerror = done;
      this.utterances.add(u);
      speechSynthesis.speak(u);
    });
  }

  // --- verdict sounds: synthesized with Web Audio, so no sound files are needed ---

  /** Correct answer: short rising two-tone beep. */
  playGood() {
    return this.playTones(
      [
        { freq: 880, start: 0, dur: 0.12 },
        { freq: 1320, start: 0.13, dur: 0.18 },
      ],
      { type: "sine", volume: 0.3 },
    );
  }

  /** Wrong answer: low, falling buzzer horn. */
  playBad() {
    return this.playTones(
      [
        { freq: 160, endFreq: 120, start: 0, dur: 0.6 },
        { freq: 163, endFreq: 122, start: 0, dur: 0.6 }, // slight detune makes it buzz like a horn
      ],
      { type: "sawtooth", volume: 0.18, lowpass: 1200 },
    );
  }

  /** Plays tones through a shared envelope; resolves when done. */
  private playTones(
    tones: Tone[],
    { type, volume, lowpass }: { type: OscillatorType; volume: number; lowpass?: number },
  ): Promise<void> {
    const ctx = this.ctx;
    if (!ctx || this.silenced()) return Promise.resolve();
    const t0 = ctx.currentTime + 0.02;
    let out: AudioNode = ctx.destination;
    if (lowpass) {
      const filter = ctx.createBiquadFilter();
      filter.type = "lowpass";
      filter.frequency.value = lowpass;
      filter.connect(out);
      out = filter;
    }
    let end = t0;
    for (const { freq, endFreq, start, dur } of tones) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      const s = t0 + start;
      osc.type = type;
      osc.frequency.setValueAtTime(freq, s);
      if (endFreq) osc.frequency.linearRampToValueAtTime(endFreq, s + dur);
      gain.gain.setValueAtTime(0, s);
      gain.gain.linearRampToValueAtTime(volume, s + 0.01);
      gain.gain.setValueAtTime(volume, s + dur - 0.05);
      gain.gain.linearRampToValueAtTime(0, s + dur);
      osc.connect(gain).connect(out);
      osc.start(s);
      osc.stop(s + dur);
      end = Math.max(end, s + dur);
    }
    return sleep((end - ctx.currentTime) * 1000);
  }

  dispose() {
    this.stop();
    speechSynthesis.removeEventListener("voiceschanged", this.pickVoice);
  }
}
