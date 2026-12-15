mod common;

use std::time::Duration;

use common::{Client, play};
use game::geom::{facing, yaw_toward};
use game::rules::COUNTDOWN_SECS;
use game::{Event, LobbyConfig, Phase, PlayerId, Replica, Role, Vec2};

const FORWARD: Vec2 = Vec2::new(1.0, 0.0);
/// Long enough to count down to the round and see it start.
const TO_ROUND: u64 = COUNTDOWN_SECS as u64 + 5;

fn config(players: u8, hide_secs: u8, seek_secs: u16) -> LobbyConfig {
    LobbyConfig {
        players,
        seed: Some(7),
        hide_secs,
        seek_secs,
        ..LobbyConfig::default()
    }
}

fn got(c: &Client, want: impl Fn(&Event) -> bool) -> bool {
    c.events.iter().any(want)
}

/// Where `viewer` last saw `id`, from the room's snapshots.
fn seen(viewer: &Client, id: PlayerId) -> Option<Vec2> {
    let view = viewer.view();
    view.others.iter().find(|a| a.id == id).map(|a| a.body.pos)
}

async fn host_starts(a: &mut Client, config: LobbyConfig) {
    a.send(&Replica::configure(config)).await;
    a.send(&Replica::start()).await;
}

#[tokio::test]
async fn santa_and_two_hiders_play_a_round_to_the_end() {
    let server = common::start_lingering(Duration::from_millis(200)).await;
    let mut clients = [
        Client::connect(server.addr(), "host").await,
        Client::connect(server.addr(), "a").await,
        Client::connect(server.addr(), "b").await,
    ];
    host_starts(&mut clients[0], config(4, 3, 2)).await;

    let mut all: Vec<&mut Client> = clients.iter_mut().collect();
    play(&mut all, TO_ROUND, |cs| {
        cs.iter()
            .all(|c| got(c, |e| *e == Event::RoundStart) && c.view().me.is_some())
    })
    .await;
    let mut hiders = clients
        .iter_mut()
        .filter(|c| c.view().me.is_some_and(|m| m.role == Role::Hider));
    let (Some(a), Some(b)) = (hiders.next(), hiders.next()) else {
        panic!("one Santa among four players leaves two humans hiding");
    };
    let (ida, idb) = (a.rep.you(), b.rep.you());
    play(&mut [&mut *a, &mut *b], 5, |cs| {
        seen(cs[0], idb).is_some() && seen(cs[1], ida).is_some()
    })
    .await;
    let (va, vb) = (a.view(), b.view());
    assert!(va.world.is_some());
    assert_eq!(va.world, vb.world, "both clients got the same world");
    assert!(
        [&va, &vb]
            .iter()
            .all(|v| v.me.is_some_and(|m| m.role == Role::Hider)),
        "two hiders see each other"
    );
    assert!(matches!(vb.phase, Phase::Hiding { .. }));
    let a_before = seen(b, ida).unwrap();
    let world = va.world.unwrap();
    let yaw = (0..16)
        .map(|i| i as f32 * std::f32::consts::TAU / 16.0)
        .find(|&yaw| world.ray_clear(a_before, a_before + facing(yaw) * 4.0, 0.01))
        .expect("an open heading");
    drop((va, vb));

    let b_before = seen(a, idb).unwrap();
    let mut ticks = 0;
    play(&mut [&mut *a, &mut *b], 5, |cs| {
        ticks += 1;
        if ticks <= 15 {
            cs[0].input(FORWARD, yaw);
        }
        ticks == 20
    })
    .await;
    assert!(matches!(b.view().phase, Phase::Hiding { .. }));
    let moved = seen(b, ida).unwrap().distance(a_before);
    assert!(moved > 1.0, "a's inputs moved a in b's snapshots: {moved}");
    assert_eq!(
        seen(a, idb).unwrap(),
        b_before,
        "b sent nothing and stayed put"
    );

    play(&mut [&mut *a, &mut *b], 10, |cs| {
        cs.iter().all(|c| got(c, |e| matches!(e, Event::RoundEnd)))
    })
    .await;

    assert_eq!(server.rooms().live_count(), 1);
    drop(clients);
    common::eventually(|| server.rooms().live_count() == 0).await;
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_sleigh_flies_over_the_room_and_catches_a_hider_where_it_lands() {
    let server = common::start().await;
    let mut a = Client::connect(server.addr(), "a").await;
    let mut b = Client::connect(server.addr(), "b").await;
    // Seed 7 stands the hider in the open, with clear air between it and
    // the sleigh once the sleigh is up and goes round the tree.
    host_starts(&mut a, config(2, 3, 60)).await;

    play(&mut [&mut a, &mut b], TO_ROUND, |cs| {
        cs.iter().all(|c| c.view().me.is_some())
    })
    .await;
    let a_seeks = a.view().me.is_some_and(|m| m.role == Role::Seeker);
    let (s, h) = if a_seeks {
        (&mut a, &mut b)
    } else {
        (&mut b, &mut a)
    };
    let (sid, hid) = (s.rep.you(), h.rep.you());

    // The hider stands still. The sleigh climbs to the top of its flight,
    // flies there by way of a point beside the tree if the tree is in the
    // way, and lets go over the hider to glide down onto it.
    let mut way: Option<Vec2> = None;
    play(&mut [&mut *s, &mut *h], 60, |cs| {
        let sv = cs[0].view();
        let seeking = matches!(sv.phase, Phase::Seeking { .. });
        let me = sv.me.unwrap().body;
        let hider = sv.others.iter().find(|o| o.id == hid).map(|o| o.body.pos);
        let steer = hider.filter(|_| seeking).map(|target| {
            let w = *way.get_or_insert_with(|| {
                let mid = (me.pos + target) * 0.5;
                let side = Vec2::new(me.pos.y - target.y, target.x - me.pos.x).normalize_or_zero();
                if mid.length() < 6.0 { side * 8.0 } else { mid }
            });
            let high = me.y > sv.tuning.sleigh_top - 1.0;
            let goal = if me.pos.distance(w) > 1.0 && w != target {
                w
            } else {
                way = Some(target);
                target
            };
            let to = goal - me.pos;
            let over = goal == target && to.length() < 0.6;
            let mv = if high && !over { FORWARD } else { Vec2::ZERO };
            (mv, yaw_toward(to), !over)
        });
        if let Some((mv, yaw, jump)) = steer {
            cs[0].input_jump(mv, yaw, jump);
        }
        cs.iter().all(|c| got(c, |e| matches!(e, Event::RoundEnd)))
    })
    .await;

    for c in [&a, &b] {
        let caught = Event::Caught {
            hider: hid,
            by: sid,
        };
        assert!(c.events.contains(&caught), "{:?}", c.events);
        assert!(c.events.contains(&Event::RoundEnd));
        let top = c.view().standings.first().map(|s| (s.rank, s.avatar.id));
        assert_eq!(top, Some((1, sid)), "Santa's catch ranks Santa first");
    }
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_solo_player_who_reloads_mid_round_gets_the_same_round_back() {
    let server = common::start().await;
    let mut a = Client::connect(server.addr(), "a").await;
    let id = a.rep.you();
    host_starts(&mut a, config(2, 30, 60)).await;
    play(&mut [&mut a], TO_ROUND, |cs| {
        got(cs[0], |e| *e == Event::RoundStart) && cs[0].view().me.is_some()
    })
    .await;
    let world = a.view().world.cloned();
    drop(a);

    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(server.rooms().live_count(), 1, "the empty room lingers");

    let mut back = Client::connect_as(server.addr(), "a", Some(id)).await;
    assert_eq!(back.rep.you(), id);
    play(&mut [&mut back], 5, |cs| {
        got(cs[0], |e| *e == Event::RoundStart) && cs[0].view().me.is_some()
    })
    .await;
    let view = back.view();
    assert!(
        matches!(view.phase, Phase::Hiding { .. }),
        "{:?}",
        view.phase
    );
    assert_eq!(view.world.cloned(), world, "the same round, not a new one");
    drop(view);
    server.shutdown().await.unwrap();
}
