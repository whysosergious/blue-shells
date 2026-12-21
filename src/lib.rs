//! Blue Shells: Rubberbanding. A middleware mod (vodka's middleware
//! interface) that controls the race catch-up AI opponents get in races.
//!
//! **How the game does it.** Each frame, for every car it paces, the game
//! (in 0x1402C47A0, game 1.0.2.1) reads two floats of the car's driving
//! object, a = [obj+0x460] and b = [obj+0x464], keeps a unless it is near
//! zero, then b (0x14515D890), and sets the car's pace factor to
//! 1 + 0.01 * x. In races x is the catch-up percent: up to +65 for a car
//! far behind the player (1.65x), down to about -49 for a car ahead
//! (0.51x). Outside races x is 0.
//!
//! **What this does.** The call to 0x14515D890 at 0x1402C4952 goes to
//! [`catchup_stub`], which also passes the caller's object. The mod then
//! keeps a share of the game's catch-up (behind and ahead apart), scales
//! opponents' pace by a fixed multiplier, and treats the player's own car
//! apart (its own share, never the multiplier). Outside races (no car got
//! a non-zero catch-up for 5 s) every call gets the game's own value.
//!
//! **Menu.** F6 opens it; Up/Down picks a row, Left/Right changes it
//! (Shift: bigger steps, Ctrl: biggest), Enter toggles. Settings are kept
//! in `mods-state.json` next to vodka.exe.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use larp_middleware_api::{Api, OK};

/// Game 1.0.2.1: the player ped global and the game's position decoder.
const PLAYER_RVA: usize = 0x0AB5_6E38;
const DECODE_POS_RVA: usize = 0x4DC_3790;
/// The call to the catch-up pick (0x14515D890) in 0x1402C47A0.
const CATCHUP_CALL_RVA: usize = 0x2C_4952;
const CATCHUP_CALL_BYTES: [u8; 5] = [0xE8, 0x39, 0x8F, 0xE9, 0x04];

const VK_F6: u32 = 0x75;
const VK_RETURN: u32 = 0x0D;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;

static API: OnceLock<&'static Api> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

fn ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

// ---- settings ----

static ON: AtomicBool = AtomicBool::new(true);
/// Whether the call site matched (the mod is active).
static HOOKED: AtomicBool = AtomicBool::new(false);
/// Share of the game's catch-up kept, percent: opponents behind the player,
/// opponents ahead, the player's own car.
static BEHIND: AtomicU32 = AtomicU32::new(0);
static AHEAD: AtomicU32 = AtomicU32::new(0);
static MINE: AtomicU32 = AtomicU32::new(0);
/// Opponents' pace multiplier, hundredths (130 = 1.30x).
static PACE: AtomicU32 = AtomicU32::new(130);
/// The race log every 10 s.
static LOG: AtomicBool = AtomicBool::new(false);

fn state_path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("mods-state.json"))
}

fn save_settings() {
    let Some(p) = state_path() else { return };
    let text = format!(
        "{{\n  \"blue_shells\": {{\n    \"on\": {},\n    \"own_car_catchup_pct\": {},\n    \"opponents_pace_pct\": {},\n    \"boost_kept_behind_pct\": {},\n    \"slowdown_kept_ahead_pct\": {},\n    \"logging\": {}\n  }}\n}}\n",
        ON.load(Relaxed),
        MINE.load(Relaxed),
        PACE.load(Relaxed),
        BEHIND.load(Relaxed),
        AHEAD.load(Relaxed),
        LOG.load(Relaxed)
    );
    let _ = std::fs::write(p, text);
}

