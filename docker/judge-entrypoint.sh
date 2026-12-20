#!/bin/bash
# Starts Ollama, waits until it answers, then runs the judge worker. When either process ends, the container
# ends too, so ECS replaces the task instead of leaving a worker without its model server.
set -euo pipefail

ollama serve &
until ollama list >/dev/null 2>&1; do sleep 1; done
mnemozyne worker judge &
wait -n
exit 1
