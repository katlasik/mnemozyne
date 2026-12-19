---
name: commit
description: Use when the user asks to commit, create a commit, or says /commit — guides git commit creation with interactive approval before any commit is made
---

# Git Commit

## Process

1. **Gather context** — run these in parallel:
   - `git status`
   - `git diff HEAD`
   - `git log --oneline -10`

2. **Analyze changes** — group unrelated changes into separate logical commits.

3. **Present proposed commits** as text to the user, then **use `AskUserQuestion`** to ask for approval. Suggested options:
   - "Commit" — proceed as proposed
   - "Cancel" — abort
   - (User can always type custom feedback via "Other")

4. **Only after approval**, stage files and create the commit(s).

## Commit Message Format

Use conventional commits:

```
<type>[optional scope]: <description>

[optional body]

[optional footer(s)]
```

- First line: short, concise, technical summary (~50 chars), include scope
- Leave a blank line after the first line
- Body: bullet points focused on technical changes
- Do NOT include attribution, co-authorship, or mentions of Claude/AI
- `BREAKING CHANGE:` footer for breaking API changes

## Rules

- Each commit = one logical change. Split unrelated changes into separate commits.
- You MUST use `AskUserQuestion` before running `git commit`. No exceptions.
- Do NOT run `git commit` without explicit user approval.
- Stage specific files by name — avoid `git add -A` or `git add .`.
