# syntax=docker/dockerfile:1
# The server images for AWS (ADR 0003, architecture.md "Build and deploy"), one target each, built for linux/arm64:
#   app      the game server, API only: CloudFront serves the frontend (ADR 0011)
#   whisper  the Whisper worker, with the Whisper model
#   judge    the judge worker: Ollama and Bielik 4.5B in the image (ADR 0017)
# Build from the repo root: docker build --platform linux/arm64 --target <name> -t mnemozyne-<name> .

FROM rust:1-bookworm AS backend
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang libclang-dev && rm -rf /var/lib/apt/lists/*
# whisper.cpp would otherwise be tuned for the build machine's CPU (-march=native) and could crash on the server's
# with "illegal instruction". Fargate's ARM tasks run on Graviton 2 or newer (armv8.2-a with dotprod and fp16); the
# AVX flags only apply to x86 builds, where AVX2 runs on every current EC2 instance.
ENV GGML_NATIVE=OFF GGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16 GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY backend/ backend/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --release --locked --features aws && cp target/release/mnemozyne /mnemozyne

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app

FROM runtime AS whisper
ENV WORKER=whisper WHISPER_MODEL=/app/models/ggml-small-q5_1.bin
# the model before the binary, so pushes where only the code changed reuse its layer
ADD --checksum=sha256:ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb \
    https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin $WHISPER_MODEL
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne
CMD ["mnemozyne"]

FROM ollama/ollama:0.40.25 AS judge
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
# Ollama listens only inside the task; the model stays loaded between jobs until the task stops. Each of the 4 slots
# keeps what it has read of a prompt, so the judge, fact and speech prompts (the worker reads them once at start) and
# the summary's explanations each keep their processed instructions instead of evicting each other's (ADR 0043, 0049)
ENV OLLAMA_HOST=127.0.0.1:11434 OLLAMA_KEEP_ALIVE=-1 OLLAMA_NUM_PARALLEL=4
# Experiment: ggml picks a CPU backend at start by the host's features. The SVE ones are deleted, so every Graviton
# runs the NEON backend Graviton 2 picks (armv8.2_2), as prefill was much slower on Graviton 4's. To revert, delete
# this RUN (ADR 0044)
RUN rm /usr/lib/ollama/libggml-cpu-armv8.2_3.so /usr/lib/ollama/libggml-cpu-armv8.6_*.so \
    /usr/lib/ollama/libggml-cpu-armv9.2_*.so
# the local default OLLAMA_MODEL (backend/src/config.rs), pulled before the binary is copied so pushes where only the
# code changed reuse its layer (ADR 0017)
ARG OLLAMA_MODEL=SpeakLeash/bielik-4.5b-v3.0-instruct:Q8_0
# `ollama serve` makes a new key pair on first start; deleted so the layer holds only the model and keeps its digest
RUN ollama serve & until ollama list >/dev/null 2>&1; do sleep 1; done; ollama pull "$OLLAMA_MODEL" \
    && rm -f /root/.ollama/id_ed25519 /root/.ollama/id_ed25519.pub
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne
ENV WORKER=judge OLLAMA_MODEL=$OLLAMA_MODEL
# the worker is the main process and gets the SIGTERM; it takes jobs only once Ollama has loaded the model. Ollama
# starts its llama.cpp server at trace verbosity whatever OLLAMA_DEBUG says, and passes on its slot and cache lines
# (over 1,000 in one game), so only Ollama's own lines (`time=…`), request lines (`[GIN]`) and per job the slot it took
# and how much of the prompt was cached reach the log (ADR 0027), plus the CPU backend it loaded (ADR 0044). First it
# logs the host's CPU: Fargate's Graviton hosts differ, and prefill is much slower on some of them (ADR 0043)
ENTRYPOINT ["/bin/sh", "-c", "grep -m2 -E '^(Features|CPU part)' /proc/cpuinfo; lscpu | grep -E '^(Vendor ID|Model name)'; ollama serve 2>&1 | grep --line-buffered -E '^(time=|\\[GIN\\])|selected slot|cached n_tokens|load_backend' & exec mnemozyne"]
CMD []

# last, so a plain `docker build .` builds the app
FROM runtime AS app
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne
# Piper runs in its own container, so the server never tries to start it; no STATIC_DIR, so only the API is served
ENV BIND=0.0.0.0:3000 PIPER_PYTHON="" STATIC_DIR=""
EXPOSE 3000
CMD ["mnemozyne"]
