# Blue Shells: Rubberbanding

A mod for [vodka](https://github.com/skuza-oss/vodka) that takes the rubberbanding out of races.

In races the game gives AI opponents a catch-up boost: a car far behind you gets up to 1.65x pace, and a car ahead of you is slowed to about 0.5x. You can't build a lead, and you can't fall behind either. This mod lets you set how much of that the opponents keep. By default they keep none of it, and they all get a flat 1.30x pace so races stay competitive.

It only acts during races. Outside races the game runs untouched.

> **Requires the vodka middleware interface**, which is not merged into vodka yet: see [pull request PR_LINK](PR_LINK). Until it is merged, you need a vodka build with that pull request merged in (see below).

## Install

1. Use a vodka build that includes the middleware interface (see [Building vodka with the middleware interface](#building-vodka-with-the-middleware-interface)).
2. Next to `vodka.exe`, create a folder named `middleware`.
3. Put `blue_shells.dll` in that folder:
   ```
   <vodka folder>\
     vodka.exe
     middleware\
       blue_shells.dll
   ```
4. Start the game. Press **F6** to open the menu.

Game version: 1.0.2.1 only. On another version the mod finds the game code changed and switches itself off ("NOT ACTIVE" in the menu); it does not touch anything.

## Menu (F6)

```
Mod menu (F6)
Blue Shells: Rubberbanding (race on)
> On: yes
  Your catch-up help: 0%
  Opponents' pace: 1.30x
  Opponents' boost when behind you: 0%
  Opponents' slow-down when ahead: 0%
  15 opponents affected: pace now 1.30..1.30x
  Logging: off
```

| Row | What it does |
|---|---|
| On | Off gives the game's own rubberbanding back. |
| Your catch-up help | How much catch-up your own car keeps, if the game gives it any. |
| Opponents' pace | A fixed multiplier on every opponent's pace (0.25x to 3.00x). Higher is harder. It speeds them up on straights; it does not make them corner better. |
| Opponents' boost when behind you | How much of the game's boost opponents behind you keep (0% = none, 100% = the game's). |
| Opponents' slow-down when ahead | How much of the game's slow-down opponents ahead of you keep. |
| Logging | Writes a line every 10 s during races to vodka's log: the catch-up the game asked for, the pace given, and how fast the gaps change. |

Keys: Up/Down pick a row, Left/Right change it (hold Shift or Ctrl for bigger steps), Enter toggles. Settings are saved in `mods-state.json` next to `vodka.exe`.

## How it works

For every car it paces, the game reads a catch-up percent from the car's driving data each frame and sets the car's pace factor to `1 + 0.01 x` (code at `0x1402C47A0` in game 1.0.2.1). The mod redirects the one call there that picks that percent (`0x1402C4952`) and returns its own value instead. It tells the player's car apart (the paced car within 4 m of the player, checked once a second during races). There is no per-frame scanning: outside races the only work is one time check per call.

## Building vodka with the middleware interface

Until the pull request is merged:

```
git clone https://github.com/skuza-oss/vodka
cd vodka
git fetch origin pull/PR_NUMBER/head:middleware-api
git merge middleware-api
cargo build --release --bin vodka
```

## Building the mod

```
cargo build --release
```

The DLL is `target\release\blue_shells.dll`. `api\` is a copy of vodka's `crates/larp-middleware-api`, so the mod builds on its own.

## License

GPL-3.0-or-later, as vodka.
