# 0012. Whisper model and worker size

- Status: Proposed (issue #1, decision 4)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

The app uses `ggml-large-v3-turbo-q5_0`. Worker cost per hour scales with vCPUs; answer latency with model size and vCPUs.

## Options

1. `large-v3-turbo` (q5) on 2 vCPU: same accuracy, slower answers.
2. `large-v3-turbo` (q5) on 4 vCPU: ~2× cost per hour of play.
3. A smaller model (`small`, `base`) on 2 vCPU: faster and cheaper, worse at Polish.

## Decision

Pending.
