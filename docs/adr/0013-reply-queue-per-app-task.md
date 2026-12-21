# 0013. A reply queue per app task

- Status: Accepted
- Date: 2026-12-21
- Discussion: https://github.com/katlasik/mnemozyne/issues/1
- Amends: [0004](0004-whisper-and-judge-requests-over-sqs.md) (one shared `replies` queue)

## Context

Workers send their replies to one `replies` queue per environment ([0004](0004-whisper-and-judge-requests-over-sqs.md)),
and the app matches each reply to the waiting request by job id. Every app task reads that queue and removes what it
reads, including replies meant for another task, so with more than one app task about half the answers would time
out. The app can't scale beyond one task until each task gets its own replies.

## Options

1. **Shared queue, other tasks' replies left alone**: a task makes a reply that isn't its own visible again at once.
   No new resources, but every task receives every reply, and replies may go round before reaching the right task.
2. **Virtual queues** (AWS's Temporary Queue Client): requests share one host queue inside a process, which the app
   already does with job ids. Across processes, each one still needs its own host queue, and the library is Java
   only.
3. **SNS fan-out** with filter policies: still needs a queue per task to deliver to, plus a topic, a subscription
   per task and queue policies, and subscriptions left behind by dead queues.
4. **Replies in DynamoDB**, polled by the app: no queues to manage, but polling adds latency to every answer.
5. **A reply queue per app task**, named in every job. Recommended.

## Decision

- **On start**, each app task creates its own reply queue, `mnemozyne-<env>-replies-<task id>` (the task id comes
  from the ECS task metadata), with 5 minutes of message retention, 20 s long polling and SQS-managed encryption,
  tagged with the environment. It reports healthy only once the queue exists, so it gets no requests before it can
  receive replies.
- **Every job carries the URL of its reply queue**, and the worker sends the reply there. Workers send only to queues
  with the environment's prefix; a reply to a queue that no longer exists is dropped and the job counts as done.
- **On a clean shutdown** (`SIGTERM` from ECS on a deploy, scale-in or stop; 30 s to finish), the app stops taking
  requests, waits for the replies still in flight and deletes its queue.
- **Leftovers** from tasks that were killed (out of memory, crash) are deleted by a **scheduled Lambda**, every
  15 minutes (EventBridge Scheduler). It lists the environment's reply queues, compares their task ids with the tasks
  in the environment's cluster, and deletes the queues whose task is gone and that are older than 5 minutes, so a
  task that has just started is never caught. Deleting a queue that is already gone counts as success.
- **Permissions**: the app task role may create, read, tag and delete queues and messages under its environment's
  reply prefix; worker roles may only send to that prefix; the Lambda may list and delete those queues and list the
  cluster's tasks.
- The shared `replies` queue goes away. On one machine nothing changes: requests and replies already stay in the
  process.

## Consequences

- The app service can run more than one task. Whether test does is a separate choice; it runs one for now
  ([0009](0009-test-environment.md)).
- One more component, the cleanup Lambda, with its schedule and role. A queue left by a killed task lasts up to
  about 20 minutes; it costs nothing meanwhile, since SQS charges per request and nothing polls it.
- Cost stays near zero: each task's long polling makes about 130,000 requests a month, within SQS's free million,
  and the Lambda runs about 3,000 times a month, within Lambda's free tier.
- The reply queues are created at run time, so Terraform doesn't know them; removing an environment needs the
  cleanup run once after its tasks are gone.
