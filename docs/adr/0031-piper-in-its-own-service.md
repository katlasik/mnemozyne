# 0031. Piper runs as its own always-on service, reached over Cloud Map

- Status: Accepted
- Date: 2026-12-27
- Discussion: https://github.com/katlasik/mnemozyne/issues/95
- Refines: [0009](0009-test-environment.md)

## Context

On test, Piper was the second container of the app task: it shared the task's 1 vCPU / 2 GB with the API and the app
reached it on `localhost:5005`. Text to speech and the API are separate concerns, with different loads: a long line
keeps Piper busy on the CPU the API needs, and neither can be sized or restarted on its own.

The call is synchronous: `/api/tts` posts the line to Piper's `/synthesize` and passes the WAV straight back to the
browser while the player waits, and the audio isn't cached. So Piper has to stay quick to reach. A worker behind SQS,
like Whisper and the judge, would add queue latency to every spoken line, and a WAV can exceed an SQS message.

## Decision

- **We run Piper as its own ECS service, `piper`**: the same `piper` image, one Fargate Spot task (ARM) of 1 vCPU /
  2 GB, always on, with no scaling (there is no queue to scale on). The size is a first guess, to be adjusted from
  the synthesis times in the logs.
- **The app reaches it over HTTP at the address Cloud Map holds for it**, `piper.<namespace>:5005`, set as
  `PIPER_URL` in the app task. Its security group lets in only the app task, on port 5005.
- **The app task holds only the API.** Its size stays as it is until we have numbers.
- **The deploy updates `piper` like the other services.** No code change: `PIPER_URL` was already a setting, and on
  one machine nothing changes.

## Consequences

- The API and text to speech no longer share CPU and memory, and each can be sized, restarted and read in the logs
  on its own (Piper gets its own log group).
- Each spoken line takes one network hop inside the VPC instead of `localhost`, about a millisecond.
- Test costs a bit more: one more always-on task of 1 vCPU / 2 GB on Fargate Spot plus its public IPv4 address,
  about $10–15 a month (est.).
- The app can start before Piper does, or keep running while Piper's task is replaced; lines are then not spoken
  (`/api/tts` answers 503), as when Piper isn't running on one machine.
