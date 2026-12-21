#!/usr/bin/env bash
# Sets the basic-auth password for one environment in SSM Parameter Store; the Caddy sidecar hashes it at start (ADR 0025).
# Usage: scripts/set-basic-auth.sh <test|preview|prod> [--rotate]
# Skips an environment that already has a password unless --rotate is given. Prints the password once.
# Needs the AWS CLI and openssl. See "AWS setup" in README.md.
set -euo pipefail

usage() { echo "Usage: $0 <test|preview|prod> [--rotate]" >&2; exit 2; }

[ $# -ge 1 ] && [ $# -le 2 ] || usage
env=$1
rotate=${2:-}
case "$env" in test | preview | prod) ;; *) usage ;; esac
case "$rotate" in "" | --rotate) ;; *) usage ;; esac

AWS_REGION=${AWS_REGION:-eu-north-1}
export AWS_REGION AWS_DEFAULT_REGION=$AWS_REGION
password_name=/mnemozyne/$env/basic-auth-password

for tool in aws openssl; do
  command -v "$tool" >/dev/null || { echo "$tool is required but not installed" >&2; exit 1; }
done

if [ -z "$rotate" ] && aws ssm get-parameter --name "$password_name" >/dev/null 2>&1; then
  echo "$password_name already exists, skipping (use --rotate to replace it)"
  exit 0
fi

password=$(openssl rand -base64 24 | tr -d '/+=\n')

aws ssm put-parameter --type SecureString --overwrite --name "$password_name" --value "$password" >/dev/null

echo "Stored $password_name"
echo "Password for $env (shown only now): $password"
