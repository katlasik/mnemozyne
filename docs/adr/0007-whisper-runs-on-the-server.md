# 0007. Run Whisper on the server, not in the browser

- Status: Accepted
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Whisper can run in the browser (whisper.cpp in WebAssembly, or transformers.js with WebGPU), which would remove most of the server's speech-to-text cost. But models are 75–550 MB per browser, small models are weak at Polish, phones and older machines struggle, and the silence/gain/no-speech handling in `stt.rs` would have to be rewritten in TypeScript.

## Decision

We will run Whisper as a server-side service: the SQS worker on AWS ([0004](0004-whisper-and-judge-requests-over-sqs.md)), `LocalWhisper` in self-hosted and desktop builds ([0006](0006-external-services-behind-traits.md)).

## Consequences

- One speech-to-text implementation to tune; the same quality on every device.
- The server pays for transcription. In-browser Whisper with server fallback can be reconsidered in a new ADR.
