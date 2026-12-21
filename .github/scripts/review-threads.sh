#!/usr/bin/env bash
# The bot's only access to GitHub's GraphQL API (mnemozyne-bot.yml allows this script, not `gh api graphql`):
#   review-threads.sh list <pr>            unresolved review threads: id, first author, path:line, start of the comment
#   review-threads.sh resolve <thread-id>  resolves a thread of this repository that BOT_USER opened
# Anything else, such as approving or merging, stays out of reach.
set -euo pipefail

repo=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is not set}
usage() { echo "usage: $0 list <pr> | resolve <thread-id>" >&2; exit 2; }

case "${1:-}" in
  list)
    pr=${2:-}
    [[ $pr =~ ^[0-9]+$ ]] || usage
    gh api graphql -f owner="${repo%%/*}" -f name="${repo#*/}" -F pr="$pr" -f query='
      query($owner: String!, $name: String!, $pr: Int!) {
        repository(owner: $owner, name: $name) {
          pullRequest(number: $pr) {
            reviewThreads(first: 100) {
              nodes { id isResolved path line comments(first: 1) { nodes { author { login } body } } }
            }
          }
        }
      }' --jq '.data.repository.pullRequest.reviewThreads.nodes[] | select(.isResolved | not)
        | [.id, .comments.nodes[0].author.login, "\(.path):\(.line // "-")",
           (.comments.nodes[0].body | gsub("\\s+"; " ") | .[0:100])] | @tsv'
    ;;
  resolve)
    id=${2:-}
    [[ $id =~ ^PRRT_[A-Za-z0-9_-]+$ ]] || usage
    bot=${BOT_USER:?BOT_USER is not set}
    read -r thread_repo author < <(gh api graphql -f id="$id" -f query='
      query($id: ID!) {
        node(id: $id) {
          ... on PullRequestReviewThread {
            repository { nameWithOwner }
            comments(first: 1) { nodes { author { login } } }
          }
        }
      }' --jq '.data.node | "\(.repository.nameWithOwner // "-") \(.comments.nodes[0].author.login // "-")"')
    [ "$thread_repo" = "$repo" ] || { echo "$id is not a review thread of $repo" >&2; exit 1; }
    [ "$author" = "$bot" ] || { echo "$id was opened by $author, not $bot: leave it open" >&2; exit 1; }
    gh api graphql -f id="$id" -f query='
      mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { thread { id isResolved } } }' \
      --jq '.data.resolveReviewThread.thread | "\(.id) resolved: \(.isResolved)"'
    ;;
  *) usage ;;
esac
