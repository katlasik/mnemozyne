# Answer and job times, from the metrics the app and the workers write into their log lines in CloudWatch's embedded
# metric format (ADR 0027). The metric names are the log fields; the namespace is the one in backend/src/logging.rs.
locals {
  metrics_namespace = "Mnemozyne"
  answer_results    = ["ok", "wrong", "deadline", "error"]
  dashboard_period  = 300
  region            = data.aws_region.current.region

  # p50 and p95 of one metric, as two lines of a graph
  percentiles = { for name in ["transcribe", "verdict"] : name => [
    for stat in ["p50", "p95"] : [local.metrics_namespace, name, { stat = stat, label = "${name} ${stat}" }]
  ] }
}

resource "aws_cloudwatch_dashboard" "answers" {
  dashboard_name = local.prefix
  dashboard_body = jsonencode({
    widgets = [
      {
        type   = "metric"
        x      = 0
        y      = 0
        width  = 12
        height = 6
        properties = {
          title   = "Verdict time per answer (s)"
          region  = local.region
          period  = local.dashboard_period
          view    = "timeSeries"
          metrics = local.percentiles["verdict"]
        }
      },
      {
        type   = "metric"
        x      = 12
        y      = 0
        width  = 12
        height = 6
        properties = {
          title   = "Transcription time per answer, queue wait included (s)"
          region  = local.region
          period  = local.dashboard_period
          view    = "timeSeries"
          metrics = local.percentiles["transcribe"]
        }
      },
      {
        type   = "metric"
        x      = 0
        y      = 6
        width  = 12
        height = 6
        properties = {
          title  = "Answers by result"
          region = local.region
          period = local.dashboard_period
          view   = "timeSeries"
          stat   = "SampleCount"
          # the sample count of `total` per result is the number of answers with that result
          metrics = [for result in local.answer_results :
            [local.metrics_namespace, "total", "result", result, { label = result }]
          ]
        }
      },
      {
        type   = "metric"
        x      = 12
        y      = 6
        width  = 12
        height = 6
        properties = {
          title  = "Job queue wait, p95 (s)"
          region = local.region
          period = local.dashboard_period
          view   = "timeSeries"
          stat   = "p95"
          metrics = [for worker in local.workers :
            [local.metrics_namespace, "queued", "worker", worker, { label = worker }]
          ]
        }
      },
      {
        type   = "metric"
        x      = 0
        y      = 12
        width  = 12
        height = 6
        properties = {
          title  = "Job run time, p95 (s)"
          region = local.region
          period = local.dashboard_period
          view   = "timeSeries"
          stat   = "p95"
          metrics = [for worker in local.workers :
            [local.metrics_namespace, "ran", "worker", worker, { label = worker }]
          ]
        }
      },
      {
        type   = "metric"
        x      = 12
        y      = 12
        width  = 12
        height = 6
        properties = {
          title  = "Answer total time, p95 (s)"
          region = local.region
          period = local.dashboard_period
          view   = "timeSeries"
          stat   = "p95"
          metrics = [for result in local.answer_results :
            [local.metrics_namespace, "total", "result", result, { label = result }]
          ]
        }
      },
    ]
  })
}
