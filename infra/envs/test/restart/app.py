"""Restarts the app service after the database password has rotated (ADR 0033).

ECS gives the app task the password only when the task starts, so a running task keeps the old one. A new
deployment starts a task that reads the current password; ECS stops the old task once the new one runs.
"""

import os

import boto3

ecs = boto3.client("ecs")


def handler(event, context):
    cluster = os.environ["CLUSTER"]
    service = os.environ["SERVICE"]
    ecs.update_service(cluster=cluster, service=service, forceNewDeployment=True)
    print(f"forced a new deployment of {service} in {cluster}")
