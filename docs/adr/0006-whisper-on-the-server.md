# 0006. Run Whisper on the server: large-v3-turbo on a 4 vCPU worker

- Status: Accepted
- Date: 2026-12-19, compressed 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Whisper could run in the browser (whisper.cpp in WebAssembly, or transformers.js with WebGPU), which would remove the
server's speech-to-text cost. But models are 75–550 MB per browser, small models are weak at Polish, phones and older
machines struggle, and the silence, gain and no-speech handling would have to be rewritten for the browser.

On the server, cost per hour grows with vCPUs, and answer latency with model size and vCPUs.

## Options

1. `large-v3-turbo` (q5) on 2 vCPU: same accuracy, slower answers.
2. `large-v3-turbo` (q5) on 4 vCPU: about twice the cost per hour of play.
3. A smaller model on 2 vCPU: faster and cheaper, worse at Polish.

## Decision

- Whisper runs on the server, not in the browser: in the server process on one machine, as the Whisper worker on AWS.
- We keep `ggml-large-v3-turbo-q5_0` and give the AWS worker **4 vCPU / 8 GB** (option 2), then measure real answer
  times and move to 2 vCPU if answers stay fast enough.
- The model is baked into the worker image, so a cold start is only an image pull.

## Consequences

- One speech-to-text setup to tune, with the same quality on every device.
- About $0.18 per hour of play for the worker (est.); nothing while nobody plays.
- Needs a measurement after launch to confirm or downsize.
