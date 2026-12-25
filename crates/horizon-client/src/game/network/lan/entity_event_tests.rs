//! The packets around ServerLevel.broadcastEntityEvent on a guest connection.
use super::{Game, mob_swing_sync_tests::guest_at};
use crate::game::{
    game_tests::tests::server_game, native_sound_refs::tests::guest, native_stations_tests::sent,
};
use horizon_client::{
    lan::{Out, entity::States, playerdata::ints_uuid},
    mobs::Mob,
};
use horizon_core::geometry::Vec3;
use horizon_protocol::packets::play::Clientbound;
use std::sync::mpsc::Receiver;

const COW: u32 = 37;
const AT: [f64; 3] = [8.5, 64.0, 8.5];

#[derive(Debug, PartialEq)]
enum Packet {
    Spawn,
    Event(i8),
    Remove,
}
use Packet::*;

fn cow_packets(rx: &Receiver<Out>) -> Vec<Packet> {
    sent(rx)
        .into_iter()
        .filter_map(|packet| match packet {
            Clientbound::AddEntity(p) if p.id == COW as i32 => Some(Spawn),
            Clientbound::EntityEvent(p) if p.id == COW as i32 => Some(Event(p.event)),
            Clientbound::RemoveEntities(p) if p.ids.contains(&(COW as i32)) => Some(Remove),
            _ => None,
        })
        .collect()
}

fn setup(game: &mut Game<'_>) -> Receiver<Out> {
    let rx = guest_at(game, AT);
    game.lan
        .as_mut()
        .unwrap()
        .hub
        .update_guest(1, |g| {
            g.sent_chunks.insert((0, 0));
        })
        .unwrap();
    let kind = game.res.mob_types().get("minecraft:cow").unwrap().clone();
    game.mobs
        .push(Mob::new(COW, kind, Vec3::new(8.5, 64.0, 8.5), 0.0));
    rx
}

fn join(game: &mut Game<'_>) -> Receiver<Out> {
    let (mut joining, rx) = guest(2, 2, AT);
    joining.sent_chunks.insert((0, 0));
    game.lan.as_mut().unwrap().hub.guests.push(joining);
    rx
}

#[test]
#[ignore = "daily"]
fn a_late_pair_gets_the_event_before_unpairing_in_the_same_pass() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    let rx = setup(&mut game);
    let mut states = States::default();
    game.lan_entities(&mut states, false, 0, None);
    game.lan_entity_uuids(&mut states);
    game.lan
        .as_mut()
        .unwrap()
        .hub
        .note_joined(states.as_slice());
    game.lan_entity_event(COW as i32, 18, AT);
    let uuid = ints_uuid(game.uuid_for(COW));
    game.lan
        .as_mut()
        .unwrap()
        .hub
        .set_entity_hidden_from(1, uuid, true)
        .unwrap();
    game.lan_entity_event(COW as i32, 2, AT);
    game.tick_lan(true);
    assert_eq!(cow_packets(&rx), [Spawn, Event(18), Remove]);
}

#[test]
#[ignore = "daily"]
fn a_joining_guest_misses_earlier_events_and_sees_the_last_one_before_removal() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    let first = setup(&mut game);
    game.tick_lan(true);
    game.lan_entity_event(COW as i32, 18, AT);
    let second = join(&mut game);
    game.tick_lan(true);
    game.lan_entity_event(COW as i32, 3, AT);
    game.mobs.clear();
    game.tick_lan(true);
    assert_eq!(cow_packets(&first), [Spawn, Event(18), Event(3), Remove]);
    assert_eq!(cow_packets(&second), [Spawn, Event(3), Remove]);
}

#[test]
#[ignore = "daily"]
fn a_fresh_cows_event_follows_its_spawn() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    let rx = setup(&mut game);
    game.lan_entity_event(COW as i32, 18, AT);
    let second = join(&mut game);
    game.tick_lan(true);
    assert_eq!(cow_packets(&rx), [Spawn, Event(18)]);
    assert_eq!(cow_packets(&second), [Spawn]);
}

