"""Deletes the reply queues of app tasks that are gone (ADR 0004).

A task deletes its own queue on a clean SIGTERM; one that was killed can't. Every queue is named
<QUEUE_PREFIX><task id>. A queue is deleted when no task of CLUSTER with that id is still running or stopping, and it is
older than MIN_AGE_SECONDS, so a task that has just started is never caught.
"""

import os
import time

import boto3
from botocore.exceptions import ClientError

# Error codes SQS gives for a queue that no longer exists (query and JSON protocols)
GONE = {"AWS.SimpleQueueService.NonExistentQueue", "QueueDoesNotExist"}
# DescribeTasks takes at most this many tasks per call
DESCRIBE_BATCH = 100

sqs = boto3.client("sqs")
ecs = boto3.client("ecs")


def handler(event, context):
    cluster = os.environ["CLUSTER"]
    prefix = os.environ["QUEUE_PREFIX"]
    min_age = int(os.environ["MIN_AGE_SECONDS"])

    alive = live_task_ids(cluster)
    deleted = []
    for url in queue_urls(prefix):
        task = url.rsplit("/", 1)[-1][len(prefix):]
        if task in alive:
            continue
        try:
            created = sqs.get_queue_attributes(QueueUrl=url, AttributeNames=["CreatedTimestamp"])
            if time.time() - int(created["Attributes"]["CreatedTimestamp"]) < min_age:
                continue
            sqs.delete_queue(QueueUrl=url)
            deleted.append(url)
        except ClientError as error:
            if error.response["Error"]["Code"] not in GONE:
                raise
    print(f"deleted {len(deleted)} reply queue(s): {deleted}")
    return {"deleted": deleted}


def queue_urls(prefix):
    for page in sqs.get_paginator("list_queues").paginate(QueueNamePrefix=prefix):
        yield from page.get("QueueUrls", [])


def live_task_ids(cluster):
    """Ids of the cluster's tasks that are running, starting or still shutting down (they delete their own queue)."""
    alive = {task_id(arn) for arn in task_arns(cluster, "RUNNING")}
    # Stopping tasks are listed as desired STOPPED, together with the recently stopped ones
    stopping = list(task_arns(cluster, "STOPPED"))
    for i in range(0, len(stopping), DESCRIBE_BATCH):
        tasks = ecs.describe_tasks(cluster=cluster, tasks=stopping[i:i + DESCRIBE_BATCH])["tasks"]
        alive.update(task_id(task["taskArn"]) for task in tasks if task["lastStatus"] != "STOPPED")
    return alive


def task_arns(cluster, desired_status):
    for page in ecs.get_paginator("list_tasks").paginate(cluster=cluster, desiredStatus=desired_status):
        yield from page["taskArns"]


def task_id(arn):
    return arn.rsplit("/", 1)[-1]
