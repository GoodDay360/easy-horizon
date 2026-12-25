//! `player_set_display_score`: a score under a player's name in one viewer's client only.
use super::Game;
use mod_api::{PlayerRef, PlayerScoreSlot};

impl Game<'_> {
    /// Shows `score` for `target` in `slot` on `viewer`'s client only; None takes it out. False when
    /// either player is not online.
    pub(super) fn player_set_display_score(
        &mut self,
        viewer: PlayerRef,
        slot: PlayerScoreSlot,
        target: PlayerRef,
        score: Option<i32>,
    ) -> bool {
        // Vanilla's `DisplaySlot` ids.
        let slot = match slot {
            PlayerScoreSlot::TabList => 0,
            PlayerScoreSlot::BelowName => 2,
            _ => return false,
        };
        if self.online_player_record(target).is_none() && self.far_of(target).is_none() {
            return false;
        }
        let (viewer_id, target_id) = (viewer.uuid(), target.uuid());
        if self.online_player_record(viewer).is_some() {
            return self.send_display_score(viewer_id, slot, target_id, score);
        }
        // A viewer another region holds: their game sends it at its next tick.
        self.far_of(viewer).is_some()
            && self.forward_to_far_player(viewer_id, move |game| {
                game.send_display_score(viewer_id, slot, target_id, score);
            })
    }

    fn send_display_score(
        &mut self,
        viewer: u128,
        slot: u8,
        target: u128,
        score: Option<i32>,
    ) -> bool {
        self.load_scoreboard();
        let name = if slot == 0 { "list" } else { "below_name" };
        let world = self
            .score
            .board
            .display_objective(name)
            .map(|o| o.name.clone());
        let Some(host) = &mut self.lan else {
            return false;
        };
        host.hub
            .set_display_score(viewer, slot, target, score, world)
    }
}
