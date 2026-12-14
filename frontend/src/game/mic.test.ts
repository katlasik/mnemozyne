import { describe, expect, it, vi } from "vitest";

import { END_SILENCE_MS, MIN_SPEECH_MS, concat, downsample, rms, speechEndDetector } from "./mic";

describe("audio helpers", () => {
  it("concatenates chunks", () => {
    expect([...concat([new Float32Array([1, 2]), new Float32Array([3])])]).toEqual([1, 2, 3]);
  });

  it("averages windows when downsampling", () => {
    const out = downsample(new Float32Array([1, 3, 5, 7, 9, 11]), 48000, 16000);
    expect([...out]).toEqual([3, 9]);
  });

  it("leaves audio already at the target rate alone", () => {
    const input = new Float32Array([1, 2, 3]);
    expect(downsample(input, 16000, 16000)).toBe(input);
  });

  it("computes RMS", () => {
    expect(rms(new Float32Array([3, -3, 3, -3]))).toBe(3);
  });
});

describe("speechEndDetector", () => {
  const LOUD = 0.5;
  const QUIET = 0;

  it("ends after speech followed by enough silence", () => {
    const onEnd = vi.fn();
    const feed = speechEndDetector(onEnd);
    feed(LOUD, MIN_SPEECH_MS);
    feed(QUIET, END_SILENCE_MS - 1);
    expect(onEnd).not.toHaveBeenCalled();
    feed(QUIET, 1);
    expect(onEnd).toHaveBeenCalledOnce();
    feed(QUIET, END_SILENCE_MS);
    expect(onEnd).toHaveBeenCalledOnce();
  });

  it("ignores silence before any speech and too-short blips", () => {
    const onEnd = vi.fn();
    const feed = speechEndDetector(onEnd);
    feed(QUIET, END_SILENCE_MS * 2);
    feed(LOUD, MIN_SPEECH_MS - 1);
    feed(QUIET, END_SILENCE_MS * 2);
    expect(onEnd).not.toHaveBeenCalled();
  });

  it("restarts the silence count when speech resumes", () => {
    const onEnd = vi.fn();
    const feed = speechEndDetector(onEnd);
    feed(LOUD, MIN_SPEECH_MS);
    feed(QUIET, END_SILENCE_MS - 10);
    feed(LOUD, 10);
    feed(QUIET, END_SILENCE_MS - 10);
    expect(onEnd).not.toHaveBeenCalled();
  });
});
