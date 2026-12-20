#!/usr/bin/env bash
# Deploys one commit's images to the test environment: registers a new revision of each task definition (the newest
# one, usually Terraform's) with the images swapped for that commit's, points the services at them, scales the app
# to 1 and waits until it runs. Used by .github/workflows/test-env.yml with the github-test role.
# Usage: scripts/deploy-test.sh [commit sha]   (empty = the newest image built on main)
set -euo pipefail

CLUSTER=${CLUSTER:-mnemozyne}
sha=${1:-}

if [ -z "$sha" ]; then
  # Main-branch images are tagged with the full sha; previews with pr-<n>-<sha>
  sha=$(aws ecr describe-images --repository-name mnemozyne/app --filter tagStatus=TAGGED \
    --query 'reverse(sort_by(imageDetails, &imagePushedAt))[].imageTags[]' --output text \
    | tr '\t' '\n' | grep -v '^pr-' | head -n 1)
  [ -n "$sha" ] || { echo "no image in mnemozyne/app yet: run the Build images workflow first" >&2; exit 1; }
fi
echo "Deploying $sha"

registry=$(aws ecr describe-images --repository-name mnemozyne/app --image-ids imageTag="$sha" \
  --query 'imageDetails[0].registryId' --output text).dkr.ecr.${AWS_REGION}.amazonaws.com

for task in app whisper judge; do
  current=$(aws ecs describe-task-definition --task-definition "mnemozyne-test-$task" --query taskDefinition)
  # Images from this project's repositories get the new tag; others (Postgres, aws-cli) stay as they are.
  # The read-only fields describe-task-definition adds are dropped, since register-task-definition rejects them.
  new=$(jq --arg reg "$registry/mnemozyne/" --arg sha "$sha" '
    .containerDefinitions |= map(if (.image | startswith($reg)) then .image = ((.image | split(":")[0]) + ":" + $sha) else . end)
    | del(.taskDefinitionArn, .revision, .status, .requiresAttributes, .compatibilities, .registeredAt, .registeredBy, .deregisteredAt)
  ' <<<"$current")
  arn=$(aws ecs register-task-definition --cli-input-json "$new" --query taskDefinition.taskDefinitionArn --output text)
  echo "$task: $arn"

  if [ "$task" = app ]; then
    aws ecs update-service --cluster "$CLUSTER" --service test-app --task-definition "$arn" --desired-count 1 >/dev/null
  else
    # Autoscaling owns the workers' count
    aws ecs update-service --cluster "$CLUSTER" --service "test-$task" --task-definition "$arn" >/dev/null
  fi
done

echo "Waiting for the app to run"
aws ecs wait services-stable --cluster "$CLUSTER" --services test-app
