# Blue Shells: Rubberbanding

A mod for the GTA6 PC port (vodka, larp and their forks) that takes the rubberbanding out of races.

In races the game gives AI opponents a catch-up boost: a car far behind you gets up to 1.65x pace, and a car ahead of you is slowed to about 0.5x. You can't build a lead, and you can't fall behind either. This mod lets you set how much of that the opponents keep. By default they keep none of it, and they all get a flat 1.30x pace so races stay competitive.

It only acts during races. Outside races the game runs untouched.

You don't need a special build of the port. You do need the [GTA6 port mod host](https://github.com/whysosergious/gta6-port-mod-host), which is one DLL next to the port's executable (`vodka.exe` or `larp.exe`).

## Install

1. Get `xinput1_4.dll` from the [GTA6 port mod host](https://github.com/whysosergious/gta6-port-mod-host) and copy it next to `vodka.exe` or `larp.exe`. If there already is a file with that name, read the host's readme first.
2. Download the zip from [Releases](https://github.com/whysosergious/blue-shells/releases) and drop its `middleware` folder in the same place, next to `vodka.exe` or `larp.exe`. It should look like this:
   ```
   <port folder>\
     vodka.exe  (or larp.exe)
     xinput1_4.dll
     middleware\
       blue_shells.dll
   ```
3. Start the game and press **F6** for the menu.

To uninstall, delete `blue_shells.dll`.

> **Status:** the mod loads and its menu works through the mod host. A full race that way is still to be tried.

Game version 1.0.2.1 only. On another version the host does not load mods, so nothing changes.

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
| Logging | Writes a line every 10 s during races to `middleware\host.log`: the catch-up the game asked for, the pace given, and how fast the gaps change. |

Keys: Up/Down pick a row, Left/Right change it (hold Shift or Ctrl for bigger steps), Enter toggles. Settings are saved in `mods-state.json` next to the port's executable.

## How it works

For every car it paces, the game reads a catch-up percent from the car's driving data each frame and sets the car's pace factor to `1 + 0.01 x` (code at `0x1402C47A0` in game 1.0.2.1). The mod redirects the one call there that picks that percent (`0x1402C4952`) and returns its own value instead. It tells the player's car apart (the paced car within 4 m of the player, checked once a second during races). There is no per-frame scanning: outside races the only work is one time check per call.

## Building the mod

```
cargo build --release
```

The DLL is `target\release\blue_shells.dll`. `api\` is a copy of the interface in the mod host's repo, so the mod builds on its own.

## License

GPL-3.0-or-later.

Not affiliated with Rockstar Games or Take-Two. There are no game files in here.
