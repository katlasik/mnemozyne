# 0004. Send Whisper and judge requests over SQS, with the audio inline and a reply queue per app task

- Status: Accepted
- Date: 2026-12-19, compressed and updated 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Whisper and the judge run as services that scale to zero ([0003](0003-ecs-fargate-in-eu-north-1.md)), so something
has to start them. ECS autoscaling can't start the first task on CPU or traffic metrics, because at zero tasks there
is nothing to measure. Having the app call the ECS API to start and stop services would mean wake-up code, idle
timers, races and ECS permissions in the app.

A transcription job needs the recorded answer: at most 15 s of 16 kHz mono audio. SQS messages can be up to 1 MiB.

Each reply has to reach the app task that sent the job. With one reply queue shared by all app tasks, every task
reads and removes replies meant for the others, so the app could never run more than one task.

## Options

For the replies (the jobs themselves go on shared job queues either way):

1. **One shared reply queue**, other tasks' replies made visible again at once: no new resources, but every task
   receives every reply, and replies may go round before reaching the right task.
2. **Virtual queues** (AWS's Temporary Queue Client): requests share one host queue inside a process, which the app
   does anyway with job ids. Across processes each one still needs its own host queue, and the library is Java only.
3. **SNS fan-out** with filter policies: still needs a queue per task to deliver to, plus a topic, a subscription per
   task and queue policies, and subscriptions left behind by dead queues.
4. **Replies in DynamoDB**, polled by the app: no queues to manage, but polling adds latency to every answer.
5. **A reply queue per app task**, named in every job. Recommended.

## Decision

- The app sends each transcription and judging request as a job on an SQS queue (`whisper-jobs`, `judge-jobs`), with
  a job id.
- **Scaling** is done by CloudWatch alarms, not by the app: jobs waiting in a queue add tasks (0 → N); no job sent
  for 15 minutes takes the service back to 0.
- When a game opens, the app sends a **warm-up job**, so a cold worker starts while the player reads the first
  question.
- Long polling (20 s waits) everywhere; the visibility timeout is longer than the slowest job; a job that fails 3
  times goes to a dead-letter queue; the app gives up after a timeout and tells the player.
- **Audio travels inline** in the job, as 16-bit PCM in base64: at most about 640 KB for 15 s, within the SQS limit.

**Replies: a queue per app task** (option 5).

- **On start**, each app task creates its own reply queue, `mnemozyne-<env>-replies-<task id>` (the task id comes
  from the ECS task metadata), with 5 minutes of message retention, 20 s long polling and SQS-managed encryption,
  tagged with the environment. It reports healthy only once the queue exists, so it gets no requests before it can
  receive replies.
- **Every job carries the URL of its reply queue**, and the worker sends the reply there with the same job id. Workers
  send only to queues with the environment's prefix; a reply to a queue that no longer exists is dropped and the job
  counts as done.
- **On a clean shutdown** (`SIGTERM` from ECS on a deploy, scale-in or stop; 30 s to finish), the app stops taking
  requests, waits for the replies still in flight and deletes its queue.
- **Leftovers** from tasks that were killed (out of memory, crash) are deleted by a **scheduled Lambda**, every
  15 minutes (EventBridge Scheduler). It lists the environment's reply queues, compares their task ids with the tasks
  in the environment's cluster, and deletes the queues whose task is gone and that are older than 5 minutes, so a
  task that has just started is never caught. Deleting a queue that is already gone counts as success.
- **Permissions**: the app task role may create, read, tag and delete queues and messages under its environment's
  reply prefix; worker roles may only send to that prefix; the Lambda may list and delete those queues and list the
  cluster's tasks.
- On one machine none of this applies: requests and replies stay in the process.

## Consequences

- No wake-up code or ECS permissions in the app; jobs wait safely in the queue while a task starts.
- About 0.1 s of queue overhead per answer (est.), small next to seconds of inference on a CPU.
- No S3 bucket for audio. Recordings longer than about 20 s would not fit; they would need the audio in S3 and only
  its key in the job, in a new ADR.
- The app service can run more than one task. Whether test does is a separate choice; it runs one for now
  ([0009](0009-test-environment.md)).
- One more component, the cleanup Lambda, with its schedule and role. A queue left by a killed task lasts up to
  about 20 minutes; it costs nothing meanwhile, since SQS charges per request and nothing polls it.
- Cost stays near zero: each task's long polling makes about 130,000 requests a month, within SQS's free million,
  and the Lambda runs about 3,000 times a month, within Lambda's free tier.
- The reply queues are created at run time, so Terraform doesn't know them; removing an environment needs the
  cleanup run once after its tasks are gone.
