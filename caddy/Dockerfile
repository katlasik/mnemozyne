# Caddy sidecar for test and preview app tasks: asks for the environment's password, then proxies to the app.
# Needs BASIC_AUTH_HASH (bcrypt); refuses to start without it. Build from the repo root: docker build -t mnemozyne-caddy caddy
FROM caddy:2-alpine
COPY Caddyfile /etc/caddy/Caddyfile
EXPOSE 8080
