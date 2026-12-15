use std::collections::VecDeque;

use game::{
    Body, ConnId, Event, LobbyConfig, Phase, PlayerId, Replica, Role, Room, Step, To, Vec2,
};

const ME: ConnId = ConnId(1);
const TICK_MS: f64 = 50.0;

/// One client against one room over a link with `latency` ticks each way.
/// Each tick: deliver due uplink frames, tick the room, deliver due downlink
/// frames, then the client produces its input.
struct Link {
    room: Room,
    client: Option<Replica>,
    latency: u32,
    now: u32,
    up: VecDeque<(u32, Vec<u8>)>,
    down: VecDeque<(u32, Vec<u8>)>,
    events: Vec<Event>,
}

impl Link {
    fn new(seed: u64, latency: u32) -> Link {
        Link {
            room: Room::new(seed),
            client: None,
            latency,
            now: 0,
            up: VecDeque::new(),
            down: VecDeque::new(),
            events: Vec::new(),
        }
    }

    fn downlink(&mut self, step: Step) {
        for (to, frame) in step.send {
            assert!(matches!(to, To::All | To::One(ME)));
            self.down
                .push_back((self.now + self.latency, frame.as_bytes().to_vec()));
        }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        self.up.push_back((self.now + self.latency, bytes));
    }

    /// Joins with `hello`: a `Create` numbers the human from the room's
    /// seed.
    fn open_with(&mut self, hello: &game::Frame) {
        let step = self.room.join(ME, hello.as_bytes()).unwrap();
        self.downlink(step);
    }

    /// Advances one tick: uplink, room tick, downlink.
    fn tick(&mut self) {
        self.now += 1;
        while self.up.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, bytes) = self.up.pop_front().unwrap();
            let step = self.room.frame(ME, &bytes).unwrap();
            self.downlink(step);
        }
        let step = self.room.tick();
        self.downlink(step);
        let now_ms = f64::from(self.now) * TICK_MS;
        while self.down.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, bytes) = self.down.pop_front().unwrap();
            match &mut self.client {
                None => self.client = Some(Replica::new(&bytes).unwrap()),
                Some(c) => self.events.extend(c.receive(&bytes, now_ms).unwrap()),
            }
        }
    }

    fn client(&mut self) -> &mut Replica {
        self.client.as_mut().expect("welcomed")
    }

    fn me_on_server(&self, me: PlayerId) -> Body {
        let avatars = self.room.avatars();
        avatars.iter().find(|a| a.id == me).unwrap().body
    }

    fn predicted(&self) -> Body {
        let c = self.client.as_ref().unwrap();
        c.view(f64::from(self.now) * TICK_MS).me.unwrap().body
    }
}

/// A room where the one human is the seeker against one bot, already in
/// the seek phase as the client sees it, so nothing can freeze the human.
fn seeking(latency: u32) -> (Link, PlayerId) {
    seeking_at(latency, 50)
}

/// `seeking`, with the lobby's ease at `ease`.
fn seeking_at(latency: u32, ease: u8) -> (Link, PlayerId) {
    seeking_as(latency, ease, |m| m.role == Role::Seeker)
        .expect("a seed that makes the human the seeker")
}

/// A two-player round seeking, from the first room and lobby seeds that
/// give the human an avatar `want` accepts.
fn seeking_as(
    latency: u32,
    ease: u8,
    want: impl Fn(&game::AvatarView) -> bool,
) -> Option<(Link, PlayerId)> {
    for room in 1..60 {
        for seed in 0..16 {
            let mut link = Link::new(room, latency);
            link.open_with(&Replica::create("me"));
            for _ in 0..=latency * 2 {
                link.tick();
            }
            let config = LobbyConfig {
                players: 2,
                seed: Some(seed),
                hide_secs: 1,
                seek_secs: 120,
                ease,
                ..LobbyConfig::default()
            };
            link.send(Replica::configure(config).as_bytes().to_vec());
            link.send(Replica::start().as_bytes().to_vec());
            for _ in 0..game::rules::secs(game::rules::COUNTDOWN_SECS) + 60 {
                link.tick();
            }
            let me = link.client().you();
            let now = f64::from(link.now) * TICK_MS;
            let view = link.client().view(now);
            assert!(
                matches!(view.phase, Phase::Seeking { .. }),
                "{:?}",
                view.phase
            );
            if view.me.as_ref().is_some_and(&want) {
                assert!(link.events.contains(&Event::RoundStart));
                return Some((link, me));
            }
        }
    }
    None
}

/// The input for client tick `k`: forward with a slowly sweeping yaw, so
/// the path turns and slides along furniture, jumping now and then.
fn steer(k: u32) -> (Vec2, f32, bool) {
    (Vec2::new(1.0, 0.3), k as f32 * 0.07, k % 25 < 2)
}

#[test]
fn prediction_matches_the_server_exactly_under_100_ms_latency() {
    for ease in [50, 100, 0] {
        predicts_exactly(ease);
    }
}

fn predicts_exactly(ease: u8) {
    let latency = 2;
    let (link, me) = seeking_at(latency, ease);
    drives_exactly(link, me, latency, |_| None, &format!("ease {ease}"));
}

#[test]
fn prediction_matches_the_server_for_hiders_that_run_bounce_and_fly() {
    use game::Costume;
    for costume in [Costume::PolarBear, Costume::MarchingBand, Costume::Angel] {
        let latency = 2;
        let (link, me) = seeking_as(latency, 100, |m| {
            m.role == Role::Hider && m.costume == costume
        })
        .expect("a seed that dresses the human so");
        // An angel climbs a while, glides, then dives.
        let climb = |k: u32| match k {
            20..40 => Some(1.0),
            70..80 => Some(-1.0),
            _ => None,
        };
        drives_exactly(link, me, latency, climb, &format!("{costume:?}"));
    }
}

