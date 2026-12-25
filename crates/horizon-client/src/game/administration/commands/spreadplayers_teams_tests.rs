//! `SpreadPlayersCommand.getNumberOfTeams` and `setPlayerPositions` key every
//! `Player` by `getTeam()`: a server's other players count by their team as
//! the player running the command does (#20669).
use super::*;
use crate::game::native_guest_turn_tests::with_guests;
use horizon_client::chunk::Chunk;
use horizon_core::position::ChunkPos;

#[test]
#[ignore = "daily"]
fn respect_teams_spreads_a_guest_with_its_team() {
    with_guests(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), std::sync::Arc::new(Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        for command in [
            "forceload add 0 0",
            "fill 0 63 0 15 63 15 stone",
            "team add red",
            "team join red @a",
        ] {
            assert!(game.run_command(command), "{command}");
        }
        // Both guests are on red: one team, one position.
        let [first, second] = spread(game, 1);
        assert_eq!(first, second);
        assert_ne!(first, [3.0, 5.0], "they were moved");
        // One guest on each team: two teams, two positions 4 blocks apart.
        for command in ["team add blue", "team join blue guest13"] {
            assert!(game.run_command(command), "{command}");
        }
        let [first, second] = spread(game, 2);
        let apart = (first[0] - second[0]).hypot(first[1] - second[1]);
        // Each position is moved to the middle of its block after the spreading.
        assert!(apart > 4.0 - 2.0_f64.sqrt(), "{first:?} {second:?}");
    });
}

/// Spreads both guests by team, checks how many teams the command counted and returns where the
/// guests stand.
fn spread(game: &mut Game<'_>, teams: i32) -> [[f64; 2]; 2] {
    game.chat_capture = Some(Vec::new());
    assert!(game.run_command("spreadplayers 8 8 4 7 true @a"));
    let lines = game.chat_capture.take().unwrap();
    let line = lines
        .iter()
        .find(|l| l.translation_key() == Some("commands.spreadplayers.success.teams"))
        .unwrap_or_else(|| panic!("no spreadplayers reply in {lines:?}"));
    let counted = &line.component()["with"][0];
    assert_eq!(counted, teams, "{}", line.component());
    [12, 13].map(|conn| {
        let at = game.target_position(Target::Guest(conn)).unwrap();
        [at[0], at[2]]
    })
}
