#!/usr/bin/env bash
# One-time AWS bootstrap: GitHub OIDC provider, Terraform state bucket and the two Terraform roles.
# Safe to run again: anything that already exists is skipped. See "AWS setup" in README.md.
set -euo pipefail

AWS_REGION=${AWS_REGION:-eu-north-1}
REPO=${REPO:-katlasik/mnemozyne}
# Start of the OIDC token's sub claim. The repository uses GitHub's immutable subject (owner and repository ids
# after the names), so it is not "repo:$REPO". Check it with: gh api repos/$REPO/actions/oidc/customization/sub
SUB_PREFIX=${SUB_PREFIX:-repo:katlasik@20473972/mnemozyne@1497636811}
ACCOUNT_ID=$(aws sts get-caller-identity --query Account --output text)
STATE_BUCKET=${STATE_BUCKET:-mnemozyne-tfstate}
OIDC_HOST=token.actions.githubusercontent.com
OIDC_ARN=arn:aws:iam::$ACCOUNT_ID:oidc-provider/$OIDC_HOST

export AWS_REGION AWS_DEFAULT_REGION=$AWS_REGION
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "Account $ACCOUNT_ID, region $AWS_REGION, repo $REPO, OIDC subject $SUB_PREFIX, state bucket $STATE_BUCKET"

# GitHub OIDC provider (AWS no longer needs a thumbprint for it)
if aws iam get-open-id-connect-provider --open-id-connect-provider-arn "$OIDC_ARN" >/dev/null 2>&1; then
  echo "OIDC provider exists, skipping"
else
  aws iam create-open-id-connect-provider --url "https://$OIDC_HOST" --client-id-list sts.amazonaws.com >/dev/null
  echo "OIDC provider created"
fi

# State bucket: versioned, encrypted, private (native S3 locking needs no DynamoDB table)
if aws s3api head-bucket --bucket "$STATE_BUCKET" >/dev/null 2>&1; then
  echo "State bucket exists, skipping creation"
else
  aws s3api create-bucket --bucket "$STATE_BUCKET" --region "$AWS_REGION" \
    --create-bucket-configuration LocationConstraint="$AWS_REGION" >/dev/null
  echo "State bucket created"
fi
aws s3api put-bucket-versioning --bucket "$STATE_BUCKET" --versioning-configuration Status=Enabled
aws s3api put-bucket-encryption --bucket "$STATE_BUCKET" --server-side-encryption-configuration \
  '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}'
aws s3api put-public-access-block --bucket "$STATE_BUCKET" --public-access-block-configuration \
  BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true

# create_role <name> <trust policy file>: creates the role, or updates its trust policy if it exists
create_role() {
  if aws iam get-role --role-name "$1" >/dev/null 2>&1; then
    aws iam update-assume-role-policy --role-name "$1" --policy-document "file://$2"
    echo "Role $1 exists, trust policy updated"
  else
    aws iam create-role --role-name "$1" --assume-role-policy-document "file://$2" >/dev/null
    echo "Role $1 created"
  fi
}

# terraform-plan: pull request runs and the weekly drift check on main (ADR 0015); read-only (but it can read the
# state), only this repository's pull_request and main tokens. It may decrypt only through Lambda, so it sees Lambda
# environment variables (not secrets; they are in the state anyway) and plans them like the apply role does. The
# only SSM parameter it may read is test's distribution id (infra/envs/test/frontend.tf), so plans can refresh it.
cat > "$work/plan-trust.json" <<JSON
{"Version":"2012-10-17","Statement":[{"Effect":"Allow",
 "Principal":{"Federated":"$OIDC_ARN"},
 "Action":"sts:AssumeRoleWithWebIdentity",
 "Condition":{"StringEquals":{
   "$OIDC_HOST:aud":"sts.amazonaws.com",
   "$OIDC_HOST:sub":["$SUB_PREFIX:pull_request","$SUB_PREFIX:ref:refs/heads/main"]}}}]}
JSON
cat > "$work/plan-policy.json" <<JSON
{"Version":"2012-10-17","Statement":[
 {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::$STATE_BUCKET/*"},
 {"Effect":"Allow","Action":["s3:PutObject","s3:DeleteObject"],
  "Resource":"arn:aws:s3:::$STATE_BUCKET/*.tflock"},
 {"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::$STATE_BUCKET"},
 {"Effect":"Allow","Action":"kms:Decrypt","Resource":"*",
  "Condition":{"StringEquals":{"kms:ViaService":"lambda.$AWS_REGION.amazonaws.com"}}},
 {"Effect":"Deny","Action":["ssm:GetParameter","ssm:GetParameters","ssm:GetParametersByPath","ssm:GetParameterHistory","secretsmanager:GetSecretValue","secretsmanager:BatchGetSecretValue"],
  "NotResource":"arn:aws:ssm:$AWS_REGION:$ACCOUNT_ID:parameter/mnemozyne-test/distribution-id"},
 {"Effect":"Deny","Action":"kms:Decrypt","Resource":"*",
  "Condition":{"StringNotEquals":{"kms:ViaService":"lambda.$AWS_REGION.amazonaws.com"}}}]}
JSON
create_role terraform-plan "$work/plan-trust.json"
aws iam attach-role-policy --role-name terraform-plan --policy-arn arn:aws:iam::aws:policy/ReadOnlyAccess
aws iam put-role-policy --role-name terraform-plan --policy-name state-and-no-secrets \
  --policy-document "file://$work/plan-policy.json"

# terraform-apply: only runs on main
cat > "$work/apply-trust.json" <<JSON
{"Version":"2012-10-17","Statement":[{"Effect":"Allow",
 "Principal":{"Federated":"$OIDC_ARN"},
 "Action":"sts:AssumeRoleWithWebIdentity",
 "Condition":{
   "StringEquals":{"$OIDC_HOST:aud":"sts.amazonaws.com"},
   "StringLike":{"$OIDC_HOST:sub":[
     "$SUB_PREFIX:ref:refs/heads/main"]}}}]}
JSON
create_role terraform-apply "$work/apply-trust.json"
aws iam attach-role-policy --role-name terraform-apply --policy-arn arn:aws:iam::aws:policy/AdministratorAccess

echo
echo "Values for the GitHub variables (README step 3):"
echo "AWS_REGION=$AWS_REGION"
echo "AWS_ACCOUNT_ID=$ACCOUNT_ID"
echo "TF_STATE_BUCKET=$STATE_BUCKET"
echo "AWS_ROLE_TERRAFORM_PLAN=$(aws iam get-role --role-name terraform-plan --query Role.Arn --output text)"
echo "AWS_ROLE_TERRAFORM_APPLY=$(aws iam get-role --role-name terraform-apply --query Role.Arn --output text)"
