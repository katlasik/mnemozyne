// Speech output: Piper (neural, local) via /api/tts. If Piper fails, the line is skipped. Also plays the
// verdict tones and the buzzer ping of the multiplayer game.

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

interface Tone {
  freq: number;
  endFreq?: number;
  start: number;
  dur: number;
}

export const DEFAULT_VOLUME = 0.8;
/** How long the room echoes a line after the speakers have played it, for `Speech.settled`. */
export const SPEAKER_TAIL_MS = 200;
const VOLUME_KEY = "mnemozyne.volume";

/** A volume in 0..1; anything unreadable falls back to the default. */
export function clampVolume(v: unknown): number {
  const n = typeof v === "string" && v.trim() !== "" ? Number(v) : v;
  return typeof n === "number" && Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : DEFAULT_VOLUME;
}

export function loadVolume(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): number {
  try {
    return clampVolume(storage?.getItem(VOLUME_KEY));
  } catch {
    return DEFAULT_VOLUME; // storage blocked (e.g. private mode)
  }
}

export function saveVolume(v: number, storage: Pick<Storage, "setItem"> | undefined = globalThis.localStorage) {
  try {
    storage?.setItem(VOLUME_KEY, String(clampVolume(v)));
  } catch {
    // storage blocked: the setting just isn't remembered
  }
}

export class Speech {
  private readonly cache = new Map<string, Promise<Blob | null>>();
  /** Aborts every synthesis request in flight; replaced by `cancelFetches()`. */
  private fetches = new AbortController();
  /** Source node while Piper audio is playing. */
  private currentAudio: AudioBufferSourceNode | null = null;
  /** Bumped by `stop()`: a line still being fetched when it changes is not played. */
  private stops = 0;
  /**
   * Created on the Start click: an AudioContext unlocked by a user gesture plays later audio
   * without tripping autoplay rules (Safari blocks Audio.play() outside a gesture).
   */
  private ctx: AudioContext | null = null;
  /** Everything (voice and verdict tones) goes through this, so the volume applies to all of it. */
  private master: GainNode | null = null;

  /** `silenced()` true means: don't start new sound (the game is paused or stopped). */
  constructor(
    private readonly silenced: () => boolean,
    private volume = DEFAULT_VOLUME,
  ) {}

  /** Must run synchronously inside a user gesture. */
  unlock() {
    if (!this.ctx) {
      this.ctx = new AudioContext();
      this.master = this.ctx.createGain();
      this.master.gain.value = this.volume;
      this.master.connect(this.ctx.destination);
    }
    void this.ctx.resume();
  }

  /** 0..1; applies at once to Piper audio and tones. */
  setVolume(volume: number) {
    this.volume = clampVolume(volume);
    if (this.master && this.ctx) this.master.gain.setTargetAtTime(this.volume, this.ctx.currentTime, 0.02);
  }

