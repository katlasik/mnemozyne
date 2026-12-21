#!/bin/sh
# Hashes the environment password from SSM (BASIC_AUTH_PASSWORD) into BASIC_AUTH_HASH for the Caddyfile,
# then starts Caddy (ADR 0025). Refuses to start without the password, so the app is never left unprotected.
set -eu

if [ -z "${BASIC_AUTH_PASSWORD:-}" ]; then
	echo "BASIC_AUTH_PASSWORD is not set, refusing to start" >&2
	exit 1
fi

BASIC_AUTH_HASH="$(caddy hash-password --plaintext "$BASIC_AUTH_PASSWORD")"
export BASIC_AUTH_HASH
exec caddy run --config /etc/caddy/Caddyfile --adapter caddyfile
