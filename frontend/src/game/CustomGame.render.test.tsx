import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import i18n from "../i18n";
import { CustomGame } from "./CustomGame";
import type { GameSettings } from "./api";

const LABEL = i18n.t("game.custom.mistakes");

/** Stubs the server: no tags, and a mistakes pool of `pool` questions. */
function serve(pool: number) {
  const fetch = vi.fn(async (url: string) => {
    const body = url.startsWith("/api/questions/mistakes") ? { count: pool } : [];
    return new Response(JSON.stringify(body), { status: 200 });
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

function show(loggedIn: boolean, onPlay: (settings: GameSettings) => void = () => {}) {
  render(<CustomGame loggedIn={loggedIn} disabled={false} onPlay={onPlay} onCancel={() => {}} />);
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the questions I got wrong option", () => {
  it("is not shown to guests, who are not asked for a pool", async () => {
    const fetch = serve(3);
    show(false);
    await waitFor(() => expect(fetch).toHaveBeenCalledWith("/api/tags", expect.anything()));
    expect(screen.queryByLabelText(LABEL, { exact: false })).toBeNull();
    expect(fetch).not.toHaveBeenCalledWith("/api/questions/mistakes", expect.anything());
  });

  it("shows the pool size and plays a round from the mistakes when checked", async () => {
    serve(3);
    const onPlay = vi.fn();
    show(true, onPlay);
    const box = (await screen.findByLabelText(LABEL, { exact: false })) as HTMLInputElement;
    expect(box.closest("label")?.textContent).toContain("(3)");
    expect(box.disabled).toBe(false);
    fireEvent.click(box);
    fireEvent.click(screen.getByText(i18n.t("game.custom.play")));
    expect(onPlay).toHaveBeenCalledWith({ count: 10, tags: [], mistakes: true });
  });

  it("is disabled, with an explanation, when the pool is empty", async () => {
    serve(0);
    const onPlay = vi.fn();
    show(true, onPlay);
    const box = (await screen.findByLabelText(LABEL, { exact: false })) as HTMLInputElement;
    expect(box.disabled).toBe(true);
    expect(screen.getByText(i18n.t("game.custom.noMistakes"))).toBeTruthy();
    fireEvent.click(screen.getByText(i18n.t("game.custom.play")));
    expect(onPlay).toHaveBeenCalledWith({ count: 10, tags: [], mistakes: false });
  });
});