fn load_settings() {
    let Some(text) = state_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return };
    let value = |key: &str| -> Option<&str> {
        let at = text.find(&format!("\"{key}\""))?;
        let rest = text[at + key.len() + 2..].trim_start().strip_prefix(':')?.trim_start();
        Some(rest[..rest.find([',', '\n', '}']).unwrap_or(rest.len())].trim())
    };
    if let Some(v) = value("on") {
        ON.store(v == "true", Relaxed);
    }
    if let Some(v) = value("logging") {
        LOG.store(v == "true", Relaxed);
    }
    for (key, cell, lo, hi) in [
        ("own_car_catchup_pct", &MINE, 0, 100),
        ("opponents_pace_pct", &PACE, 25, 300),
        ("boost_kept_behind_pct", &BEHIND, 0, 100),
        ("slowdown_kept_ahead_pct", &AHEAD, 0, 100),
    ] {
        if let Some(v) = value(key).and_then(|v| v.parse::<u32>().ok()) {
            cell.store(v.clamp(lo, hi), Relaxed);
        }
    }
}

// ---- the hook ----

/// When the game last gave any car a non-zero catch-up (ms): a race is on
/// while that was under [`RACE_HOLD_MS`] ago.
static LAST_RACE_MS: AtomicU64 = AtomicU64::new(0);
const RACE_HOLD_MS: u64 = 5000;

fn race_on() -> bool {
    let last = LAST_RACE_MS.load(Relaxed);
    last != 0 && ms().saturating_sub(last) < RACE_HOLD_MS
}

/// Cars the hook saw during the race, with when (ms): opponents (non-zero
/// catch-up) and the rest (the player's car among them).
const SLOTS: usize = 32;
struct Seen {
    car: [AtomicUsize; SLOTS],
    at: [AtomicU64; SLOTS],
}
static OPPONENTS: Seen = Seen { car: [const { AtomicUsize::new(0) }; SLOTS], at: [const { AtomicU64::new(0) }; SLOTS] };
static OTHERS: Seen = Seen { car: [const { AtomicUsize::new(0) }; SLOTS], at: [const { AtomicU64::new(0) }; SLOTS] };

impl Seen {
    fn note(&self, car: usize, now: u64) {
        let mut oldest = (u64::MAX, 0);
        for i in 0..SLOTS {
            if self.car[i].load(Relaxed) == car {
                self.at[i].store(now, Relaxed);
                return;
            }
            let at = self.at[i].load(Relaxed);
            if at < oldest.0 {
                oldest = (at, i);
            }
        }
        self.car[oldest.1].store(car, Relaxed);
        self.at[oldest.1].store(now, Relaxed);
    }

    /// The cars seen in the last 3 s.
    fn recent(&self, now: u64) -> impl Iterator<Item = usize> + '_ {
        (0..SLOTS).filter_map(move |i| {
            let c = self.car[i].load(Relaxed);
            (c != 0 && now.saturating_sub(self.at[i].load(Relaxed)) < 3000).then_some(c)
        })
    }
}

/// The player's vehicle entity (found once a second during races), 0 if none.
static PLAYER_CAR: AtomicUsize = AtomicUsize::new(0);
/// Opponents' pace factor given this second, as f32 bits (lo starts high).
static GIVEN_LO: AtomicU32 = AtomicU32::new(0x7F7F_FFFF);
static GIVEN_HI: AtomicU32 = AtomicU32::new(0);
static SHOWN: Mutex<(usize, f32, f32)> = Mutex::new((0, 1.0, 1.0));
/// The game's catch-up inputs since the last log line, as f32 bits.
static INPUT_LO: AtomicU32 = AtomicU32::new(0);
static INPUT_HI: AtomicU32 = AtomicU32::new(0);

fn note_given(x: f32) {
    let f = 1.0 + 0.01 * x;
    if f > 0.0 {
        GIVEN_LO.fetch_min(f.to_bits(), Relaxed);
        GIVEN_HI.fetch_max(f.to_bits(), Relaxed);
    }
}

fn note_input(x: f32) {
    // Ordered as integers: positive floats in their own cells, negatives
    // stored as their magnitude.
    if x > 0.0 {
        INPUT_HI.fetch_max(x.to_bits(), Relaxed);
    } else {
        INPUT_LO.fetch_max((-x).to_bits(), Relaxed);
    }
}

