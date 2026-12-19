# The Mnemozyne server image: the Rust server with Whisper on the CPU, serving the built frontend.
# Models and questions.jsonl are not baked in: they are mounted at /app/models and /app/questions.jsonl.
# Build from the repo root: docker build -t mnemozyne .

FROM node:24-bookworm-slim AS frontend
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang libclang-dev && rm -rf /var/lib/apt/lists/*
# whisper.cpp would otherwise be tuned for the build machine's CPU (-march=native) and could crash on the server's
# with "illegal instruction"; AVX2 runs on every current x86 EC2 instance
ENV GGML_NATIVE=OFF GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY backend/ backend/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --release --locked && cp target/release/mnemozyne /mnemozyne

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=backend /mnemozyne /usr/local/bin/mnemozyne
COPY --from=frontend /src/frontend/dist /app/frontend/dist
# Piper runs in its own container, so the server never tries to start it
ENV BIND=0.0.0.0:3000 PIPER_PYTHON=""
EXPOSE 3000
CMD ["mnemozyne"]
