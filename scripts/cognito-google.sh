#!/usr/bin/env bash
# Creates or updates the Google provider in test's Cognito user pool (ADR 0031), from the secret
# mnemozyne/test/google ({"client_id": "…", "client_secret": "…"}). The provider stays outside Terraform so its
# client secret never reaches the state. Safe to run again. See "Login with Google" in README.md.
set -euo pipefail

AWS_REGION=${AWS_REGION:-eu-north-1}
POOL_NAME=${POOL_NAME:-mnemozyne-test}
SECRET_NAME=${SECRET_NAME:-mnemozyne/test/google}
export AWS_REGION AWS_DEFAULT_REGION=$AWS_REGION

pool_id=$(aws cognito-idp list-user-pools --max-results 60 \
  --query "UserPools[?Name=='$POOL_NAME'].Id | [0]" --output text)
if [ -z "$pool_id" ] || [ "$pool_id" = None ]; then
  echo "No user pool named $POOL_NAME; apply infra/envs/test first" >&2
  exit 1
fi

secret=$(aws secretsmanager get-secret-value --secret-id "$SECRET_NAME" --query SecretString --output text)
details=$(jq -c '{client_id, client_secret, authorize_scopes: "openid email profile"}' <<<"$secret")
# Google's verified e-mail and name become the account's; the username is Google's own id
mapping='{"email":"email","email_verified":"email_verified","name":"name","username":"sub"}'

if aws cognito-idp describe-identity-provider --user-pool-id "$pool_id" --provider-name Google >/dev/null 2>&1; then
  aws cognito-idp update-identity-provider --user-pool-id "$pool_id" --provider-name Google \
    --provider-details "$details" --attribute-mapping "$mapping" >/dev/null
  echo "Google provider updated in $POOL_NAME"
else
  aws cognito-idp create-identity-provider --user-pool-id "$pool_id" --provider-name Google --provider-type Google \
    --provider-details "$details" --attribute-mapping "$mapping" >/dev/null
  echo "Google provider created in $POOL_NAME"
fi
echo "Now set google_login = true in infra/envs/test/accounts.tf"
