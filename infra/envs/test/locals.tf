locals {
  env = "test"
  # Start of every name in this environment; the app's reply queues add -replies-<task id> (ADR 0004)
  prefix = "mnemozyne-${local.env}"
}
