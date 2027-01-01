import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import i18n from "../i18n";
import { newGame, step, type MultiplayerState } from "./multiplayer";
import { PlayerTiles } from "./PlayerTiles";

const tile = (name: string) => screen.getByText(name).closest("button")!;

afterEach(cleanup);

describe("the player tiles", () => {
  const game = newGame(["Ala", "Bartek"], 10);
  const open = step(game, { kind: "readingDone" });

  it("show each player's number, key, points and chances", () => {
    render(<PlayerTiles state={game} onPress={() => {}} />);
    const ala = tile("Ala");
    expect(ala.querySelector(".number")!.textContent).toBe("1");
    expect(tile("Bartek").querySelector(".number")!.textContent).toBe("2");
    expect(ala.querySelector("kbd")!.textContent).toBe("A");
    expect(tile("Bartek").querySelector("kbd")!.textContent).toBe("D");
    expect(ala.textContent).toContain(i18n.t("game.multiplayer.points", { points: 0 }));
  });

  it("show the chances as one LED per starting chance, lit for each chance left", () => {
    const players = game.players.map((p, i) => (i === 1 ? { ...p, chances: 2 } : p));
    render(<PlayerTiles state={{ ...game, players }} onPress={() => {}} />);
    const leds = (name: string) => [...tile(name).querySelectorAll(".led")].map((led) => led.classList.contains("on"));
    expect(leds("Ala")).toEqual([true, true, true]);
    expect(leds("Bartek")).toEqual([true, true, false]);
    expect(screen.getByRole("img", { name: i18n.t("game.multiplayer.chances", { count: 2 }) })).toBeTruthy();
  });

  it("press a player's buzzer when tapped while the buzzers are open", () => {
    const onPress = vi.fn();
    render(<PlayerTiles state={open} onPress={onPress} />);
    fireEvent.click(tile("Bartek"));
    expect(onPress).toHaveBeenCalledWith(1);
  });

  it("say \"naciśnij\" next to the keys of the players who can press while the buzzers are open", () => {
    const PRESS = i18n.t("game.multiplayer.press");
    const players = open.players.map((p, i) => (i === 0 ? { ...p, chances: 0 } : p));
    render(<PlayerTiles state={{ ...open, players }} onPress={() => {}} />);
    expect(tile("Bartek").className).toContain("buzzer");
    expect(tile("Bartek").textContent).toContain(PRESS);
    expect(tile("Ala").textContent).not.toContain(PRESS);
  });

  it("don't say \"naciśnij\" while the question is read", () => {
    render(<PlayerTiles state={game} onPress={() => {}} />);
    expect(screen.queryByText(i18n.t("game.multiplayer.press"))).toBeNull();
  });

  it("show the key that was pressed pushed down", () => {
    render(<PlayerTiles state={step(open, { kind: "press", player: 1 })} onPress={() => {}} />);
    expect(tile("Bartek").className).toContain("pressed");
    expect(tile("Ala").className).not.toContain("pressed");
    expect(screen.queryByText(i18n.t("game.multiplayer.press"))).toBeNull();
  });

  it("can't be pressed while the question is read", () => {
    render(<PlayerTiles state={game} onPress={() => {}} />);
    expect(tile("Ala")).toHaveProperty("disabled", true);
  });

  it("grey out a player with no chances left", () => {
    const players = open.players.map((p, i) => (i === 0 ? { ...p, chances: 0 } : p));
    const out: MultiplayerState = { ...open, players };
    render(<PlayerTiles state={out} onPress={() => {}} />);
    expect(tile("Ala").className).toContain("out");
    expect(tile("Ala")).toHaveProperty("disabled", true);
    expect(tile("Bartek")).toHaveProperty("disabled", false);
    expect(tile("Ala").querySelectorAll(".led.on")).toHaveLength(0);
    expect(tile("Ala").querySelector(".chances")!.getAttribute("aria-label"))
      .toBe(i18n.t("game.multiplayer.chances", { count: 0 }));
  });

  it("light the player who answers", () => {
    render(<PlayerTiles state={step(open, { kind: "press", player: 1 })} onPress={() => {}} />);
    expect(tile("Bartek").className).toContain("lit");
    expect(tile("Ala").className).not.toContain("lit");
  });
});
