# 0053. The buzzer keys don't touch: A D G J L, then 1 3 5 7 9

- Status: Accepted
- Date: 2026-12-31
- Discussion: https://github.com/katlasik/mnemozyne/issues/153
- Amends: [0051](0051-multiplayer-buzzer-game-on-one-computer.md)

## Context

0051 gave the players the buzzer keys `1`–`9` then `0`, all side by side on the number row. Players sitting next
to each other reach for neighbouring keys: they get in each other's way, and one can press a neighbour's key by
mistake. The keys were matched on `KeyboardEvent.key`, the character typed, which changes with the layout, Shift,
Caps Lock and AltGr (on the Polish layout AltGr+A types `ą`).

## Decision

- **The keys, in player order, are `A` `D` `G` `J` `L` (home row) then `1` `3` `5` `7` `9` (number row)**
  (`BUZZER_KEYS`). No two of them touch, diagonally included, and the Q–P row lies between the two rows. With up to
  5 players everybody plays on the home row.
- **Keys are matched on `KeyboardEvent.code`** (`KeyA`, …, `Digit1`, …), the physical key, so the layout, Shift, Caps
  Lock and AltGr don't matter. The tiles and the setup screen show the key in upper case ("A", "D", …).
- **A held key's repeats and typing in a text field are no presses.** Tapping a tile stays a buzzer.
- **Presses with Ctrl, Meta or Alt held are no presses**, so browser shortcuts like Ctrl+D and Ctrl+L keep working.
  AltGr (`getModifierState("AltGraph")`) and Shift still buzz, although Windows reports AltGr as Ctrl+Alt.

The rest of 0051 stands.

## Consequences

- Neighbours at the keyboard have a free key between them, so a press is the player's own.
- Ten players are spread over two rows; the first five, the usual case, share one row.
- On layouts where the letters sit elsewhere (AZERTY, Dvorak), the physical keys are the same but their printed
  labels differ from the tiles.