/// Steers `me` 120 ticks and checks every predicted body against the
/// server's, then that both settle together.
fn drives_exactly(
    mut link: Link,
    me: PlayerId,
    latency: u32,
    climb: impl Fn(u32) -> Option<f32>,
    what: &str,
) {
    let mut predicted_after: Vec<(u32, Body)> = Vec::new();
    let mut server_at: Vec<(u32, Body)> = Vec::new();
    for k in 0..120 {
        let (mv, yaw, jump) = steer(k);
        let frame = link
            .client()
            .input(mv, yaw, jump, climb(k))
            .expect("an avatar to drive");
        link.send(frame.as_bytes().to_vec());
        predicted_after.push((link.now, link.predicted()));
        link.tick();
        server_at.push((link.now, link.me_on_server(me)));
    }
    let start = predicted_after[0].1.pos;
    let farthest = predicted_after
        .iter()
        .map(|(_, b)| b.pos.distance(start))
        .fold(0.0, f32::max);
    assert!(farthest > 4.0, "{what}: the avatar travelled {farthest}");
    assert!(
        predicted_after.iter().any(|(_, b)| b.y > 0.5),
        "{what}: the avatar left the ground"
    );

    // Input sent at client tick t reaches the room `latency` ticks later and
    // is consumed by that tick.
    let mut compared = 0;
    for &(sent, predicted) in &predicted_after {
        let consumed = sent + latency;
        if let Some(&(_, server)) = server_at.iter().find(|(t, _)| *t == consumed) {
            assert_eq!(predicted, server, "{what}: input sent at {sent}");
            compared += 1;
        }
    }
    assert_eq!(
        compared,
        121 - latency as usize,
        "every consumed input was checked"
    );

    for _ in 0..latency * 2 + 1 {
        let frame = link.client().input(Vec2::ZERO, 0.0, false, None).unwrap();
        link.send(frame.as_bytes().to_vec());
        link.tick();
    }
    assert_eq!(link.predicted(), link.me_on_server(me), "{what}: settled");
}

#[test]
fn prediction_reconverges_after_a_lost_input() {
    let latency = 2;
    let (mut link, me) = seeking(latency);
    for k in 0..60 {
        let (mv, yaw, jump) = steer(k);
        let frame = link.client().input(mv, yaw, jump, None).unwrap();
        if k != 20 {
            link.send(frame.as_bytes().to_vec());
        }
        link.tick();
    }
    for _ in 0..10 {
        let frame = link.client().input(Vec2::ZERO, 0.0, false, None).unwrap();
        link.send(frame.as_bytes().to_vec());
        link.tick();
    }
    let gap = link.predicted().pos.distance(link.me_on_server(me).pos);
    assert!(gap < 1e-4, "prediction is {gap} from the server after acks");
}

#[test]
fn others_render_interpolated_and_the_hud_counts_hiders() {
    let (mut link, _) = seeking(1);
    let mut seen = Vec::new();
    for _ in 0..20 {
        link.tick();
        let now = f64::from(link.now) * TICK_MS;
        let client = link.client.as_ref().unwrap();
        let view = client.view(now);
        assert_eq!(view.others.len(), 1, "the bot hider");
        assert_eq!(view.others[0].role, Role::Hider);
        assert_eq!(view.hiders_left, 1);
        assert!(view.seconds_left > 100.0 && view.seconds_left <= 120.0);
        assert!(view.world.is_some());
        assert!(!view.blind());
        seen.push(view.others[0].body.pos);
        let half = client.view(now + 25.0).others[0].body.pos;
        let next = client.view(now + 50.0).others[0].body.pos;
        let mid = view.others[0].body.pos.lerp(next, 0.5);
        assert!(half.distance(mid) < 1e-3, "half a tick later is halfway");
    }
}

#[test]
fn while_paused_the_client_predicts_no_move_and_its_clock_stands() {
    let latency = 2;
    let (mut link, me) = seeking(latency);
    link.send(Replica::pause(true).as_bytes().to_vec());
    for _ in 0..=latency * 2 {
        link.tick();
    }
    assert!(link.events.contains(&Event::Paused(true)));
    let at = link.predicted();
    let left = |link: &Link, ms: f64| {
        let now = f64::from(link.now) * TICK_MS + ms;
        link.client.as_ref().unwrap().view(now).seconds_left
    };
    let held = left(&link, 0.0);
    for k in 0..40 {
        let (mv, yaw, jump) = steer(k);
        let frame = link.client().input(mv, yaw, jump, None).unwrap();
        link.send(frame.as_bytes().to_vec());
        link.tick();
        assert_eq!(link.predicted().pos, at.pos, "the sleigh holds still");
        assert_eq!(left(&link, 0.0), held, "the clock stands");
        assert_eq!(left(&link, 30.0), held, "even between ticks");
    }
    assert!(link.client().view(0.0).paused);
    assert_eq!(link.me_on_server(me).pos, at.pos);
}

#[test]
fn the_standings_rank_everyone_in_the_round_including_you() {
    let (mut link, me) = seeking(1);
    link.tick();
    let now = f64::from(link.now) * TICK_MS;
    let view = link.client().view(now);
    let ranked: Vec<(PlayerId, u8, u32)> = view
        .standings
        .iter()
        .map(|s| (s.avatar.id, s.rank, s.avatar.score.points()))
        .collect();
    assert_eq!(ranked.len(), 2, "Santa and the bot hider");
    assert!(ranked.iter().any(|&(id, ..)| id == me));
    assert!(
        ranked
            .iter()
            .all(|&(_, rank, points)| rank == 1 && points == 0),
        "nobody has scored yet, so everyone ties first: {ranked:?}"
    );
}
