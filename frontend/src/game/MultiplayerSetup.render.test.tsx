import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../i18n";
import { MAX_PLAYERS } from "./multiplayer";
import { MultiplayerSetup } from "./MultiplayerSetup";

const PLAY = i18n.t("game.custom.play");
const ADD = i18n.t("game.multiplayer.add");

const nameInput = (number: number) => screen.getByLabelText(i18n.t("game.multiplayer.name", { number }));
const type = (number: number, name: string) => fireEvent.change(nameInput(number), { target: { value: name } });

beforeEach(() => {
  // no tags on the server
  vi.stubGlobal("fetch", vi.fn(async () => new Response("[]", { status: 200 })));
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the multiplayer setup", () => {
  it("starts with two empty names and can't be played until both are filled in", () => {
    render(<MultiplayerSetup disabled={false} onPlay={() => {}} onCancel={() => {}} />);
    expect(screen.getByText(PLAY)).toHaveProperty("disabled", true);
    expect(screen.getByText(i18n.t("game.multiplayer.errors.empty"))).toBeTruthy();
    type(1, "Ala");
    type(2, "Bartek");
    expect(screen.getByText(PLAY)).toHaveProperty("disabled", false);
  });

  it("numbers the players in the order they were entered", () => {
    const { container } = render(<MultiplayerSetup disabled={false} onPlay={() => {}} onCancel={() => {}} />);
    fireEvent.click(screen.getByText(ADD));
    const numbers = [...container.querySelectorAll(".player-name .number")].map((n) => n.textContent);
    expect(numbers).toEqual(["1", "2", "3"]);
  });

  it("shows each player's buzzer key, in upper case, home row first", () => {
    const { container } = render(<MultiplayerSetup disabled={false} onPlay={() => {}} onCancel={() => {}} />);
    for (let i = 2; i < MAX_PLAYERS; i++) fireEvent.click(screen.getByText(ADD));
    const keys = [...container.querySelectorAll(".player-name kbd")].map((kbd) => kbd.textContent);
    expect(keys).toEqual(["A", "D", "G", "J", "L", "1", "3", "5", "7", "9"]);
  });

  it("tells the players apart by name", () => {
    render(<MultiplayerSetup disabled={false} onPlay={() => {}} onCancel={() => {}} />);
    type(1, "Ala");
    type(2, " Ala ");
    expect(screen.getByText(i18n.t("game.multiplayer.errors.duplicate"))).toBeTruthy();
    expect(screen.getByText(PLAY)).toHaveProperty("disabled", true);
  });

  it("adds players up to the limit and removes them down to two", () => {
    render(<MultiplayerSetup disabled={false} onPlay={() => {}} onCancel={() => {}} />);
    const remove = (number: number) => screen.getByLabelText(i18n.t("game.multiplayer.remove", { number }));
    expect(remove(1)).toHaveProperty("disabled", true);
    for (let i = 2; i < MAX_PLAYERS; i++) fireEvent.click(screen.getByText(ADD));
    expect(screen.queryByText(ADD)).toBeNull();
    expect(nameInput(MAX_PLAYERS)).toBeTruthy();
    fireEvent.click(remove(1));
    expect(screen.getByText(ADD)).toBeTruthy();
  });

  it("plays with the names and the settings, without a practice round", () => {
    const onPlay = vi.fn();
    render(<MultiplayerSetup disabled={false} onPlay={onPlay} onCancel={() => {}} />);
    type(1, "Ala");
    type(2, "Bartek");
    fireEvent.click(screen.getByText(PLAY));
    expect(onPlay).toHaveBeenCalledWith(["Ala", "Bartek"], { count: 10, tags: [], mistakes: false });
  });
});
