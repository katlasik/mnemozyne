# 0033. The Whisper worker runs on 8 vCPU and uses all of them

- Status: Accepted
- Date: 2026-12-28
- Discussion: https://github.com/katlasik/mnemozyne/issues/95

## Context

[0028](0028-whisper-small-model.md) kept the Whisper worker at 4 vCPU / 8 GB. On test, transcribing an answer with
`small` takes about 8.5 s (1.9–3.4 s of audio, logs of 2026-12-27 and 12-28), the biggest part of the 16–23 s a
player waits for a verdict. The maintainer asked to try a bigger task.

whisper.cpp runs on `min(4, cores)` threads unless the caller sets a number, and the app never did. A bigger task
alone would leave the extra vCPUs idle.

## Decision

- The Whisper worker task on AWS has **8 vCPU / 16 GB** (16 GB is Fargate's smallest memory for 8 vCPU). This
  replaces 0028's "stays at 4 vCPU / 8 GB"; the rest of 0028 (the `small` model everywhere) stands.
- Whisper runs on as many threads as the process has cores (`available_parallelism`), on every device.

## Consequences

- Transcription should get faster, but not twice as fast: the encoder scales well with threads, beam search over 5
  decoders less so (est., to be confirmed from the `transcribe` times in the `job` lines,
  [0027](0027-structured-logging-and-request-tracing.md)).
- The always-on Whisper task ([0020](0020-workers-always-on.md)) costs twice as much. If transcription doesn't get
  clearly faster, we go back to 4 vCPU / 8 GB with a new ADR; the thread setting can stay.
- On a laptop Whisper now uses every core instead of 4, which can make the rest of the machine slower during a
  transcription; with Metal on macOS most of the work is on the GPU anyway.