/// What the client is sent of the projectile that joined since `rx` was last read. What it leaves
/// (an egg's chick, a lingering cloud, an orb) joins after it and is not looked at.
fn projectile_packets(rx: &Receiver<Out>) -> Vec<Packet> {
    let mut id = None;
    let mut seen = Vec::new();
    for packet in sent(rx) {
        match packet {
            Clientbound::AddEntity(p) if *id.get_or_insert(p.id) == p.id => seen.push(Spawn),
            Clientbound::EntityEvent(p) if Some(p.id) == id => seen.push(Event(p.event)),
            Clientbound::RemoveEntities(p) if id.is_some_and(|id| p.ids.contains(&id)) => {
                seen.push(Remove)
            }
            _ => {}
        }
    }
    seen
}

fn wall(game: &mut Game<'_>, at: [i32; 3]) {
    let registry = &game.pack.assets.registry;
    let obsidian = registry.default_state("minecraft:obsidian").unwrap();
    for y in 0..3 {
        game.world.set(at[0], at[1] + y, at[2], obsidian).unwrap();
    }
}

/// Guest `conn` throws the item in its off hand, looking along `yaw`.
fn throws(game: &mut Game<'_>, conn: u32, item: &str, yaw: f32) {
    use horizon_protocol::packets::play::{Serverbound, UseItem};
    let hub = &mut game.lan.as_mut().unwrap().hub;
    hub.update_guest(conn, |g| {
        g.offhand = Some(horizon_client::items::ItemStack::new(item, 1));
    })
    .unwrap();
    let packet = UseItem {
        hand: 1,
        sequence: 1,
        yaw,
        pitch: 0.0,
    };
    game.lan_guest_packet(conn, Serverbound::UseItem(packet));
}

/// `ChunkMap.addEntity` pairs what is thrown, shot or summoned as it joins, so a client,
/// vanilla's or Horizon's, gets the spawn, the break and the removal even when it all happens in the
/// first tick.
#[test]
#[ignore = "daily"]
fn what_ends_in_its_first_tick_is_shown_and_removed_in_vanillas_order() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    game.build_registries();
    game.set_allow_commands(true);
    let rx = setup(&mut game);
    game.next_entity = 1000; // past the ids `setup` gives by hand
    game.mobs.clear();
    game.lan
        .as_mut()
        .unwrap()
        .hub
        .update_guest(1, |g| g.position = [8.5, 64.0, 8.6])
        .unwrap();
    let horizon = join(&mut game);
    let hub = &mut game.lan.as_mut().unwrap().hub;
    hub.update_guest(2, |g| {
        g.brand = "horizon".into();
        g.position = [2.5, 64.0, 2.5];
    })
    .unwrap();
    wall(&mut game, [8, 64, 9]);
    game.tick_world(true).unwrap();
    sent(&rx);
    sent(&horizon);
    let mut wrong = Vec::new();
    // The pearl last: it moves the thrower.
    for item in ["snowball", "egg", "wind_charge", "ender_pearl"] {
        throws(&mut game, 1, &format!("minecraft:{item}"), 0.0);
        game.tick_world(true).unwrap();
        let expected = match item {
            "snowball" | "egg" => vec![Spawn, Event(3), Remove],
            _ => vec![Spawn, Remove],
        };
        for (client, rx) in [("vanilla", &rx), ("horizon", &horizon)] {
            let seen = projectile_packets(rx);
            if seen != expected {
                wrong.push((item, client, seen));
            }
        }
    }
    for kind in [
        "splash_potion",
        "lingering_potion",
        "experience_bottle",
        "small_fireball",
        "fireball",
        "wither_skull",
        "llama_spit",
        "shulker_bullet",
    ] {
        assert!(game.run_command(&format!(
            "summon minecraft:{kind} 8.5 65.5 8.6 {{Motion:[0.0,0.0,1.5]}}"
        )));
        game.tick_world(true).unwrap();
        for (client, rx) in [("vanilla", &rx), ("horizon", &horizon)] {
            let seen = projectile_packets(rx);
            if seen != [Spawn, Remove] {
                wrong.push((kind, client, seen));
            }
        }
    }
    assert_eq!(wrong, [], "not as vanilla sends it");
}

