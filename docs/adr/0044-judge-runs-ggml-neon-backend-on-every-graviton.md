# 0044. Experiment: the judge runs ggml's NEON CPU backend on every Graviton

- Status: Accepted
- Date: 2026-12-30
- Discussion: https://github.com/katlasik/mnemozyne/issues/122
- Amends: [0017](0017-judge-model-bielik-in-the-image.md), [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md)

## Context

The CPU line from [0043](0043-judge-keeps-three-slots-slow-prefill-came-with-the-host.md) showed that the slow host
is the newest one: Graviton 4 (Neoverse V2, `CPU part` 0xd4f, with SVE2, i8mm and bf16). It read its prompts in 187 s
(12:57 on 2026-12-30), with the speech prompt's 1024-token chunks taking 13 / 26 / 38 / 50 s. The host before it
(61.4 GiB, CPU not logged yet) took 60.5 s, with 8 / 10 / 11 / 13 s chunks. On the fast host a chunk costs about
6.5 s plus 1.6 s per 1024 tokens already cached, and on V2 about 0.5 s plus 12.4 s. The part that grows with the
context is attention over the KV cache, so the slowdown is in attention, not in the matrix products.

The judge's llama.cpp is Ollama's prebuilt one, not built with our `GGML_CPU_ARM_ARCH` (that applies only to
whisper.cpp). `ollama/ollama:0.40.25` ships 8 ggml CPU backends in `/usr/lib/ollama/` and loads the best one the host
supports when the model loads: NEON with dotprod and fp16 (`armv8.2_2`) on Graviton 2, SVE ones (`armv8.2_3`,
`armv8.6_*`, `armv9.2_*`) on Graviton 3 and 4. Graviton 4 runs SVE at 128-bit vectors, and the SVE code path for
attention is the likeliest cause. The bot's runner is x86, so this could not be measured before trying it on test.

## Decision

- **The judge image deletes ggml's SVE CPU backends** (`libggml-cpu-armv8.2_3.so`, `libggml-cpu-armv8.6_*.so`,
  `libggml-cpu-armv9.2_*.so`), so every Graviton loads the NEON backend `armv8.2_2`, the one Graviton 2 already uses.
  The NEON backends without fp16 (`armv8.0_1`, `armv8.2_1`) stay as fallbacks.
- **The judge logs the backend it loads**: the entrypoint also passes on llama.cpp's
  `load_backend: loaded CPU backend from …` line.
- This is an **experiment**. After the deploy we compare `prompts read in` and the chunk times, with the loaded backend,
  on a Graviton 4 start (61.7 GiB) against 187 s, and on the next 61.4 GiB start against ~60 s.
- **To revert**, delete the `RUN rm /usr/lib/ollama/libggml-cpu-…` line from the `judge` stage of the `Dockerfile`
  and supersede this ADR. We revert if Graviton 4 doesn't get faster, or if the fast host turns out to be Graviton 3
  and gets slower without SVE and i8mm. The next thing to try is then `--flash-attn off`.

## Consequences

- If the hypothesis holds, a cold start on Graviton 4 takes about as long as on the fast hosts, and so does a
  verdict that reads the judge prompt uncached.
- Graviton 3 and 4 lose SVE and i8mm for everything, including the matrix products. Graviton 2 loses nothing.
- When Ollama is upgraded, the backends' names may change, and the `rm` then fails the build, so the experiment
  can't silently stop applying.
