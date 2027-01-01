// A question, its answer and the sentences generated from them can carry pronunciation hints for speech: a word
// followed by how it sounds between slashes, "Carmen /Karmen/" (ADR 0046, 0058). Players see these texts without
// them; speech (which puts each hint in place of its word) and the editor get the text as stored. Removing this fixed
// markup is the one exception to "no text processing" (AGENTS.md).

/**
 * A hint: whitespace, then a slash right before a non-space, up to the next slash that isn't followed by a letter or
 * digit. So "km/h", "1 / 2" and "and/or" are left alone.
 */
const HINT = /\s+\/[^\s/][^/]*\/(?![\p{L}\p{N}])/gu;

/** A text as players see it: without its pronunciation hints. */
export function withoutHints(text: string): string {
  return text.replace(HINT, "");
}
