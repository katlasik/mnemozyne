#!/usr/bin/env bash
# Brings the test environment up to date on the EC2 instance: run as root from /opt/mnemozyne, which holds a copy
# of deploy/ (synced from S3). Usage: deploy.sh [image tag]; without one it redeploys the last tag (or "latest").
# Settings come from /etc/mnemozyne.env (written at instance launch) and SSM Parameter Store /mnemozyne/<env>/.
set -euo pipefail
cd "$(dirname "$0")"
source /etc/mnemozyne.env   # ENV_NAME, AWS_REGION, BUCKET, ECR_REGISTRY
export AWS_DEFAULT_REGION=$AWS_REGION

WHISPER_URL=https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin
WHISPER_FILE=data/models/ggml-large-v3-turbo-q5_0.bin

tag=${1:-$(cat .tag 2>/dev/null || echo latest)}

param() {
  aws ssm get-parameter --name "/mnemozyne/$ENV_NAME/$1" --with-decryption --query Parameter.Value --output text
}

# each read is its own statement so `set -e` stops the deploy if one fails (it would not inside a heredoc)
require() {
  local value
  value=$(param "$1")
  if [ -z "$value" ]; then
    echo "SSM parameter /mnemozyne/$ENV_NAME/$1 is empty" >&2
    exit 1
  fi
  printf '%s' "$value"
}

if ! llm_key=$(param llm_api_key 2> /dev/null); then
  echo "SSM parameter /mnemozyne/$ENV_NAME/llm_api_key is missing — create it with the Groq API key (see README)" >&2
  exit 1
fi

mkdir -p data/models data/inbox
if [ ! -s "$WHISPER_FILE" ]; then
  echo "downloading the Whisper model"
  # separate statements: `set -e` ignores a failure on the left of `&&`
  curl -fL --retry 3 -o "$WHISPER_FILE.part" "$WHISPER_URL"
  mv "$WHISPER_FILE.part" "$WHISPER_FILE"
fi
if ! aws s3 cp --only-show-errors "s3://$BUCKET/questions.jsonl" data/questions.jsonl; then
  echo "s3://$BUCKET/questions.jsonl not found — upload it to seed the questions (see README)" >&2
  touch data/questions.jsonl
fi

aws ecr get-login-password | docker login --username AWS --password-stdin "$ECR_REGISTRY" > /dev/null
docker pull -q caddy:2 > /dev/null
site_address=$(require site_address)
basic_auth_user=$(require basic_auth_user)
basic_auth_password=$(require basic_auth_password)
postgres_password=$(require postgres_password)
db_host=$(require db_host)
llm_url=$(require llm_api_url)
llm_model=$(require llm_api_model)
llm_reasoning_effort=$(require llm_api_reasoning_effort)
auth_hash=$(docker run --rm caddy:2 caddy hash-password --plaintext "$basic_auth_password")

# single quotes: compose would otherwise expand the $ signs in the bcrypt hash
umask 077
cat > .env <<ENV
APP_IMAGE='$ECR_REGISTRY/mnemozyne-app:$tag'
PIPER_IMAGE='$ECR_REGISTRY/mnemozyne-piper:$tag'
SITE_ADDRESS='$site_address'
BASIC_AUTH_USER='$basic_auth_user'
BASIC_AUTH_HASH='$auth_hash'
DATABASE_URL='postgres://mnemozyne:$postgres_password@$db_host:5432/mnemozyne?sslmode=require'
LLM_API_URL='$llm_url'
LLM_API_MODEL='$llm_model'
LLM_API_REASONING_EFFORT='$llm_reasoning_effort'
LLM_API_KEY='$llm_key'
ENV

docker compose pull -q
docker compose up -d --remove-orphans
echo "$tag" > .tag
docker image prune -f > /dev/null
echo "deployed $tag — https://$site_address"
