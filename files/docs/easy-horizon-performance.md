# Easy Horizon: low-end server performance

This fork's server changes for low-end hardware (4-core ARMv7, 2 GB RAM, single slow core on the
tick thread) live only in the easy-horizon overlay, so an upstream performance release can replace
them by deleting the patches named below and running `./sync-main.sh`.

## Patches (all marked `// easy-horizon:` in the source)

- `patches/crates/horizon-client/src/game/administration/functions.rs.patch` and
  `patches/crates/horizon-client/src/game/administration/commands/execute.rs.patch`:
  compile a datapack function's plain command lines once (like vanilla's
  `ServerFunctionLibrary`) instead of calling `dispatcher.parse` on every line of every tick or
  scheduled function call. Macros still parse after substitution; the cache drops on reload and
  when the function permission level changes. Cuts `tick_functions` and the periodic
  `scheduled_functions` spikes.
- `patches/crates/horizon-client/src/mobs/dab.rs.patch`: keep the existing opt-in DAB (distance
  AI throttling) and add crowd culling. A mob in a 16x16 chunk holding more than 8 living mobs
  runs its AI at most once every `clamp(count / 8, 2, 8)` ticks even close to a player (navigation,
  movement, gravity and damage still tick; bosses, raiders, riders, leashed/tamed mobs, floating
  mobs and active farm/villager tasks keep full AI). A hit or targeting mob is *not* exempt from
  crowd culling: a sweep on a stacked xp farm used to switch full AI and pathfinding back on for
  every victim for 40+ ticks (and cramming damage refreshed `hurt_time` continuously); only the
  distance DAB is lifted by hurt/target. Crowded mobs are phased by `age + id`, so a stack spawned
  together spreads its AI/pathfinding across ticks. Tuned by `HORIZON_MOB_CROWD_LIMIT` (0 disables)
  and `HORIZON_MOB_CROWD_MAX_TICK_FREQ`.
- `patches/crates/horizon-server-launch/src/config.rs.patch` and
  `patches/crates/horizon-client/src/game/interface/dedicated/mod.rs.patch`: easy-horizon server
  defaults enable the existing Paper/Spigot-style levers without editing `server.toml`:
  `[entities] dab = true` (Pufferfish dynamic activation of brain; far mobs think every up to
  20 ticks), `villager_lobotomize = true` (stuck villagers skip their brain),
  `max_collisions = 8` (crowded pens no longer push quadratically).
  Turn any one back to vanilla in `server.toml`:
  `[entities] dab = false`, `villager_lobotomize = false`, `max_collisions = 0`.
  `patches/crates/horizon-server/src/engine.rs.patch` updates the environment-passing tests.
- `patches/crates/horizon-client/src/game/runtime/resource_load.rs.patch` and
  `patches/crates/horizon-client/src/game/runtime/regions.rs.patch`: region ticking on 32-bit
  (armv7) servers. Every resource-load step thread reserves a guest-sized stack (136 MiB of
  address space, not RAM), and a `Region game maker` starts ~7 at once, up to 4 makers together:
  past the ~3 GB a 32-bit process can address, so the OS refused the threads, every maker panicked
  at `resource_load.rs:129` (~500 times a minute), `/tps` showed `Regions: 0`, and players far
  apart stayed on one core. Now a refused step runs on the maker's own thread (same result, slower
  build), the maker has a guest-sized stack for it, a 32-bit build makes one region game at a time,
  and a failed build is logged once and retried after 60 s.
- Mob islands (`mob_islands.rs`, `mob_islands/tests.rs`, `borrowed_tick.rs` patches): a lane's
  thread the OS refuses no longer panics the tick (`expect("a mob island's thread starts")`).
  Every helper lane's thread starts first and waits at a gate; if one is refused, the started ones
  return without running, `Islands::run` hands the mobs, snapshot and loop state back untouched
  (`Refused`), and `try_parallel_mobs` runs that tick's serial loop. Running a refused lane inline
  instead would deadlock: lanes share one ordered random stream that needs every lane on its own
  thread (`OrderedDraws`).
- Mob-island threads kept between ticks (`parallel.rs` patch, `parallel::lane_threads_ready` and
  `run_on_lane_threads`): each ticking thread (the server thread, each region worker) keeps its own
  rayon pool of `mob-island-N` threads, one per extra lane, instead of starting an OS thread per
  lane every tick. Only its owner hands it work and it has a thread for every lane, so all lanes
  always run at once. If the pool can't start, the gated one-off threads above are the fallback.
- Fewer mobs needed for islands on 32-bit: `MIN_TICKING` is 128 ticking mobs on a 32-bit build
  (256 elsewhere). `HORIZON_MOB_ISLANDS_MIN=<count>` overrides it on any build; lower splits more
  often but each split costs planning and merging, so tune it by watching MSPT.
