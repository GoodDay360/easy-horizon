//! Who is sent an entity that joins outside the tracking pass (`Hub::note_joined`).
use super::*;
use crate::lan::guest::GuestKind;

fn hub() -> (Hub, std::sync::mpsc::Receiver<crate::lan::Out>) {
    let mut sync = SyncData::empty();
    sync.builtin.registries.insert(
        "minecraft:entity_type".into(),
        horizon_protocol::registry::Ids::from_names(vec!["minecraft:snowball".into()]),
    );
    let (mut hub, rx) = hub_with_sync(sync);
    hub.guests.update(0, |g| g.sent_chunks.insert((0, 0)));
    (hub, rx)
}

/// A snowball joins at the block (0, 64, 0) and breaks before the next tracking pass, which then
/// runs without it.
fn a_snowball_breaks(hub: &mut Hub) {
    hub.note_joined(&[EntityState {
        id: 50,
        uuid: 50,
        kind: "minecraft:snowball".into(),
        position: [0.5, 64.0, 0.5],
        ..EntityState::default()
    }]);
    hub.entity_event(50, 3);
    let mut world = World::new(horizon_world::registry::BlockStateId(0), 0);
    let border = crate::worldborder::WorldBorder::default();
    hub.track_entities(&mut make_ctx(&mut world, &mut 51, &border));
}

/// What a client was sent of the snowball.
fn seen(rx: &std::sync::mpsc::Receiver<crate::lan::Out>) -> Vec<&'static str> {
    rx.try_iter()
        .flat_map(|out| match out {
            crate::lan::Out::Packet(body) => vec![body],
            crate::lan::Out::Packets(bodies) => bodies,
            _ => Vec::new(),
        })
        .filter_map(|body| {
            let mut reader = horizon_protocol::buf::Reader::new(&body);
            let id = reader.varint().unwrap();
            match C::decode(id, reader.rest()) {
                Ok(C::AddEntity(p)) if p.id == 50 => Some("spawn"),
                Ok(C::EntityEvent(p)) if p.id == 50 => Some("event"),
                Ok(C::RemoveEntities(p)) if p.ids.contains(&50) => Some("removal"),
                _ => None,
            }
        })
        .collect()
}

const ALL: [&str; 3] = ["spawn", "event", "removal"];

/// A player held at its arrival is sent the level like the players in it.
#[test]
fn a_held_player_is_sent_a_late_joining_entity() {
    let (mut hub, held) = hub();
    hub.guests.update(0, |g| (g.placed, g.held) = (false, true));
    assert!(hub.level_tracked());
    a_snowball_breaks(&mut hub);
    assert_eq!(seen(&held), ALL);
}

/// A connectionless player listed before the real ones takes nobody's packets and gives nobody
/// its own: the real player out of range is sent nothing, the one in range all of it.
#[test]
fn a_connectionless_player_shifts_nobodys_packets() {
    for kind in [GuestKind::Fake, GuestKind::VirtualOperator] {
        let (mut hub, near) = hub();
        let _none = add_broadcast_test_guest(&mut hub, 2);
        let far = add_broadcast_test_guest(&mut hub, 3);
        let last = add_broadcast_test_guest(&mut hub, 4);
        hub.guests.update(1, |g| {
            g.kind = kind;
            g.sent_chunks.insert((0, 0));
        });
        hub.guests.update(2, |g| {
            g.position = [5000.5, 64.0, 0.5];
            g.previous_position = g.position;
        });
        hub.guests.update(3, |g| g.sent_chunks.insert((0, 0)));
        a_snowball_breaks(&mut hub);
        assert_eq!(
            [seen(&near), seen(&far), seen(&last)],
            [ALL.to_vec(), Vec::new(), ALL.to_vec()],
            "{kind:?}"
        );
    }
}