/// An arrow into a mob ends at once; one into a wall, a trident there and a snowball through the
/// air stay: told of once, and not removed.
#[test]
#[ignore = "daily"]
fn what_outlives_its_first_tick_is_told_of_once() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    game.build_registries();
    game.set_allow_commands(true);
    let rx = setup(&mut game);
    game.next_entity = 1000; // past the ids `setup` gives by hand
    game.mobs.clear();
    wall(&mut game, [8, 64, 9]);
    game.tick_world(true).unwrap();
    sent(&rx);
    for (kind, along) in [("arrow", 1.5), ("trident", 1.5), ("snowball", -1.5)] {
        assert!(game.run_command(&format!(
            "summon minecraft:{kind} 8.5 65.5 8.6 {{Motion:[0.0,0.0,{along}]}}"
        )));
        for _ in 0..3 {
            game.tick_world(true).unwrap();
        }
        assert_eq!(projectile_packets(&rx), [Spawn], "{kind}");
    }
    assert!(game.run_command("summon minecraft:pig 8.5 64 5.5 {NoAI:1b}"));
    game.tick_world(true).unwrap();
    sent(&rx);
    assert!(game.run_command("summon minecraft:arrow 8.5 64.5 6.5 {Motion:[0.0,0.0,-1.5]}"));
    game.tick_world(true).unwrap();
    assert_eq!(projectile_packets(&rx), [Spawn, Remove], "arrow into a pig");
}

/// With regions on, in the middle of a region and in the last chunk of its ground.
#[test]
#[ignore = "daily"]
fn a_region_shows_a_snowball_that_breaks_in_its_first_tick() {
    use crate::game::{region_teleport_tests::on_server_stack, regions::tests};
    on_server_stack(|| {
        tests::region_of_two_far_players(|a, spare, _shared, spares| {
            spares.give(spare);
            let (tx, rx) = std::sync::mpsc::channel();
            let hub = &mut a.lan.as_mut().unwrap().hub;
            hub.update_guest(12, |g| {
                g.sender = horizon_client::lan::PlayerSender::new(tx, Default::default());
            })
            .unwrap();
            for x in 4..=8 {
                for z in -1..=1 {
                    let chunk = horizon_client::chunk::Chunk::empty(x, z);
                    a.world.chunks.insert((x, z), std::sync::Arc::new(chunk));
                }
            }
            for x in [6, 127] {
                let at = [f64::from(x) - 0.4, 64.0, 5.5];
                let hub = &mut a.lan.as_mut().unwrap().hub;
                hub.update_guest(12, |g| {
                    g.position = at;
                    g.previous_position = at;
                    g.awaiting_teleport = None;
                    g.game_mode = 0;
                    g.sent_chunks.insert((x >> 4, 0));
                })
                .unwrap();
                wall(a, [x, 64, 5]);
                a.tick_region_phases().unwrap();
                sent(&rx);
                throws(a, 12, "minecraft:snowball", -90.0);
                a.tick_region_phases().unwrap();
                assert_eq!(
                    projectile_packets(&rx),
                    [Spawn, Event(3), Remove],
                    "thrown at x = {x}"
                );
            }
        });
    });
}

#[test]
#[ignore = "daily"]
fn only_the_committed_transaction_reaches_the_viewer() {
    let mut resources = None;
    let mut game = server_game(&mut resources);
    let rx = setup(&mut game);
    game.tick_lan(true);
    assert_eq!(cow_packets(&rx), [Spawn]);
    let cow = game.entity(COW).unwrap();
    for (event, commit) in [(3, false), (18, true)] {
        let seal = game.transaction_open();
        assert!(game.entity_broadcast_event(cow, event));
        game.lan_flush_effects();
        assert!(cow_packets(&rx).is_empty());
        game.transaction_close(&seal, commit);
        game.tick_lan(true);
        let expected = if commit { vec![Event(18)] } else { vec![] };
        assert_eq!(cow_packets(&rx), expected);
    }
}
