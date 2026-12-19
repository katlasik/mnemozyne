# Piper text-to-speech over HTTP (what the server's PIPER_URL points at), with the Polish voice baked in.
# Build from the repo root: docker build -t mnemozyne-piper piper
FROM python:3.12-slim
ARG VOICE=pl_PL-mc_speech-medium
RUN pip install --no-cache-dir "piper-tts[http]" \
    && python -m piper.download_voices --data-dir /voices "$VOICE"
ENV VOICE=$VOICE
EXPOSE 5005
CMD ["sh", "-c", "exec python -m piper.http_server --data-dir /voices -m \"$VOICE\" --host 0.0.0.0 --port 5005"]
