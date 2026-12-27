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
  AI throttling) and add crowd culling. A mob in a 16x16 chunk holding more than 24 living mobs
  runs its AI at most once every `clamp(count / 24, 2, 8)` ticks even close to a player (navigation,
  movement, gravity and damage still tick; `exempt` mobs keep full AI). Tuned by
  `HORIZON_MOB_CROWD_LIMIT` (0 disables) and `HORIZON_MOB_CROWD_MAX_TICK_FREQ`.
- `patches/crates/horizon-server-launch/src/config.rs.patch` and
  `patches/crates/horizon-client/src/game/interface/dedicated/mod.rs.patch`: easy-horizon server
  defaults enable the existing Paper/Spigot-style levers without editing `server.toml`:
  `[entities] dab = true` (Pufferfish dynamic activation of brain; far mobs think every up to
  20 ticks), `villager_lobotomize = true` (stuck villagers skip their brain),
  `max_collisions = 8` (crowded pens no longer push quadratically).
  Turn any one back to vanilla in `server.toml`:
  `[entities] dab = false`, `villager_lobotomize = false`, `max_collisions = 0`.
  `patches/crates/horizon-server/src/engine.rs.patch` updates the environment-passing tests.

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
