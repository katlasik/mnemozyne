# Mnemozyne images, one target each, all from the same build of the Rust binary (ADR 0003, ECS on ARM):
#   docker build --target app -t mnemozyne .                          the server, serving the built frontend
#   docker build --target whisper -t mnemozyne-whisper .              Whisper worker, model baked in
#   docker build --target judge --build-arg JUDGE_MODEL=<model> -t mnemozyne-judge .
#                                                                     Ollama + judge worker, model baked in
# Build from the repo root; add --platform linux/arm64 for Fargate (ARM). The app image has no models and no
# questions.jsonl: locally they are mounted at /app/models and /app/questions.jsonl.

ARG OLLAMA_VERSION=0.40.21

FROM node:24-bookworm-slim AS frontend
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang libclang-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY backend/ backend/
# whisper.cpp would otherwise be tuned for the build machine's CPU (-march=native) and could crash on the server's
# with "illegal instruction". The baseline: AVX2 runs on every current x86 EC2 instance; armv8.2-a with dotprod
# and fp16 on every Graviton (2 and newer), which is what Fargate ARM runs on.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    export GGML_NATIVE=OFF \
    && if [ "$TARGETARCH" = arm64 ]; then \
        export GGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16; \
    else \
        export GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON; \
    fi \
    && cargo build --release --locked && cp target/release/mnemozyne /mnemozyne

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne

# The Whisper worker (`mnemozyne worker whisper`): a cold start is only an image pull, no model download (ADR 0012)
FROM runtime AS whisper
ARG WHISPER_MODEL=ggml-large-v3-turbo-q5_0.bin
ADD https://huggingface.co/ggerganov/whisper.cpp/resolve/main/${WHISPER_MODEL} /app/models/${WHISPER_MODEL}
ENV WHISPER_MODEL=/app/models/${WHISPER_MODEL}
CMD ["mnemozyne", "worker", "whisper"]

# The judge worker (`mnemozyne worker judge`) next to Ollama in one container, model baked in (ADR 0008). The
# model has no default: choosing it is its own decision. Ubuntu's glibc is newer than bookworm's, so the binary runs.
FROM ollama/ollama:${OLLAMA_VERSION} AS judge
ARG JUDGE_MODEL
RUN test -n "$JUDGE_MODEL" || { echo "set --build-arg JUDGE_MODEL=<ollama model>" >&2; exit 1; }
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
RUN ollama serve >/dev/null 2>&1 & \
    until ollama list >/dev/null 2>&1; do sleep 1; done \
    && ollama pull "$JUDGE_MODEL"
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne
COPY docker/judge-entrypoint.sh /usr/local/bin/judge-entrypoint.sh
ENV OLLAMA_MODEL=${JUDGE_MODEL} OLLAMA_URL=http://127.0.0.1:11434
ENTRYPOINT ["/usr/local/bin/judge-entrypoint.sh"]

# The server; the last target, so a plain `docker build .` still builds it
FROM runtime AS app
COPY --from=frontend /src/frontend/dist /app/frontend/dist
# Piper runs in its own container, so the server never tries to start it
ENV BIND=0.0.0.0:3000 PIPER_PYTHON=""
EXPOSE 3000
CMD ["mnemozyne"]
