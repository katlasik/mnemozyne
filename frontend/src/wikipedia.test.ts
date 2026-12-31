import { describe, expect, it } from "vitest";
import { wikipediaSearchUrl } from "./wikipedia";

describe("wikipediaSearchUrl", () => {
  it("searches Polish Wikipedia for the title, encoded", () => {
    const url = new URL(wikipediaSearchUrl("Lalka (powieść) & inne"));
    expect(url.origin).toBe("https://pl.wikipedia.org");
    expect(url.pathname).toBe("/w/index.php");
    expect(url.searchParams.get("search")).toBe("Lalka (powieść) & inne");
  });

  it("keeps a title that looks like a URL on Wikipedia", () => {
    expect(new URL(wikipediaSearchUrl("https://example.com/")).host).toBe("pl.wikipedia.org");
  });
});