/// The call site's entry: hands the caller's rbx (the object whose +0x460
/// and +0x464 were read; its +8 points at the vehicle entity) to
/// [`catchup`] as a third argument, on the same stack and return.
#[unsafe(naked)]
extern "C" fn catchup_stub() {
    core::arch::naked_asm!("mov r8, rbx", "jmp {f}", f = sym catchup);
}

extern "C" fn catchup(a: f32, b: f32, obj: usize) -> f32 {
    let x = if a.abs() > 1e-6 { a } else { b };
    let x = if x.abs() > 1e-6 { x } else { 0.0 };
    let now = ms();
    // SAFETY: obj is the game's live object (the caller just read it).
    let car = if obj > 0x10000 { (unsafe { std::ptr::read_volatile((obj + 8) as *const usize) }) & !0xF } else { 0 };
    if x != 0.0 {
        LAST_RACE_MS.store(now.max(1), Relaxed);
        note_input(x);
        if car != 0 {
            OPPONENTS.note(car, now);
        }
    } else if !race_on() {
        return x;
    } else if car != 0 {
        OTHERS.note(car, now);
    }
    if !ON.load(Relaxed) {
        if car != PLAYER_CAR.load(Relaxed) {
            note_given(x);
        }
        return x;
    }
    if car != 0 && car == PLAYER_CAR.load(Relaxed) {
        return x * MINE.load(Relaxed) as f32 / 100.0;
    }
    let kept = x * if x > 0.0 { BEHIND.load(Relaxed) } else { AHEAD.load(Relaxed) } as f32 / 100.0;
    let pace = PACE.load(Relaxed) as f32 / 100.0;
    let out = 100.0 * (pace * (1.0 + 0.01 * kept) - 1.0);
    note_given(out);
    out
}

// ---- once a second during races ----

