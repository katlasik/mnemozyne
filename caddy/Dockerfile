# Caddy sidecar for test and preview app tasks: asks for the environment's password, then proxies to the app.
# Needs BASIC_AUTH_PASSWORD; entrypoint.sh hashes it at start and refuses to start without it (ADR 0025).
# Build from the repo root: docker build -t mnemozyne-caddy caddy
FROM caddy:2-alpine
COPY Caddyfile /etc/caddy/Caddyfile
COPY --chmod=755 entrypoint.sh /usr/local/bin/entrypoint.sh
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
