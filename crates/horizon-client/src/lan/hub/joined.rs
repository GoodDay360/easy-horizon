//! Entities that join a level between tracking passes (`ChunkMap.addEntity`): paired as they
//! joined, before their first tick.
use super::{Hub, entity_type};
use crate::lan::{entity::EntityState, guest::Guest};

impl Hub {
    /// Fresh entities that joined during the current tick before the tracking pass:
    /// paired from their state as they joined (ChunkMap.addEntity), before their first tick.
    pub fn note_fresh_joined(&mut self, entities: &[EntityState]) {
        let mut joined: Vec<_> = entities
            .iter()
            .filter(|e| !self.tracks(e.id))
            .cloned()
            .collect();
        self.disguise_all(&mut joined);
        if joined.is_empty() {
            return;
        }
        self.fresh_joined
            .entry(self.config.dimension.clone())
            .or_default()
            .extend(joined);
    }

    /// Stash the after-first-tick states of falling blocks and primed TNT
    /// that joined this tick and were paired in its tracking pass: the next
    /// pass sends their first update from these, as vanilla's
    /// sendEntityChanges runs after the late ordered pass that ticked them.
    pub fn note_first_states(&mut self, entities: &[EntityState]) {
        let dimension = self.config.dimension.clone();
        for e in entities {
            if (e.kind == "minecraft:falling_block" || e.kind == "minecraft:tnt")
                && self.tracks(e.id)
            {
                self.deferred_first
                    .entry(dimension.clone())
                    .or_default()
                    .insert(e.id, e.clone());
            }
        }
    }

    /// `ChunkMap.addEntity` for late arrivals, before their sounds are sent.
    /// Pairing does not run another tracking pass or advance entity clocks.
    pub fn note_joined(&mut self, entities: &[EntityState]) {
        if entities.is_empty() {
            return;
        }
        let disguised;
        let entities = if self.disguises.is_empty() {
            entities
        } else {
            let mut all = entities.to_vec();
            self.disguise_all(&mut all);
            disguised = all;
            &disguised[..]
        };
        let dimension = &self.config.dimension;
        // The tracking pass's viewers (`track_entities`): the players sent the level, the held ones
        // included and not the connectionless ones, then the clients viewing it from another.
        let sent = |g: &Guest| g.watches_level(dimension);
        let (mut outs, mut gone, mut views) = (Vec::new(), Vec::new(), self.view_outs());
        let mut viewers = self.guests.tracking_viewers(
            sent,
            &mut outs,
            (&mut gone, false),
            false,
            (dimension, &mut views),
        );
        let level = self.entities.entry(dimension.clone()).or_default();
        level.range_percent = Some(self.entity_range_percent);
        level.alias = if *dimension == self.config.dimension {
            self.level_alias.clone()
        } else {
            Default::default()
        };
        let (types, sync) = (&mut self.entity_types, &self.sync);
        level.pair_after_tick(entities, &self.riding, &mut viewers, |kind| {
            entity_type(types, sync, kind)
        });
        drop(viewers);
        for (g, out) in self.guests.iter().filter(|g| sent(g)).zip(outs) {
            g.sender.send_many(out);
        }
        self.send_view_entities(views);
    }
}