/// # Safety
/// On the game's thread, `e` a live entity.
unsafe fn pos(base: usize, e: usize) -> [f32; 3] {
    // SAFETY: the caller's; the game's own decoder.
    unsafe {
        let decode: unsafe extern "system" fn(*const u8, *mut f32) = std::mem::transmute(base + DECODE_POS_RVA);
        let mut p = [0f32; 4];
        decode((e + 0x70) as *const u8, p.as_mut_ptr());
        [p[0], p[1], p[2]]
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// The race log's sums over 10 s.
struct Watch {
    next_log: u64,
    last: Option<(u64, [f32; 3])>,
    gaps: Vec<(usize, f32)>,
    behind: (u32, f32),
    ahead: (u32, f32),
    my_speed: (u32, f32),
}
static WATCH: Mutex<Watch> =
    Mutex::new(Watch { next_log: 0, last: None, gaps: Vec::new(), behind: (0, 0.0), ahead: (0, 0.0), my_speed: (0, 0.0) });

fn each_second(api: &Api, now: u64) {
    let lo = f32::from_bits(GIVEN_LO.swap(0x7F7F_FFFF, Relaxed));
    let hi = f32::from_bits(GIVEN_HI.swap(0, Relaxed));
    let mine = PLAYER_CAR.load(Relaxed);
    let opponents: Vec<usize> = OPPONENTS.recent(now).filter(|&c| c != mine).collect();
    if let Ok(mut s) = SHOWN.lock() {
        *s = (opponents.len(), if lo <= hi { lo } else { 1.0 }, if lo <= hi { hi } else { 1.0 });
    }
    if !race_on() {
        PLAYER_CAR.store(0, Relaxed);
        return;
    }
    let base = api.image_base;
    // SAFETY: the game's player global, on the game's thread.
    let player = unsafe { std::ptr::read_volatile((base + PLAYER_RVA) as *const usize) };
    if player == 0 {
        return;
    }
    // SAFETY: as above; cars the game paced in the last 3 s.
    let me = unsafe { pos(base, player) };
    // The player's car: the nearest paced car within 4 m of the player.
    let found = OTHERS
        .recent(now)
        .chain(OPPONENTS.recent(now))
        // SAFETY: as above.
        .map(|c| (c, dist2(unsafe { pos(base, c) }, me)))
        .filter(|&(_, d)| d < 16.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(c, _)| c);
    PLAYER_CAR.store(found, Relaxed);
    if LOG.load(Relaxed) {
        race_log(api, now, me, &opponents);
    }
}

/// Every 10 s: the game's catch-up asked, the pace given, and how fast the
/// gaps to the opponents change (behind: closing in; ahead: pulling away).
fn race_log(api: &Api, now: u64, me: [f32; 3], opponents: &[usize]) {
    let Ok(mut w) = WATCH.lock() else { return };
    let base = api.image_base;
    if let Some((t, was)) = w.last {
        let dt = (now.saturating_sub(t) as f32 / 1000.0).max(0.5);
        let travel = [me[0] - was[0], me[1] - was[1]];
        let len = (travel[0].powi(2) + travel[1].powi(2)).sqrt();
        if len > 2.0 {
            w.my_speed.0 += 1;
            w.my_speed.1 += len / dt * 3.6;
            let dir = [travel[0] / len, travel[1] / len];
            let gaps: Vec<(usize, f32)> = opponents
                .iter()
                .map(|&c| {
                    // SAFETY: on the game's thread; a car paced in the last 3 s.
                    let p = unsafe { pos(base, c) };
                    (c, (p[0] - me[0]) * dir[0] + (p[1] - me[1]) * dir[1])
                })
                .collect();
            for &(c, g) in &gaps {
                let Some(&(_, before)) = w.gaps.iter().find(|x| x.0 == c) else { continue };
                let rate = (g - before) / dt;
                if rate.abs() > 60.0 {
                    continue;
                }
                if g < -15.0 {
                    w.behind.0 += 1;
                    w.behind.1 += rate;
                } else if g > 15.0 {
                    w.ahead.0 += 1;
                    w.ahead.1 += rate;
                }
            }
            w.gaps = gaps;
        }
    }
    w.last = Some((now, me));
    if now < w.next_log {
        return;
    }
    w.next_log = now + 10_000;
    let avg = |s: (u32, f32)| if s.0 == 0 { 0.0 } else { s.1 / s.0 as f32 };
    let ahead_now = w.gaps.iter().filter(|g| g.1 > 0.0).count();
    let (n, lo, hi) = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    api.info(&format!(
        "blue shells: {} opponents ({} ahead of you); game catch-up {:+.0}%..{:+.0}%; pace given {:.2}..{:.2}x; mod {} (your {}%, pace {:.2}x, behind {}%, ahead {}%); you {:.0} km/h; cars behind closing {:+.1} m/s, cars ahead pulling away {:+.1} m/s",
        n,
        ahead_now,
        -f32::from_bits(INPUT_LO.swap(0, Relaxed)),
        f32::from_bits(INPUT_HI.swap(0, Relaxed)),
        lo,
        hi,
        if ON.load(Relaxed) { "on" } else { "off" },
        MINE.load(Relaxed),
        PACE.load(Relaxed) as f32 / 100.0,
        BEHIND.load(Relaxed),
        AHEAD.load(Relaxed),
        avg(w.my_speed),
        -avg(w.behind),
        avg(w.ahead),
    ));
    w.behind = (0, 0.0);
    w.ahead = (0, 0.0);
    w.my_speed = (0, 0.0);
}

// ---- menu ----

#[derive(Clone, Copy, PartialEq)]
enum Row {
    On,
    Mine,
    Pace,
    Behind,
    Ahead,
    Log,
}
const ROWS: [Row; 6] = [Row::On, Row::Mine, Row::Pace, Row::Behind, Row::Ahead, Row::Log];

static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static MENU_ROW: AtomicU32 = AtomicU32::new(0);
static MENU_DIRTY: AtomicBool = AtomicBool::new(false);
static CHANGED: AtomicBool = AtomicBool::new(false);
static LAST_PANEL: AtomicU64 = AtomicU64::new(0);
static LAST_SECOND: AtomicU64 = AtomicU64::new(0);
static SHIFT_SEEN: AtomicU64 = AtomicU64::new(0);
static CTRL_SEEN: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicU64 = AtomicU64::new(0);
static LAST_REPEAT: AtomicU64 = AtomicU64::new(0);

fn menu_text() -> String {
    let row = ROWS[MENU_ROW.load(Relaxed) as usize % ROWS.len()];
    let sel = |r: Row| if r == row { ">" } else { " " };
    let mut t = String::from("#Mod menu (F6)\n");
    t += &format!("#Blue Shells: Rubberbanding ({})\n", if race_on() { "race on" } else { "no race: idle" });
    t += &format!("{}On: {}\n", sel(Row::On), if ON.load(Relaxed) { "yes" } else { "no (game as is)" });
    t += &format!(
        "{}Your catch-up help: {}%{}\n",
        sel(Row::Mine),
        MINE.load(Relaxed),
        if PLAYER_CAR.load(Relaxed) == 0 { "" } else { "  (your car found)" }
    );
    t += &format!("{}Opponents' pace: {:.2}x\n", sel(Row::Pace), PACE.load(Relaxed) as f32 / 100.0);
    t += &format!("{}Opponents' boost when behind you: {}%\n", sel(Row::Behind), BEHIND.load(Relaxed));
    t += &format!("{}Opponents' slow-down when ahead: {}%\n", sel(Row::Ahead), AHEAD.load(Relaxed));
    let (n, lo, hi) = *SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    t += &if !HOOKED.load(Relaxed) {
        "~NOT ACTIVE: the game code did not match (game 1.0.2.1 only)\n".to_string()
    } else if n == 0 {
        "~no race opponents right now\n".to_string()
    } else {
        format!("~{n} opponents affected: pace now {lo:.2}..{hi:.2}x\n")
    };
    t += &format!("{}Logging: {}\n", sel(Row::Log), if LOG.load(Relaxed) { "on" } else { "off" });
    t += "~Up/Down pick, Left/Right change (Shift/Ctrl bigger), Enter toggle";
    t
}

/// The step a Left/Right press takes: `small`, with Shift `mid`, with Ctrl `big`.
fn step(small: i32, mid: i32, big: i32) -> i32 {
    let now = ms();
    if now.saturating_sub(CTRL_SEEN.load(Relaxed)) < 150 {
        big
    } else if now.saturating_sub(SHIFT_SEEN.load(Relaxed)) < 150 {
        mid
    } else {
        small
    }
}

fn adjust(cell: &AtomicU32, by: i32, lo: i32, hi: i32) {
    let v = cell.load(Relaxed) as i32 + by;
    cell.store(v.clamp(lo, hi) as u32, Relaxed);
}

extern "C" fn key(vk: u32, pressed: i32) -> i32 {
    if vk == VK_F6 {
        if pressed != 0 {
            MENU_OPEN.fetch_xor(true, Relaxed);
            MENU_DIRTY.store(true, Relaxed);
        }
        return 1;
    }
    match vk {
        0x10 | 0xA0 | 0xA1 => SHIFT_SEEN.store(ms(), Relaxed),
        0x11 | 0xA2 | 0xA3 => CTRL_SEEN.store(ms(), Relaxed),
        _ => {}
    }
    if !MENU_OPEN.load(Relaxed) || !matches!(vk, VK_RETURN | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN) {
        return 0;
    }
    // Held arrows repeat: after 350 ms, every 60 ms.
    let now = ms();
    if pressed != 0 {
        HELD.store(u64::from(vk) << 48 | now, Relaxed);
        LAST_REPEAT.store(now, Relaxed);
    } else {
        let h = HELD.load(Relaxed);
        if vk == VK_RETURN
            || (h >> 48) as u32 != vk
            || now.saturating_sub(h & 0xFFFF_FFFF_FFFF) < 350
            || now.saturating_sub(LAST_REPEAT.load(Relaxed)) < 60
        {
            return 1;
        }
        LAST_REPEAT.store(now, Relaxed);
    }
    let n = ROWS.len() as u32;
    let r = MENU_ROW.load(Relaxed) % n;
    let sign = if vk == VK_RIGHT { 1 } else { -1 };
    let change = vk != VK_RETURN;
    match vk {
        VK_UP => MENU_ROW.store((r + n - 1) % n, Relaxed),
        VK_DOWN => MENU_ROW.store((r + 1) % n, Relaxed),
        _ => match ROWS[r as usize] {
            Row::On => {
                ON.fetch_xor(true, Relaxed);
            }
            Row::Log => {
                LOG.fetch_xor(true, Relaxed);
            }
            Row::Mine if change => adjust(&MINE, sign * step(1, 5, 10), 0, 100),
            Row::Pace if change => adjust(&PACE, sign * step(5, 25, 50), 25, 300),
            Row::Behind if change => adjust(&BEHIND, sign * step(1, 5, 10), 0, 100),
            Row::Ahead if change => adjust(&AHEAD, sign * step(1, 5, 10), 0, 100),
            _ => {}
        },
    }
    MENU_DIRTY.store(true, Relaxed);
    if !matches!(vk, VK_UP | VK_DOWN) {
        CHANGED.store(true, Relaxed);
    }
    1
}

extern "C" fn frame(_us: u32, _draws: u32) {
    let Some(api) = API.get() else { return };
    let now = ms();
    if CHANGED.swap(false, Relaxed) {
        save_settings();
        api.info(&format!(
            "blue shells: {} (your catch-up {}%, opponents' pace {:.2}x, boost behind {}%, slow-down ahead {}%, logging {})",
            if ON.load(Relaxed) { "on" } else { "off" },
            MINE.load(Relaxed),
            PACE.load(Relaxed) as f32 / 100.0,
            BEHIND.load(Relaxed),
            AHEAD.load(Relaxed),
            if LOG.load(Relaxed) { "on" } else { "off" },
        ));
    }
    if now.saturating_sub(LAST_SECOND.load(Relaxed)) >= 1000 {
        LAST_SECOND.store(now, Relaxed);
        each_second(api, now);
    }
    if MENU_OPEN.load(Relaxed) {
        if MENU_DIRTY.swap(false, Relaxed) || now.saturating_sub(LAST_PANEL.load(Relaxed)) >= 500 {
            LAST_PANEL.store(now, Relaxed);
            api.show_panel(&menu_text());
        }
    } else if MENU_DIRTY.swap(false, Relaxed) {
        api.show_panel("");
    }
}

#[unsafe(no_mangle)]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn larp_middleware_init(api: *const Api) -> i32 {
    // SAFETY: vodka passes a table that lives for the whole run.
    let Some(api) = (unsafe { api.as_ref() }) else { return 1 };
    let _ = API.set(api);
    if (api.on_frame)(frame) != OK || (api.on_key)(key) != OK {
        api.info("blue shells: no frame or key callback");
        return 1;
    }
    load_settings();
    let rc = (api.call_site)(api.image_base + CATCHUP_CALL_RVA, &CATCHUP_CALL_BYTES, catchup_stub as *const () as usize);
    HOOKED.store(rc == OK, Relaxed);
    if rc != OK {
        api.info(&format!("blue shells: race catch-up code not as expected ({rc}); mod inactive (game 1.0.2.1 only)"));
    }
    api.info(&format!("blue shells: loaded (F6), {}", if ON.load(Relaxed) { "on" } else { "off" }));
    0
}
