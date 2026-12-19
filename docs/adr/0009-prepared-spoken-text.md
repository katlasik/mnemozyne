# 0009. Prepare spoken text and explanations in advance

- Status: Rejected in favour of [0015](0015-cached-llm-text-in-dynamodb.md) (issue #1, decision 5)
- Date: 2026-12-19
- Discussion: https://github.com/katlasik/mnemozyne/issues/1

## Context

Generating the spoken question, the explanation and the spoken explanation while playing means ~100–200 model calls per game, too slow and costly on CPU.

## Options

Add three prepared fields per question (spoken question, explanation, spoken explanation), filled by `just prepare` with local `qwen4` and regenerated when a question is saved in `/admin`. The game and `/api/tts` use the prepared text, leaving one model call per answer (~40 per game).

## Decision

Rejected: instead of prepared columns, LLM-generated text is cached on first use ([0015](0015-cached-llm-text-in-dynamodb.md)).

