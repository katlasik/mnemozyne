# 0005. Carry audio inline in SQS messages

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Whisper jobs need the recorded answer. The browser sends mono f32 PCM at 16 kHz (~64 KB/s); recordings are capped at 15 s (`MAX_AUDIO_SECS`). SQS messages can be up to 1 MiB (raised from 256 KiB in August 2025).

## Options

1. Upload audio to S3, put the key in the job: no size limit, two extra S3 round trips (~50–100 ms).
2. Put the audio in the message: 16-bit PCM, base64, at most ~640 KB for 15 s.

## Decision

We will put the audio inline (option 2) for now, converted to 16-bit PCM and base64-encoded.

## Consequences

- Fewer moving parts and lower latency; no S3 bucket or permissions for audio.
- Recordings longer than ~20 s would not fit; if needed, switch to option 1 in a new ADR.
