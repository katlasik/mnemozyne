variable "name" {
  description = "Environment name (test, prod); prefixes every resource and selects /mnemozyne/<name>/ in SSM"
  type        = string
}

variable "vpc_name" {
  description = "Name tag of an existing VPC to run in (previews share one, ADR 0024); null creates the environment's own VPC"
  type        = string
  default     = null
}

variable "basic_auth" {
  description = "Put the Caddy password sidecar in front of the app (ADR 0019); needs /mnemozyne/<name>/basic-auth-password in SSM"
  type        = bool
}

variable "image_tag" {
  description = "Image tag Terraform writes into the task definitions. The deploy workflow registers new revisions with the commit's images, so this only matters before the first deploy."
  type        = string
  default     = "initial"
}

variable "app_cpu" {
  description = "CPU units of the app task (app, Piper, Postgres and Caddy together)"
  type        = number
  default     = 1024
}

variable "app_memory" {
  description = "Memory (MiB) of the app task"
  type        = number
  default     = 3072
}

variable "whisper_cpu" {
  description = "CPU units of a Whisper worker; 4 vCPU per ADR 0012, measure and downsize to 2048 if fast enough"
  type        = number
  default     = 4096
}

variable "whisper_memory" {
  type    = number
  default = 8192
}

variable "judge_cpu" {
  description = "CPU units of a judge worker (Ollama with the judge model)"
  type        = number
  default     = 4096
}

variable "judge_memory" {
  type    = number
  default = 8192
}

variable "max_workers" {
  description = "Most tasks each worker service scales out to"
  type        = number
  default     = 2
}

variable "judge_model" {
  description = "Ollama model baked into the judge image; the app sends it as OLLAMA_MODEL so the text cache key changes with the model. null keeps the app's default."
  type        = string
  default     = null
}
