# 0028. Transcribe with Whisper `small`, on the same 4 vCPU worker

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/68

## Context

[0006](0006-whisper-on-the-server.md) chose `large-v3-turbo` for the best Polish and never measured its option 3, a
smaller model. On test, Whisper took about 26 s for every spoken answer, so the app gave up at its 27 s deadline before
the judge could start (API Gateway cuts every request at 30 s, [0011](0011-entry-point-and-frontend.md)). "Turbo" only
shrinks the decoder; the encoder is the full large-v3 one, it always processes Whisper's whole 30 s window, and almost
all the time goes there.

Measured on 4 CPU cores, beam 5, 10 answers spoken by Piper, with the app's prompt (the question and the expected
answer):

| model | file | time per answer | right (of 10) |
|---|---|---|---|
| base (q5_1) | 60 MB | 1.5 s | 9 |
| small (q5_1) | 190 MB | 5.5 s | 10 |
| medium (q5_0) | 540 MB | 17 s | 10 |
| large-v3-turbo (q5_0) | 575 MB | 28 s | 10 |

Without the expected answer in the prompt, `small` misspells names and `base` is unusable. With it, none of 6 wrong
answers was turned into the right one. Piper's clean voice is easier than a real microphone, so this is a sanity
check, not a benchmark.

## Decision

- We use `ggml-small-q5_1` everywhere: the default `WHISPER_MODEL`, the Whisper worker image, local setup and the
  desktop build ([0024](0024-standalone-desktop-build.md)), so the game behaves the same on every device.
- The AWS Whisper worker stays at **4 vCPU / 8 GB**. We don't add vCPUs to make `large-v3-turbo` fast enough.
- This replaces 0006's choice of model; the rest of 0006 (Whisper on the server, the model baked into the image)
  stands.

## Consequences

- Transcription takes about 5 s instead of 26 s, so an answer (with the verdict) should take about 11–13 s, under the
  27 s deadline (est., to be confirmed from the `transcribe` and `total` times in the logs, [0027](0027-structured-logging-and-request-tracing.md)).
- The worker image and the local download are about 385 MB smaller.
- Recognition depends on the prompt: names and rare words are spelled right only because the expected answer is in
  it. Noise and accents hurt `small` more than `large`; misheard answers show up in question reports.
- Going back is one env var (`WHISPER_MODEL`) plus the image's model file.
