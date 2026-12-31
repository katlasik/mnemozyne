// Links to Polish Wikipedia for the article titles the language model names (ADR 0047).

/**
 * A search for `title` on pl.wikipedia.org, never a URL the model wrote: a title it got slightly wrong still lands on
 * search results instead of a missing page, and an exact title opens the article.
 */
export function wikipediaSearchUrl(title: string): string {
  return `https://pl.wikipedia.org/w/index.php?${new URLSearchParams({ search: title })}`;
}