- Reconnect dupe with regions (`lan/mod.rs`, `lan/conn.rs`, `lan/hub.rs`, `lan/guest.rs`
  patches). A closed connection frees its login place at once, but its leave (the player's save)
  is handled by the hub that holds the player at that hub's next tick. On the server thread the
  leave and a new join come in order on one queue; a region takes the leave from its own inbox, so
  a quick reconnect could load the player file from before the leave while the region still held
  the newer player: items put in a chest were then in the chest and back in the inventory. Now the
  connection marks its leave before freeing the place (`Shared::mark_leaving`), the leave event
  carries a `LeaveMark` the game drops after `save_guest`, and a login of that profile waits for
  the mark (`Shared::wait_for_saved_leave`, at most 30 s, then it goes on with a warning).
  Dedicated servers only: a world opened to LAN (it has a single-player owner) marks no leave.
- Save crash on 32-bit servers (`guest_stack_constants.rs`, `save/writes.rs`,
  `save/compression_pool.rs` patches). Every thread that may enter a wasm mod reserved a 136 MiB
  stack; on a 32-bit server some 20 of them (connections, network and save pools, job workers,
  region threads) used the ~3 GB address space, and a stop crashed in "Saving worlds" with
  `spawn region writer: WouldBlock`, its chunks unwritten while its players were saved. A 32-bit
  build now reserves 16 MiB of guest stack (24 MiB a thread; 64-bit builds keep 128 MiB, and no
  launcher is built for 32-bit, so only the ARM server changes). The region writer falls back to an
  8 MiB stack when a guest-sized one is refused, and fails that one write (tried again with the next
  save) if no thread starts. The save compression pool counts only the workers that started.

## How to check a server

`horizon-server report 60` in the server folder writes `reports/profile-*.hzperf`; build
`horizon-perf` (`cargo build -p horizon-perf`) and run `horizon-perf summary FILE` and
`horizon-perf query spans FILE --limit 200` to see per-phase ms/tick. The 2026-12-27 capture on
an Arch Linux ARM ARMv7 box (2 players, 870 chunks, ~300 mobs) was `tick_mobs` 26.4 ms
(`creature_loop` 20.9), `tick_lan` 13.3 (`lan_guests` 9.1), `tick_functions` 4.1,
`scheduled_functions` spikes 86–90 ms, ~1.0 core used.

## References

Paper's entity activation range / max-collisions / inactive-villager options are the model for
the DAB, collision-cap and lobotomize defaults. Folia's region threading is Horizon's own
`[regions] enabled = true`; like Folia, Horizon still ticks one region's chunks on one thread,
so the single-chunk/same-area ceiling is reduced here by culling/throttling work rather than by
splitting one chunk across cores.

## In-progress work (2026-12-27): parallel mob ticking / multicore entities

Goal: make mob ticking use more than one core on low-end multi-core servers (4-core ARMv7),
keeping players/blocks serial and interacting same-chunk groups ordered. User accepts large code
changes; references: Paper/Folia, AxalotLDev/Async (parallel entity ticking with a synchronized
entities list), Horizon's own old mob-island parallel loop.

Current state:
- Shipped in easy-horizon 1.0.11 (commit 19bcacec84, merge 5965d0d08f): function compiled-command
  cache; DAB/villager_lobotomize/max_collisions defaults; crowded-chunk culling. All changes are
  in removable overlay patches under `patches/` (listed above) and documented in this file.
- Parallel mob-island code exists but is dead/gated behind non-default feature
  `upstream-parallel-mobs`:
  - `crates/horizon-client/src/game/creatures/mob_islands.rs`
  - `crates/horizon-client/src/game/creatures/mob_group.rs`
  - `crates/horizon-client/src/game/creatures/prep.rs`
  - feature decl `crates/horizon-client/Cargo.toml` (`upstream-parallel-mobs`), module decls in
    `crates/horizon-client/src/game/mobs/creatures/mod.rs` around lines 13535-13543.
- `cargo check -p horizon-client --lib --features upstream-parallel-mobs` fails with 3 errors:
  - `prep.rs` lines ~106/178: MobWorld destructuring uses `dragon`; current field is `dragons`.
  - `mob_group.rs` ~342: moving `base.dragons` out of shared ref while using `..*base`.
- `mob_group.rs` was kept up to date to current APIs (`MobSlot`, `riders::tick_slots`,
  `apply_brain_events_slots`, `ForeignSeen`, `Group::answering_as`, tests) but has no caller.
- Current serial loop is `game/mobs/creatures/borrowed_tick.rs` (`tick_borrowed_creatures` called
  from `tick_creature_entities` in `game/mobs/creatures/mod.rs`). It uses typed residency pauses,
  mod tick hooks (`TickRound`), cloud doses, section writes, snapshot/Seen/grid, pushes/dead/
  corpses/gone/targets/bindings/guest_events. New parallel path must integrate there or run
  before/after it with full state handoff and fall back to serial whenever unsafe (native mods
  hooking mob turns / mod effects / cloud doses / pauses / <256 ticking / SMT lanes / verify).
- Old caller for mob_group/mob_islands was removed when the loop moved to typed residency; history:
  commit 69a156f587 ("Mobs: the mob loop in islands on several threads"), 9d9386f6f1 (tests split),
  gating commit 06f6fb7726. Inspect those diffs for the original hand-off/state merge pattern.
- Next: fix the 3 feature compile errors, design a conservative call from the current tick path
  (prefer running the island planner on lifted/serial-state mobs when no pause/mod hooks apply),
  merge results into `BorrowedMobTick` state, add tests, keep default opt-in/auto only when
  parallel_tick on and >1 lane; mirror all edits as removable overlay patches under `patches/`
  and re-run `graphify update .` after changes.
- Do not touch C drive for project/build/graph outputs (targets and graphify-out are on D).

### Parallel mob-island audit findings (2026-12-27)

- `mob_islands::Islands::plan_dedicated(dedicated, ...)` is the server-only entry point; pass
  `Game::is_dedicated_server()`. `plan(...)` remains for existing tests (`dedicated = true`);
  `Verdict::NotDedicated` labels a serial fallback on integrated/LAN/client.
- `lanes()` comes from `horizon_client::parallel::lanes()`, which is 1 unless
  `parallel_tick() > 0`; so without parallel tick the planner always returns `OneLane`. In tests
  `LANES` overrides it.
- `MIN_TICKING = 256` (plan first checks total mobs, then `islands_why` checks ticking mobs); one
  island holding >75% of ticking mobs falls back (`OneIsland`) — a dense same-chunk farm is one
  island, so it stays serial by design.
- `mods_hook_turns()` returns true if `HORIZON_MOB_TURN=hooked` at build time OR any installed
  `mod_api::__private::mods()` entry exists. WASM `.hmod` mods are `ModEntry::wasm` entries in
  that same list, so `just_another_bosses`/`easy_auth` currently force the serial fallback. Do
  not bypass this without a deferred-hook route: `prep::hookless` clears `mod_hooks`,
  `mod_effects`, `goal_host`, `asks_*`, `who_lookup` (replaced with `LoopLookup` for only the
  host player's UUID), so helper lanes skip mod callbacks; boss/damage hooks could vanish or
  guests' UUID lookups fail.
- `Islands::run` spawns scoped `mob-island` OS threads per tick (not the persistent
  `horizon_client::parallel` pool), so thread creation overhead per tick is a small cost to
  measure on ARMv7.
- Cloud doses between turns, mod effects on a mob, non-finite state/locomotion, a plan over the
  cell-visit budget, or any panic in a turn force/return to serial semantics (panic is resumed
  on the caller).
- Original upstream call-site pattern for state hand-off: `git show 69a156f587 -- \
  crates/horizon-client/src/game/creatures.rs` (pre-typed-residency); current integration must
  map `BorrowedMobTick`/`Group` fields (`mobs`, `snapshot`, `events`, `pushes`, `dead`,
  `corpses`, `died`, `ticked`, `bindings`, `guest_events`, `gone`, `targets`, `keep`) and must
  skip when typed-residency pauses/hooks/section writes/cloud doses are active.


### Implementation notes (parallel mobs, 2026-12-27)

- Feature build: `horizon-game` now exposes `upstream-parallel-mobs = ["horizon-client/upstream-parallel-mobs"]`;
  the easy-release `server-linux-arm32` job builds `horizon-game --no-default-features --features upstream-parallel-mobs`.
  Desktop/client launcher builds do not enable it, and the runtime path checks `is_dedicated_server()`
  (plus `Islands::plan_dedicated`) so integrated server / singleplayer / LAN host stay serial.
- `borrowed_tick::try_parallel_mobs` runs only when dedicated, `parallel_tick()>0`, `!round.is_listening()`,
  `!round.sections()`, no blocked/lazy passengers, no cloud dose between turns, non-empty mob list; otherwise
  falls back to the unchanged serial loop. It builds `MobWorld`/`Turns`/`Start`/`Shared`, lifts the JoinList
  mobs via drain, calls `Islands::run`, restores world random/lent level, merges events/pushes/snapshot/
  dead/corpses/gone/died/ticked/guests/bindings/guest_events/keep, runs note_leave/off_level like serial,
  applies pushes, retains kept mobs, extends JoinList back.
- Planner requires >=256 mobs, >=2 lanes, no cloud dose, no mod effects on mobs, finite reaches, and rejects
  when one island holds >3/4 of ticking mobs (same-chunk dense groups stay serial). Dense same-chunk farms
  therefore still rely on DAB/crowd culling.
- Mods: `mobs_hook_turns` still blocks parallel when any native/WASM mod is loaded (helper lanes clear
  mod hooks via `prep::hookless`). Explicit opt-in bypass for dedicated servers: set
  `HORIZON_PARALLEL_MOBS=1` (accepts that mod callbacks inside a mob turn do not run on helper lanes).
- Removable overlay patches for this work: `patches/crates/horizon-client/src/game/creatures/{prep,mob_group,mob_islands}.rs.patch`,
  `patches/crates/horizon-client/src/game/mobs/creatures/borrowed_tick.rs.patch`,
  `patches/crates/horizon-game/Cargo.toml.patch`; `.github/workflows/easy-release.yml` is an own-file.
