import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import i18n from "../i18n";
import { ModeChoice, SoloChoice } from "./StartChoice";

afterEach(cleanup);

const button = (name: string) => screen.getByRole("button", { name });

describe("the mode choice", () => {
  it("greets the player and offers single-player training, the multiplayer game and the questions", () => {
    const onSolo = vi.fn();
    const onMultiplayer = vi.fn();
    const onQuestions = vi.fn();
    render(
      <ModeChoice
        name="Ala"
        disabled={false}
        focusFirst={false}
        onSolo={onSolo}
        onMultiplayer={onMultiplayer}
        onQuestions={onQuestions}
      />,
    );
    expect(screen.getByRole("heading", { name: i18n.t("game.modeGreeting", { name: "Ala" }) })).toBeTruthy();
    expect(screen.queryByText(i18n.t("game.intro"))).toBeNull();
    fireEvent.click(button(i18n.t("game.solo")));
    fireEvent.click(button(i18n.t("game.multiplayer.title")));
    fireEvent.click(button(i18n.t("game.questions")));
    expect(onSolo).toHaveBeenCalledOnce();
    expect(onMultiplayer).toHaveBeenCalledOnce();
    expect(onQuestions).toHaveBeenCalledOnce();
  });

  it("shows each mode as a tile with a decorative picture, named by its label alone", () => {
    render(
      <ModeChoice disabled={false} focusFirst={false} onSolo={() => {}} onMultiplayer={() => {}} onQuestions={() => {}} />,
    );
    for (const name of [i18n.t("game.solo"), i18n.t("game.multiplayer.title")]) {
      const picture = button(name).querySelector("svg");
      expect(picture?.getAttribute("aria-hidden")).toBe("true");
    }
  });

  it("shows the status lines and focuses the first button after a switch", () => {
    render(
      <ModeChoice disabled focusFirst onSolo={() => {}} onMultiplayer={() => {}} onQuestions={() => {}}>
        <p>{i18n.t("game.waiting.llm")}</p>
      </ModeChoice>,
    );
    expect(screen.getByText(i18n.t("game.waiting.llm"))).toBeTruthy();
    expect((button(i18n.t("game.multiplayer.title")) as HTMLButtonElement).disabled).toBe(true);
    expect(document.activeElement).toBe(button(i18n.t("game.solo")));
  });
});

describe("the single-player choice", () => {
  it("offers the quick games, a custom game and the way back, without the multiplayer game", () => {
    const onPlay = vi.fn();
    const onBack = vi.fn();
    render(<SoloChoice name="Ala" disabled={false} focusFirst={false} loggedIn onPlay={onPlay} onBack={onBack} />);
    expect(screen.getByRole("heading", { name: i18n.t("game.greeting", { name: "Ala" }) })).toBeTruthy();
    expect(screen.getByText(i18n.t("game.intro"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: i18n.t("game.multiplayer.title") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "20 pytań" }));
    expect(onPlay).toHaveBeenCalledWith({ count: 20, tags: [] });
    fireEvent.click(button(i18n.t("game.back")));
    expect(onBack).toHaveBeenCalledOnce();
  });

  it("focuses the first enabled button after a switch, which is the way back while the game can't start", () => {
    render(<SoloChoice disabled focusFirst loggedIn={false} onPlay={() => {}} onBack={() => {}} />);
    expect(document.activeElement).toBe(button(i18n.t("game.back")));
  });
});
