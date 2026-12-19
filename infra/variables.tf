variable "region" {
  description = "AWS region"
  type        = string
  default     = "eu-central-1"
}

variable "env" {
  description = "Environment name, used in resource names and SSM paths (/mnemozyne/<env>/...)"
  type        = string
  default     = "test"
}

variable "instance_type" {
  description = "EC2 instance type; Whisper runs on its CPU, so 4 vCPUs or more (x86 with AVX2, see Dockerfile)"
  type        = string
  default     = "c7i.xlarge"
}

variable "disk_gb" {
  description = "Root volume size (images, Whisper model, inbox)"
  type        = number
  default     = 40
}

variable "db_instance_class" {
  description = "RDS instance class; db.t4g.micro is the size AWS's free tier has covered"
  type        = string
  default     = "db.t4g.micro"
}

variable "db_storage_gb" {
  description = "RDS storage (20 GB is the free-tier amount)"
  type        = number
  default     = 20
}

variable "db_backup_days" {
  description = "Days of automatic RDS backups; free-tier accounts may be limited to a short retention"
  type        = number
  default     = 1
}

variable "github_repo" {
  description = "GitHub repository (owner/name) allowed to deploy from its main branch"
  type        = string
  default     = "katlasik/mnemozyne"
}

variable "create_github_oidc_provider" {
  description = "Create the account's GitHub OIDC provider; set false if the account already has one"
  type        = bool
  default     = true
}

variable "llm_api_url" {
  description = "OpenAI-compatible LLM API base URL"
  type        = string
  default     = "https://api.groq.com/openai/v1"
}

variable "llm_api_model" {
  description = "LLM model id; it must support strict JSON-schema replies"
  type        = string
  default     = "qwen/qwen3.8-27b"
}

variable "llm_api_reasoning_effort" {
  description = "Sent as reasoning_effort so thinking models answer without reasoning first (Groq Qwen models: \"none\")"
  type        = string
  default     = "none"
}

variable "basic_auth_user" {
  description = "User name for the site's login (the password is generated, see outputs)"
  type        = string
  default     = "mnemozyne"
}

variable "budget_email" {
  description = "Email for a monthly cost alert; empty = no alert"
  type        = string
  default     = ""
}

variable "monthly_budget_usd" {
  description = "Monthly budget that triggers the alert at 80% (forecast) and 100% (actual)"
  type        = number
  default     = 200
}
