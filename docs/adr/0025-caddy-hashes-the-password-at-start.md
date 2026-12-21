# 0025. Caddy hashes the environment password when it starts

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0019](0019-password-for-test-and-previews-prod-waits-for-accounts.md) (SSM holds the password and its
  bcrypt hash)

## Context

0019 keeps two SSM parameters per environment: the password, for testers, and its bcrypt hash, which ECS injects
into the Caddy sidecar. `scripts/set-basic-auth.sh` has to produce both with `htpasswd` and keep them in step, and a
rotation has to replace both. Caddy can compute the hash itself (`caddy hash-password`).

## Decision

- SSM holds only the password: `/mnemozyne/<env>/basic-auth-password` (SecureString).
- ECS injects it into the Caddy container as `BASIC_AUTH_PASSWORD`. The container's entrypoint hashes it with
  `caddy hash-password` into `BASIC_AUTH_HASH` and then starts Caddy; the Caddyfile is unchanged. Without the
  password the container refuses to start, as before.
- `scripts/set-basic-auth.sh` stores only the password and no longer needs `htpasswd`.

## Consequences

- One parameter per environment, so the password and the hash cannot disagree; a rotation takes effect on the next
  deploy.
- The Caddy container holds the plain password instead of only its hash. It is not visible in the task definition
  (only the parameter's ARN is), so only someone who can open a shell in the task (ECS Exec) could read it, and they
  can already read the parameter.
- The task execution role reads `basic-auth-password` instead of `basic-auth-hash`.
- Hashing adds a fraction of a second to Caddy's start (est.).
