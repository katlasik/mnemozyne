// A question can carry pronunciation hints for its speech: a word followed by how it sounds between slashes,
// "Carmen /ˈkarmɛ̃n/" (ADR 0045). Players see the question without them; speech, the judge and the editor get the
// text as stored. Removing this fixed markup is the one exception to "no text processing" (AGENTS.md).

/**
 * A hint: whitespace, then a slash right before a non-space, up to the next slash that isn't followed by a letter or
 * digit. So "km/h", "1 / 2" and "and/or" are left alone.
 */
const HINT = /\s+\/[^\s/][^/]*\/(?![\p{L}\p{N}])/gu;

/** The question as players see it: without its pronunciation hints. */
export function shownQuestion(text: string): string {
  return text.replace(HINT, "");
}