  /** The speech for `text`; a request already made for it (e.g. by `prefetch`) is reused, not repeated. */
  fetch(text: string): Promise<Blob | null> {
    const cached = this.cache.get(text);
    if (cached) return cached;
    const { signal } = this.fetches;
    const p: Promise<Blob | null> = fetch("/api/tts", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ text }),
      signal,
    })
      .then((res) => {
        if (!res.ok) throw new Error(`tts ${res.status}`);
        return res.blob();
      })
      .catch((e) => {
        if (!signal.aborted) console.error("Piper unavailable, line not spoken", e);
        if (this.cache.get(text) === p) this.cache.delete(text);
        return null;
      });
    this.cache.set(text, p);
    return p;
  }

  /**
   * Starts synthesizing in the background, one text after another (so the first one, needed first, gets Piper to
   * itself), so the lines play without a gap.
   */
  prefetch(...texts: (string | undefined)[]) {
    const { signal } = this.fetches;
    void texts.reduce<Promise<unknown>>(
      (previous, text) => previous.then(() => (text && !signal.aborted ? this.fetch(text) : undefined)),
      Promise.resolve(),
    );
  }

  /** Drops all synthesized and pending speech (the game ended); nothing fetched so far is played. */
  cancelFetches() {
    this.fetches.abort();
    this.fetches = new AbortController();
    this.cache.clear();
  }

  /** Stops the line playing now and drops any line still waiting for its audio. */
  stop() {
    this.stops++;
    this.currentAudio?.stop(); // fires onended, which resolves speak()
  }

  /**
   * Says `text` unless the game is paused or stopped. `onStart` gets how long the line lasts, in ms, when it starts
   * playing. Resolves to whether it was played (also when cut short); false: silenced, stopped before it started, or
   * Piper failed.
   */
  speak(text: string, onStart?: (ms: number) => void): Promise<boolean> {
    return this.say(text, this.silenced, onStart);
  }

  /**
   * Speaks a line the player asked for, also while the game is paused (re-reading a past question).
   * `cancelled()` true means: don't start it any more.
   */
  speakOnRequest(text: string, cancelled: () => boolean): Promise<boolean> {
    return this.say(text, cancelled);
  }

  private async say(text: string, silenced: () => boolean, onStart?: (ms: number) => void): Promise<boolean> {
    if (silenced()) return false; // a silenced line doesn't cut off one asked for while paused
    this.stop();
    const stops = this.stops;
    const wav = await this.fetch(text);
    this.cache.delete(text); // each text is spoken once; keep the cache small
    if (silenced() || stops !== this.stops || !wav || !this.ctx) return false;
    try {
      await this.playBuffer(await this.ctx.decodeAudioData(await wav.arrayBuffer()), onStart);
      return true;
    } catch (e) {
      console.error("cannot play Piper audio", e);
      return false;
    }
  }

  /** Dev tool: plays a recording back. Plays while paused too, since that's when it is asked for. */
  playRecording(samples: Float32Array<ArrayBuffer>, sampleRate: number): Promise<void> {
    this.stop();
    if (!this.ctx || samples.length === 0) return Promise.resolve();
    const buffer = this.ctx.createBuffer(1, samples.length, sampleRate);
    buffer.copyToChannel(samples, 0);
    return this.playBuffer(buffer);
  }

  private playBuffer(buffer: AudioBuffer, onStart?: (ms: number) => void): Promise<void> {
    const ctx = this.ctx!;
    return new Promise((resolve) => {
      const src = ctx.createBufferSource();
      src.buffer = buffer;
      src.connect(this.master ?? ctx.destination);
      src.onended = () => {
        if (this.currentAudio === src) this.currentAudio = null;
        resolve();
      };
      this.currentAudio = src;
      src.start();
      onStart?.(buffer.duration * 1000);
    });
  }

  // --- game sounds: synthesized with Web Audio, so no sound files are needed ---

  /** Correct answer: short rising two-tone beep. */
  playGood() {
    return this.playTones(
      [
        { freq: 880, start: 0, dur: 0.12 },
        { freq: 1320, start: 0.13, dur: 0.18 },
      ],
      { type: "sine", volume: 0.12 },
    );
  }

  /** Wrong answer: low, falling buzzer horn. */
  playBad() {
    return this.playTones(
      [
        { freq: 160, endFreq: 120, start: 0, dur: 0.6 },
        { freq: 163, endFreq: 122, start: 0, dur: 0.6 }, // slight detune makes it buzz like a horn
      ],
      { type: "sawtooth", volume: 0.07, lowpass: 1200 },
    );
  }

  /** The buzzers open in the multiplayer game: one short, high ping. */
  playBuzzersOpen() {
    return this.playTones([{ freq: 1760, start: 0, dur: 0.15 }], { type: "triangle", volume: 0.1 });
  }

  /** Plays tones through a shared envelope; resolves when done. */
  private playTones(
    tones: Tone[],
    { type, volume, lowpass }: { type: OscillatorType; volume: number; lowpass?: number },
  ): Promise<void> {
    const ctx = this.ctx;
    if (!ctx || this.silenced()) return Promise.resolve();
    const t0 = ctx.currentTime + 0.02;
    let out: AudioNode = this.master ?? ctx.destination;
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

  /**
   * Resolves once what was played has left the speakers: playback ends in the audio context before the sound reaches
   * them, so a recording started at once would hear the host's last words (ADR 0057).
   */
  settled(): Promise<void> {
    return sleep(settleMs(this.ctx));
  }

  dispose() {
    this.stop();
  }
}

/** How long after playback ends the speakers are quiet: the audio output's latency plus SPEAKER_TAIL_MS. */
export function settleMs(ctx: Pick<AudioContext, "baseLatency" | "outputLatency"> | null): number {
  // older Safari has no outputLatency
  return ((ctx?.baseLatency ?? 0) + (ctx?.outputLatency ?? 0)) * 1000 + SPEAKER_TAIL_MS;
}
