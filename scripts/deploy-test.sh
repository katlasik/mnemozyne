#!/usr/bin/env bash
# Deploys one commit's images to the test environment: registers a new revision of each task definition (the newest
# one, usually Terraform's) with the images swapped for that commit's, points the services at them and waits until
# the new app task runs. The new task starts with a fresh database (ADR 0017, 0023). Used with the github-test role
# by .github/workflows/build.yml after each build on main and by .github/workflows/test-env.yml to redeploy by hand.
# Usage: scripts/deploy-test.sh [commit sha]   (empty = the newest image built on main)
set -euo pipefail

CLUSTER=${CLUSTER:-mnemozyne-test}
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

updated=
for task in app whisper judge; do
  current=$(aws ecs describe-task-definition --task-definition "mnemozyne-test-$task" --query taskDefinition)
  # An image may not have been built for this commit (the judge is skipped until JUDGE_MODEL is set); then the
  # service keeps its current images instead of pointing at a tag its tasks couldn't pull.
  missing=
  for repo in $(jq -r --arg reg "$registry/" '.containerDefinitions[].image | select(startswith($reg)) | ltrimstr($reg) | split(":")[0]' <<<"$current"); do
    aws ecr describe-images --repository-name "$repo" --image-ids imageTag="$sha" >/dev/null 2>&1 || missing="$missing $repo"
  done
  if [ -n "$missing" ]; then
    echo "$task: no image for $sha in$missing, keeping its current images" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
    continue
  fi
  # Images from this project's repositories get the new tag; others (Postgres, aws-cli) stay as they are.
  # The read-only fields describe-task-definition adds are dropped, since register-task-definition rejects them.
  new=$(jq --arg reg "$registry/mnemozyne/" --arg sha "$sha" '
    .containerDefinitions |= map(if (.image | startswith($reg)) then .image = ((.image | split(":")[0]) + ":" + $sha) else . end)
    | del(.taskDefinitionArn, .revision, .status, .requiresAttributes, .compatibilities, .registeredAt, .registeredBy, .deregisteredAt)
  ' <<<"$current")
  arn=$(aws ecs register-task-definition --cli-input-json "$new" --query taskDefinition.taskDefinitionArn --output text)
  echo "$task: $arn"

  # Terraform keeps the app at 1 task and autoscaling owns the workers' count, so only the task definition changes.
  aws ecs update-service --cluster "$CLUSTER" --service "test-$task" --task-definition "$arn" >/dev/null
  updated="$updated $task"
done

echo "Waiting for the app to run"
aws ecs wait services-stable --cluster "$CLUSTER" --services test-app

url=$(aws apigatewayv2 get-apis --query "Items[?Name=='$CLUSTER'].ApiEndpoint | [0]" --output text)
echo "Test runs at $url; updated to $sha:${updated:- nothing}." | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
