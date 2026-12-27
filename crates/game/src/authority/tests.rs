use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::model::Difficulty;
use crate::rules::{MAX_HUMANS, santas};

/// A room plus the sockets the shell would hold. Decodes what the room
/// actually sent, so filtering is observed on the wire.
struct Net {
    room: Room,
    open: BTreeSet<ConnId>,
    inbox: BTreeMap<ConnId, Vec<ServerMsg>>,
    /// Every frame in send order, for determinism checks.
    log: Vec<(To, Vec<u8>)>,
}

impl Net {
    fn new(seed: u64) -> Net {
        Net {
            room: Room::new(seed),
            open: BTreeSet::new(),
            inbox: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    fn apply(&mut self, step: Step) {
        for (to, frame) in step.send {
            let targets: Vec<ConnId> = match to {
                To::One(c) => vec![c],
                To::All => self.open.iter().copied().collect(),
            };
            for c in targets {
                let msg = wire::decode(frame.as_bytes()).expect("room frames decode");
                self.inbox.entry(c).or_default().push(msg);
            }
            self.log.push((to, frame.0));
        }
        for c in step.close {
            self.open.remove(&c);
        }
    }

    fn join(&mut self, conn: u64, resume: Option<PlayerId>) -> PlayerId {
        let conn = ConnId(conn);
        self.open.insert(conn);
        let hello = wire::encode(&ClientMsg::Hello {
            name: format!("c{}", conn.0),
            resume,
        });
        let step = self.room.join(conn, &hello).expect("hello accepted");
        self.apply(step);
        let inbox = self.inbox.get(&conn).map(Vec::as_slice).unwrap_or_default();
        let you = inbox.iter().rev().find_map(|m| match m {
            ServerMsg::Welcome { you, .. } => Some(*you),
            _ => None,
        });
        you.expect("a welcome")
    }

    fn send(&mut self, conn: u64, msg: &ClientMsg) {
        let step = self
            .room
            .frame(ConnId(conn), &wire::encode(msg))
            .expect("frame accepted");
        self.apply(step);
    }

    fn leave(&mut self, conn: u64) {
        self.open.remove(&ConnId(conn));
        let step = self.room.leave(ConnId(conn));
        self.apply(step);
    }

    fn tick(&mut self) {
        let step = self.room.tick();
        self.apply(step);
    }

    fn ticks(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn take(&mut self, conn: u64) -> Vec<ServerMsg> {
        self.inbox.remove(&ConnId(conn)).unwrap_or_default()
    }

    fn configure(&mut self, conn: u64, config: LobbyConfig) {
        self.send(conn, &ClientMsg::Configure(config));
    }

    fn seeker(&self) -> PlayerId {
        let a = self.room.avatars();
        a.iter()
            .find(|a| a.role == Role::Seeker)
            .expect("a seeker")
            .id
    }

    /// Start, then the countdown out to the round's first tick.
    fn start(&mut self, conn: u64) {
        self.send(conn, &ClientMsg::Start);
        assert!(matches!(self.room.phase(), Phase::Starting { .. }));
        self.ticks(secs(COUNTDOWN_SECS));
    }

    fn tick_until(&mut self, limit: u32, done: impl Fn(Phase) -> bool) {
        for _ in 0..limit {
            if done(self.room.phase()) {
                return;
            }
            self.tick();
        }
        panic!("phase never arrived, at {:?}", self.room.phase());
    }
}

fn config(players: u8) -> LobbyConfig {
    LobbyConfig {
        players,
        seed: Some(7),
        hide_secs: 3,
        seek_secs: 30,
        difficulty: Difficulty::Medium,
        ..LobbyConfig::default()
    }
}

fn refusals(msgs: &[ServerMsg]) -> Vec<Refusal> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Refused(r) => Some(*r),
            _ => None,
        })
        .collect()
}

fn round_starts(msgs: &[ServerMsg]) -> usize {
    msgs.iter()
        .filter(|m| matches!(m, ServerMsg::RoundStart { .. }))
        .count()
}

fn round_ends(msgs: &[ServerMsg]) -> usize {
    msgs.iter()
        .filter(|m| matches!(m, ServerMsg::RoundEnd))
        .count()
}

fn last_roster(msgs: &[ServerMsg]) -> (Option<PlayerId>, Vec<Member>) {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Roster { host, roster, .. } | ServerMsg::Welcome { host, roster, .. } => {
                Some((*host, roster.clone()))
            }
            _ => None,
        })
        .expect("a roster")
}

fn last_snapshot(msgs: &[ServerMsg]) -> (Phase, Tick, Vec<AvatarState>) {
    msgs.iter()
        .rev()
        .find_map(|m| match m {
            ServerMsg::Snapshot {
                phase,
                ack,
                avatars,
                ..
            } => Some((*phase, *ack, avatars.clone())),
            _ => None,
        })
        .expect("a snapshot")
}

#[test]
fn only_the_host_may_configure_and_start() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.join(2, None);
    assert_eq!(net.room.host(), Some(a));

    net.configure(2, config(3));
    net.send(2, &ClientMsg::Start);
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost, Refusal::NotHost]);
    assert_eq!(net.room.config(), LobbyConfig::default());
    assert_eq!(net.room.phase(), Phase::Lobby);

    net.configure(1, config(3));
    assert_eq!(net.room.config(), config(3));
    net.start(1);
    assert!(refusals(&net.take(1)).is_empty());
    assert_eq!(
        round_starts(&net.take(2)),
        1,
        "the guest sees the round start"
    );
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));

    net.configure(1, config(4));
    assert_eq!(refusals(&net.take(1)), [Refusal::NotInLobby]);
}

#[test]
fn the_room_takes_two_to_max_players_and_starts_with_only_the_host() {
    let mut net = Net::new(1);
    net.join(1, None);
    for bad in [0, 1, MAX_PLAYERS + 1, u8::MAX] {
        net.configure(1, config(bad));
        assert_eq!(refusals(&net.take(1)), [Refusal::BadConfig], "{bad}");
    }
    for ok in [MAX_PLAYERS, 2, 10] {
        net.configure(1, config(ok));
        assert!(refusals(&net.take(1)).is_empty(), "{ok}");
        assert_eq!(net.room.config().players, ok);
    }
    net.start(1);
    assert!(refusals(&net.take(1)).is_empty());
    let avatars = net.room.avatars();
    assert_eq!(avatars.len(), 10, "nine bots fill the round");
    let roster = net.room.roster();
    let bots = roster.iter().filter(|m| m.control == Control::Bot).count();
    assert_eq!(bots, 9);
}

#[test]
fn start_counts_down_and_everyone_in_the_lobby_sees_it() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    net.configure(1, config(4));
    net.take(2);
    net.send(1, &ClientMsg::Start);
    let until = net.room.now().plus(secs(COUNTDOWN_SECS));
    assert_eq!(net.room.phase(), Phase::Starting { until });
    net.tick();
    let (phase, _, avatars) = last_snapshot(&net.take(2));
    assert_eq!(phase, Phase::Starting { until }, "the guest sees it");
    assert!(avatars.is_empty());

    net.configure(1, config(5));
    net.send(1, &ClientMsg::Start);
    assert_eq!(
        refusals(&net.take(1)),
        [Refusal::NotInLobby, Refusal::NotInLobby],
        "settings and Start are closed while counting down"
    );
    net.tick_until(secs(COUNTDOWN_SECS), |p| {
        !matches!(p, Phase::Starting { .. })
    });
    assert_eq!(net.room.now(), until, "five seconds, to the tick");
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    assert_eq!(round_starts(&net.take(2)), 1);
}

#[test]
fn a_human_who_joins_during_the_countdown_plays_and_the_bots_fill_the_rest() {
    let mut room = Room::new(3);
    let send = |room: &mut Room, conn, frame: crate::Frame| {
        room.frame(ConnId(conn), frame.as_bytes()).unwrap()
    };
    room.join(ConnId(1), crate::Replica::create("Ann").as_bytes())
        .unwrap();
    send(&mut room, 1, crate::Replica::configure(config(5)));
    send(&mut room, 1, crate::Replica::start());
    room.tick();
    assert_eq!(room.summary().stage, rooms::Stage::Lobby, "still joinable");
    let step = room
        .join(ConnId(2), crate::Replica::join("Ben").as_bytes())
        .unwrap();
    let welcomed = step.send.iter().any(|(to, f)| {
        *to == To::One(ConnId(2))
            && matches!(wire::decode(f.as_bytes()), Ok(ServerMsg::Welcome { .. }))
    });
    assert!(welcomed, "a joiner during the countdown gets in");
    let ben = room.roster()[1].id;
    for _ in 0..secs(COUNTDOWN_SECS) {
        room.tick();
    }
    assert!(matches!(room.phase(), Phase::Hiding { .. }));
    let avatars = room.avatars();
    assert_eq!(avatars.len(), 5);
    assert!(avatars.iter().any(|a| a.id == ben), "Ben plays");
    let bots = room
        .roster()
        .iter()
        .filter(|m| m.control == Control::Bot)
        .count();
    assert_eq!(bots, 3, "five players less two humans");
}

#[test]
fn joining_past_the_players_is_refused_even_while_counting_down() {
    let mut room = Room::new(3);
    room.join(ConnId(1), crate::Replica::create("Ann").as_bytes())
        .unwrap();
    room.frame(ConnId(1), crate::Replica::configure(config(2)).as_bytes())
        .unwrap();
    room.frame(ConnId(1), crate::Replica::start().as_bytes())
        .unwrap();
    room.join(ConnId(2), crate::Replica::join("Ben").as_bytes())
        .unwrap();
    let step = room
        .join(ConnId(3), crate::Replica::join("Cat").as_bytes())
        .unwrap();
    assert_eq!(step.close, [ConnId(3)]);
    assert!(rooms::is_unavailable(step.send[0].1.as_bytes()));
    assert_eq!(room.summary().players, 2);
}

#[test]
fn a_host_who_leaves_mid_countdown_hands_it_on_and_the_round_still_starts() {
    let mut net = Net::new(1);
    net.join(1, None);
    let b = net.join(2, None);
    net.configure(1, config(3));
    net.send(1, &ClientMsg::Start);
    net.send(1, &ClientMsg::Leave);
    assert_eq!(net.room.host(), Some(b));
    net.tick_until(secs(COUNTDOWN_SECS) + 1, |p| {
        matches!(p, Phase::Hiding { .. })
    });
    let avatars = net.room.avatars();
    assert_eq!(avatars.len(), 3);
    assert!(avatars.iter().any(|a| a.id == b));

    let mut net = Net::new(1);
    net.join(1, None);
    net.send(1, &ClientMsg::Start);
    net.leave(1);
    net.ticks(secs(COUNTDOWN_SECS));
    assert_eq!(net.room.phase(), Phase::Lobby, "no one left to play");
}

#[test]
fn the_host_may_call_off_the_countdown() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.send(1, &ClientMsg::Start);
    net.send(1, &ClientMsg::ToLobby);
    assert_eq!(net.room.phase(), Phase::Lobby);
    net.ticks(secs(COUNTDOWN_SECS) * 2);
    assert_eq!(net.room.phase(), Phase::Lobby);
    assert_eq!(round_starts(&net.take(1)), 0);
}
#[test]
fn the_room_takes_an_ease_in_range_and_runs_the_round_it_draws() {
    let mut net = Net::new(1);
    net.join(1, None);
    let bad = LobbyConfig {
        ease: rules::MAX_EASE + 1,
        ..config(2)
    };
    net.configure(1, bad);
    assert_eq!(refusals(&net.take(1)), [Refusal::BadConfig]);
    let tilted = LobbyConfig {
        ease: 0,
        ..config(2)
    };
    net.configure(1, tilted);
    assert!(refusals(&net.take(1)).is_empty());
    net.start(1);
    let santas = rules::santas(2, tilted.difficulty);
    let tuning = round(&mut net).tuning;
    assert_eq!(
        tuning,
        Tuning::at([0; rules::KNOBS], santas, tilted.difficulty),
        "the round runs it"
    );
    assert_eq!(
        round(&mut net).world.houses.len(),
        1,
        "one house at Santa's end"
    );
    let sent = net.take(1).into_iter().find_map(|m| match m {
        ServerMsg::RoundStart { tuning, .. } => Some(tuning),
        _ => None,
    });
    assert_eq!(sent, Some(tuning), "and tells the players");
}

/// Runs one human (standing still) with seven bots until the first round
/// ends. Returns the net, holding every frame sent.
/// Hands the human Santa's sleigh to a seeker bot, for rounds that run
/// with no one at the keys.
fn bot_santa(net: &mut Net) {
    for a in round(net).avatars.values_mut() {
        if a.state.role == Role::Seeker {
            a.driver = Driver::Bot(Box::new(Brain::new(Role::Seeker, Difficulty::Medium)));
        }
    }
}

fn headless_round(seed: u64) -> Net {
    let mut net = Net::new(99);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            seed: Some(seed),
            // Spawns are spread out, so the bot seeker needs time to search.
            seek_secs: 120,
            ..config(8)
        },
    );
    net.start(1);
    bot_santa(&mut net);
    net.tick_until(20 * 150, |p| matches!(p, Phase::Results { .. }));
    net
}

#[test]
fn santa_is_drawn_from_humans_and_bots_alike_over_rounds() {
    let mut net = Net::new(99);
    let a = net.join(1, None);
    let b = net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            seed: None,
            ..config(7)
        },
    );
    let (mut human, mut bot) = (false, false);
    for _ in 0..12 {
        net.start(1);
        let seekers: Vec<PlayerId> = net
            .room
            .avatars()
            .iter()
            .filter(|x| x.role == Role::Seeker)
            .map(|x| x.id)
            .collect();
        assert_eq!(seekers.len(), 1, "seven players at Medium, one Santa");
        human |= seekers.iter().any(|id| [a, b].contains(id));
        bot |= seekers.iter().any(|id| ![a, b].contains(id));
        net.send(1, &ClientMsg::ToLobby);
    }
    assert!(human && bot, "human {human} bot {bot}");
}
#[test]
fn one_human_and_seven_bots_finish_a_round_and_every_feat_is_scored() {
    let mut caught = 0;
    for seed in 0..4 {
        let mut net = headless_round(seed);
        let msgs = net.take(1);
        assert_eq!(round_ends(&msgs), 1, "seed {seed}: one RoundEnd");
        let count = |f: fn(&ServerMsg) -> bool| msgs.iter().filter(|m| f(m)).count();
        let (_, _, avatars) = last_snapshot(&msgs);
        let total = |f: fn(Score) -> u16| {
            avatars
                .iter()
                .map(|a| usize::from(f(a.score)))
                .sum::<usize>()
        };
        assert_eq!(
            total(|s| s.catches),
            count(|m| matches!(m, ServerMsg::Caught { .. })),
            "seed {seed}: catches"
        );
        assert_eq!(
            total(|s| s.rescues),
            count(|m| matches!(m, ServerMsg::Thawed { hider, by } if hider != by)),
            "seed {seed}: rescues, not thawing out"
        );
        assert_eq!(
            total(|s| s.gifts),
            count(|m| matches!(m, ServerMsg::Delivered { .. })),
            "seed {seed}: gifts"
        );
        caught += count(|m| matches!(m, ServerMsg::Caught { .. }));

        net.ticks(RESULTS_TICKS);
        assert!(
            matches!(net.room.phase(), Phase::Hiding { .. }),
            "seed {seed}: next round"
        );
        assert_eq!(round_starts(&net.take(1)), 1);
    }
    assert!(
        caught > 0,
        "bots catch people in at least one of the rounds"
    );
}

#[test]
fn the_same_seed_replays_the_same_frames() {
    let a = headless_round(3);
    let b = headless_round(3);
    assert!(a.log == b.log, "frame streams differ");
    let c = headless_round(4);
    assert!(a.log != c.log, "a different seed plays differently");
}

fn seekers(places: &[Place]) -> Vec<PlayerId> {
    places
        .iter()
        .filter(|p| p.role == Role::Seeker)
        .map(|p| p.id)
        .collect()
}

fn ids(from: u32, n: u32) -> Vec<PlayerId> {
    (from..from + n).map(PlayerId).collect()
}

#[test]
fn seat_draws_exactly_the_santas_and_always_leaves_a_hider() {
    let world = World::open();
    for n in 2..12 {
        for santas in 0..=12u8 {
            let places = seat(
                &ids(1, n),
                santas,
                &BTreeMap::new(),
                &mut Rng::new(u64::from(n)),
                &world,
            );
            let k = seekers(&places).len();
            let want = usize::from(santas).clamp(1, n as usize - 1);
            assert_eq!(k, want, "{n} players, {santas} santas");
            let mut seated: Vec<PlayerId> = places.iter().map(|p| p.id).collect();
            seated.sort();
            assert_eq!(seated, ids(1, n), "everyone has one seat");
        }
    }
}

#[test]
fn seat_draws_humans_and_bots_alike_and_the_same_seed_draws_the_same() {
    let world = World::open();
    let (humans, bots) = (ids(1, 2), ids(10, 4));
    let players: Vec<PlayerId> = humans.iter().chain(&bots).copied().collect();
    let draw = |seed| {
        seekers(&seat(
            &players,
            2,
            &BTreeMap::new(),
            &mut Rng::new(seed),
            &world,
        ))
    };
    let mut ever = BTreeSet::new();
    for seed in 0..30 {
        assert_eq!(draw(seed), draw(seed), "seed {seed}");
        ever.extend(draw(seed));
    }
    assert!(humans.iter().any(|h| ever.contains(h)), "a human was Santa");
    assert!(bots.iter().any(|b| ever.contains(b)), "a bot was Santa");
    assert_eq!(ever.len(), players.len(), "every seat comes up");
}

#[test]
fn seat_keeps_a_wished_role_and_still_draws_the_rest() {
    let world = World::open();
    let players = ids(1, 6);
    let host = PlayerId(3);
    for seed in 0..30 {
        let role = |places: &[Place]| places.iter().find(|p| p.id == host).map(|p| p.role);
        let draw = |role| {
            let wants = BTreeMap::from([(host, role)]);
            seat(&players, 2, &wants, &mut Rng::new(seed), &world)
        };
        let as_santa = draw(Role::Seeker);
        assert_eq!(role(&as_santa), Some(Role::Seeker));
        assert_eq!(seekers(&as_santa).len(), 2);
        let as_hider = draw(Role::Hider);
        assert_eq!(role(&as_hider), Some(Role::Hider));
        assert_eq!(seekers(&as_hider).len(), 2);
    }
}

#[test]
fn more_wishing_for_santa_than_sleighs_draws_among_them_and_a_hider_always_hides() {
    let world = World::open();
    let players = ids(1, 6);
    let all = |role| {
        players
            .iter()
            .map(|&p| (p, role))
            .collect::<BTreeMap<_, _>>()
    };
    let keen = BTreeMap::from([(PlayerId(2), Role::Seeker), (PlayerId(5), Role::Seeker)]);
    let mut ever = BTreeSet::new();
    for seed in 0..30 {
        let places = seat(&players, 1, &keen, &mut Rng::new(seed), &world);
        let s = seekers(&places);
        assert_eq!(s.len(), 1);
        assert!(keen.contains_key(&s[0]), "seed {seed}: {s:?}");
        ever.extend(s);
        let places = seat(&players, 2, &all(Role::Seeker), &mut Rng::new(seed), &world);
        assert_eq!(seekers(&places).len(), 2, "no more Santas than drawn");
        let places = seat(&players, 2, &all(Role::Hider), &mut Rng::new(seed), &world);
        assert_eq!(seekers(&places).len(), 2, "someone must seek");
    }
    assert_eq!(ever.len(), 2, "either keen player may get the sleigh");
}

#[test]
fn a_player_plays_the_part_it_picked_every_round() {
    for (part, role, costume) in [
        (Part::Santa, Role::Seeker, None),
        (
            Part::Hider(Costume::Snowman),
            Role::Hider,
            Some(Costume::Snowman),
        ),
        (
            Part::Hider(Costume::Angel),
            Role::Hider,
            Some(Costume::Angel),
        ),
    ] {
        for seed in 0..8 {
            let mut net = Net::new(seed);
            net.join(1, None);
            let guest = net.join(2, None);
            net.send(2, &ClientMsg::Pick(Some(part)));
            let (_, roster) = last_roster(&net.take(1));
            let line = roster
                .iter()
                .find(|m| m.id == guest)
                .expect("on the roster");
            assert_eq!(line.plays, Some(part), "the room sees it");
            net.configure(
                1,
                LobbyConfig {
                    seed: Some(seed),
                    ..config(6)
                },
            );
            for _ in 0..2 {
                net.start(1);
                let me = round(&mut net).avatars[&guest].state;
                assert_eq!(me.role, role, "{part:?} seed {seed}");
                if let Some(c) = costume {
                    assert_eq!(me.costume, c);
                }
                net.send(1, &ClientMsg::ToLobby);
            }
        }
    }
}

#[test]
fn a_resumed_player_keeps_its_pick_and_may_clear_it() {
    let mut net = Net::new(3);
    net.join(1, None);
    let guest = net.join(2, None);
    let angel = Part::Hider(Costume::Angel);
    net.send(2, &ClientMsg::Pick(Some(angel)));
    net.leave(2);
    net.join(3, Some(guest));
    let plays = |net: &Net| {
        let r = net.room.roster();
        r.iter().find(|m| m.id == guest).and_then(|m| m.plays)
    };
    assert_eq!(plays(&net), Some(angel));
    net.send(3, &ClientMsg::Pick(None));
    assert_eq!(plays(&net), None);
}

#[test]
fn santas_take_the_first_spawns() {
    let world = World::generate(1);
    let places = seat(&ids(1, 6), 2, &BTreeMap::new(), &mut Rng::new(4), &world);
    for (i, p) in places.iter().enumerate() {
        assert_eq!(p.pos, world.spawns[i]);
        assert_eq!(p.role == Role::Seeker, i < 2);
    }
}

#[test]
fn the_room_seats_the_difficultys_share_of_santas() {
    for (players, difficulty) in [
        (10, Difficulty::Easy),
        (10, Difficulty::Hard),
        (3, Difficulty::Easy),
    ] {
        let mut net = Net::new(2);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                difficulty,
                ..config(players)
            },
        );
        net.start(1);
        let n = net
            .room
            .avatars()
            .iter()
            .filter(|a| a.role == Role::Seeker)
            .count();
        assert_eq!(
            n,
            usize::from(santas(players, difficulty)),
            "{players} {difficulty:?}"
        );
    }
}

#[test]
fn a_round_with_two_santas_plays_to_its_end_and_a_bot_santa_tags() {
    let mut bot_tags = 0;
    for seed in 0..4 {
        let mut net = Net::new(99);
        let me = net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                seed: Some(seed),
                difficulty: Difficulty::Easy,
                seek_secs: 120,
                ease: rules::MAX_EASE,
                ..config(6)
            },
        );
        net.start(1);
        let santas: Vec<PlayerId> = net
            .room
            .avatars()
            .iter()
            .filter(|a| a.role == Role::Seeker)
            .map(|a| a.id)
            .collect();
        assert_eq!(santas.len(), 2, "seed {seed}");
        let houses = net.room.world().map(|w| w.houses.len());
        assert_eq!(
            houses,
            Some(3),
            "seed {seed}: at full ease, one more house than Santas"
        );
        net.tick_until(20 * 150, |p| matches!(p, Phase::Results { .. }));
        let msgs = net.take(1);
        assert_eq!(round_ends(&msgs), 1, "seed {seed}: one RoundEnd");
        bot_tags += msgs
            .iter()
            .filter(
                |m| matches!(m, ServerMsg::Caught { by, .. } if *by != me && santas.contains(by)),
            )
            .count();
    }
    assert!(bot_tags > 0, "the bot Santa tags someone");
}

/// Two humans, so the seeker is always human. Long hide phase so only the
/// grace period can end the round.
fn two_humans() -> (Net, PlayerId, u64) {
    let mut net = Net::new(5);
    let a = net.join(1, None);
    net.join(2, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 60,
            ..config(2)
        },
    );
    net.start(1);
    let seeker = net.seeker();
    let conn = if seeker == a { 1 } else { 2 };
    (net, seeker, conn)
}

#[test]
fn a_disconnected_seeker_ends_the_round_after_the_grace_period() {
    let (mut net, _, conn) = two_humans();
    let other = 3 - conn;
    net.leave(conn);
    net.ticks(GRACE_TICKS - 1);
    assert!(
        matches!(net.room.phase(), Phase::Hiding { .. }),
        "still inside the grace period"
    );
    assert_eq!(round_ends(&net.take(other)), 0);
    net.tick();
    assert!(matches!(net.room.phase(), Phase::Results { .. }));
    assert_eq!(round_ends(&net.take(other)), 1);
}

#[test]
fn a_seeker_who_resumes_within_grace_keeps_the_round_going() {
    let (mut net, seeker, conn) = two_humans();
    net.leave(conn);
    net.ticks(GRACE_TICKS / 2);
    assert_eq!(net.join(10, Some(seeker)), seeker);
    let msgs = net.take(10);
    assert_eq!(round_starts(&msgs), 1, "a resumed client gets the world");
    net.ticks(GRACE_TICKS * 2);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    assert_eq!(net.seeker(), seeker);

    net.send(
        10,
        &ClientMsg::Input(Input {
            tick: Tick(1),
            mv: Vec2::new(1.0, 0.0),
            yaw: 0.0,
            jump: false,
            climb: None,
        }),
    );
    net.tick();
    assert_eq!(
        last_snapshot(&net.take(10)).1,
        Tick(1),
        "a restarted input counter is accepted"
    );
}

#[test]
fn resuming_over_an_open_socket_closes_it_and_its_late_leave_is_ignored() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    let step = net.room.join(
        ConnId(2),
        &wire::encode(&ClientMsg::Hello {
            name: "again".into(),
            resume: Some(a),
        }),
    );
    let step = step.unwrap();
    assert_eq!(step.close, [ConnId(1)]);
    net.open.insert(ConnId(2));
    net.apply(step);
    net.leave(1);
    let (host, roster) = last_roster(&net.take(2));
    assert_eq!(host, Some(a));
    assert_eq!(roster[0].link, Link::Online);
    assert_eq!(
        net.room
            .frame(ConnId(1), &wire::encode(&ClientMsg::Start))
            .err(),
        Some(WireError::Unexpected)
    );
    let hello = wire::encode(&ClientMsg::Hello {
        name: String::new(),
        resume: None,
    });
    assert_eq!(
        net.room.frame(ConnId(2), &hello).err(),
        Some(WireError::Unexpected)
    );
}

#[test]
fn a_resumed_hello_renames_the_player() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.leave(1);
    let step = net.room.join(
        ConnId(2),
        &wire::encode(&ClientMsg::Hello {
            name: "  Ada ".into(),
            resume: Some(a),
        }),
    );
    net.open.insert(ConnId(2));
    net.apply(step.unwrap());
    let (_, roster) = last_roster(&net.take(2));
    assert_eq!((roster[0].id, roster[0].name.as_str()), (a, "Ada"));
}

/// One human plus one bot, run into the seek phase with the human sending
/// `per_tick` identical inputs each tick. Returns the human's positions.
fn walk(per_tick: u32) -> Vec<Vec2> {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(2)
        },
    );
    net.start(1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let world = net.room.world().unwrap();
    let start = net
        .room
        .avatars()
        .iter()
        .find(|a| a.id == me)
        .unwrap()
        .body
        .pos;
    let yaw = (0..16)
        .map(|i| i as f32 * std::f32::consts::TAU / 16.0)
        .find(|&yaw| world.ray_clear(start, start + crate::geom::facing(yaw) * 4.0, 0.01))
        .expect("an open heading");
    let mut next = 1;
    let mut out = Vec::new();
    for _ in 0..40 {
        for _ in 0..per_tick {
            let input = Input {
                tick: Tick(next),
                mv: Vec2::new(1.0, 0.0),
                yaw,
                jump: false,
                climb: None,
            };
            net.send(1, &ClientMsg::Input(input));
            next += 1;
        }
        net.tick();
        let avatars = net.room.avatars();
        out.push(avatars.iter().find(|a| a.id == me).unwrap().body.pos);
    }
    out
}

#[test]
fn three_inputs_per_tick_move_no_farther_than_one() {
    let one = walk(1);
    let three = walk(3);
    assert_eq!(one, three, "same path tick for tick");
    assert!(one[0].distance(one[39]) > 2.0, "the avatar did move");
}

#[test]
fn one_jump_input_jumps_once_though_the_room_repeats_it() {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(2)
        },
    );
    net.start(1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let input = Input {
        tick: Tick(1),
        jump: true,
        ..Input::default()
    };
    net.send(1, &ClientMsg::Input(input));
    let mut takeoffs = 0;
    let mut was_up = false;
    for _ in 0..80 {
        net.tick();
        let avatars = net.room.avatars();
        let up = avatars.iter().find(|a| a.id == me).unwrap().body.y > 0.0;
        takeoffs += usize::from(up && !was_up);
        was_up = up;
    }
    assert_eq!(takeoffs, 1);
    assert!(!was_up, "landed again");
}

#[test]
fn oversized_moves_are_clamped_to_unit_speed() {
    let mut net = Net::new(3);
    let me = net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            ..config(2)
        },
    );
    net.start(1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let pos = |net: &Net| net.room.avatars().iter().find(|a| a.id == me).unwrap().body;
    let before = pos(&net);
    let input = Input {
        tick: Tick(1),
        mv: Vec2::new(30.0, 40.0),
        yaw: 1.0,
        jump: false,
        climb: None,
    };
    net.send(1, &ClientMsg::Input(input));
    net.tick();
    let moved = pos(&net).pos.distance(before.pos);
    assert!(
        moved <= crate::rules::SEEKER_SPEED * crate::rules::DT + 1e-5,
        "{moved}"
    );
}

#[test]
fn while_hiding_the_seeker_is_sent_no_hider_positions() {
    let mut net = Net::new(2);
    let a = net.join(1, None);
    let b = net.join(2, None);
    let human_seeker = (0..20).find_map(|seed| {
        let config = LobbyConfig {
            hide_secs: 2,
            seed: Some(seed),
            ..config(3)
        };
        let mut net = Net::new(2);
        net.join(1, None);
        net.join(2, None);
        net.configure(1, config);
        net.start(1);
        [a, b].contains(&net.seeker()).then_some(config)
    });
    net.configure(1, human_seeker.expect("some seed picks a human seeker"));
    net.start(1);
    net.tick();
    let seeker = net.seeker();
    let (sc, hc) = if seeker == a { (1, 2) } else { (2, 1) };

    let (phase, _, seen) = last_snapshot(&net.take(sc));
    assert!(matches!(phase, Phase::Hiding { .. }));
    assert_eq!(seen.iter().map(|s| s.id).collect::<Vec<_>>(), [seeker]);
    let (_, _, hider_sees) = last_snapshot(&net.take(hc));
    assert_eq!(hider_sees.len(), 3, "hiders see everyone");

    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    net.tick();
    let (_, _, seen) = last_snapshot(&net.take(sc));
    assert_eq!(seen.len(), 3, "the seeker sees everyone once seeking");
}

#[test]
fn the_host_passes_to_the_earliest_connected_human_when_gone() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.join(2, None);
    let c = net.join(3, None);
    net.leave(2);
    net.leave(1);
    net.ticks(GRACE_TICKS - 1);
    assert_eq!(net.room.host(), Some(a), "kept through the grace period");
    net.tick();
    assert_eq!(net.room.host(), Some(c), "the earliest still connected");
    let (host, roster) = last_roster(&net.take(3));
    assert_eq!(host, Some(c));
    assert_eq!(roster.iter().map(|m| m.id).collect::<Vec<_>>(), [c]);
    net.configure(3, config(2));
    assert!(refusals(&net.take(3)).is_empty());
    assert_eq!(net.room.config(), config(2));
}

#[test]
fn late_joiners_spectate_and_take_a_free_seat_next_round() {
    let mut net = Net::new(4);
    net.join(1, None);
    let b = net.join(2, None);
    net.configure(1, config(3));
    net.start(1);
    net.tick();

    let c = net.join(3, None);
    let msgs = net.take(3);
    assert_eq!(round_starts(&msgs), 1, "a late joiner gets the world");
    let (_, roster) = last_roster(&msgs);
    let seat = |roster: &[Member], id| roster.iter().find(|m| m.id == id).unwrap().seat;
    assert_eq!(seat(&roster, c), Seat::Spectating);
    net.tick();
    assert_eq!(
        last_snapshot(&net.take(3)).2.len(),
        3,
        "spectators see the round"
    );
    assert!(net.room.avatars().iter().all(|a| a.id != c));

    net.leave(2);
    net.tick_until(20 * 60, |p| matches!(p, Phase::Results { .. }));
    net.tick_until(RESULTS_TICKS + 1, |p| matches!(p, Phase::Hiding { .. }));
    let ids: Vec<PlayerId> = net.room.avatars().iter().map(|a| a.id).collect();
    assert!(ids.contains(&c), "the spectator took the free seat");
    assert!(!ids.contains(&b));
    let (_, roster) = last_roster(&net.take(3));
    assert_eq!(seat(&roster, c), Seat::Playing);
}

#[test]
fn fewer_players_than_humans_seat_the_earliest_and_spectate_the_rest() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    let b = net.join(2, None);
    let c = net.join(3, None);
    net.configure(1, config(2));
    let (_, roster) = last_roster(&net.take(3));
    let seats: Vec<(PlayerId, Seat)> = roster.iter().map(|m| (m.id, m.seat)).collect();
    assert_eq!(
        seats,
        [
            (a, Seat::Playing),
            (b, Seat::Playing),
            (c, Seat::Spectating)
        ]
    );
}

#[test]
fn idle_players_start_the_seek_spread_out_and_out_of_the_seekers_reach() {
    let n = u64::from(MAX_HUMANS);
    for seed in 0..40 {
        let mut net = Net::new(seed);
        for c in 1..=n {
            net.join(c, None);
        }
        let config = LobbyConfig {
            seed: Some(seed),
            ..config(MAX_HUMANS)
        };
        net.configure(1, config);
        net.start(1);
        net.tick_until(20 * 10, |p| matches!(p, Phase::Seeking { .. }));
        net.tick();

        let avatars = net.room.avatars();
        assert_eq!(avatars.len(), MAX_HUMANS as usize);
        let seekers: Vec<Vec2> = avatars
            .iter()
            .filter(|a| a.role == Role::Seeker)
            .map(|a| a.body.pos)
            .collect();
        for (i, a) in avatars.iter().enumerate() {
            for b in &avatars[i + 1..] {
                let d = a.body.pos.distance(b.body.pos);
                assert!(d >= 6.0, "seed {seed}: {:?}-{:?} {d}", a.id, b.id);
            }
            if a.role == Role::Hider {
                let d = seekers
                    .iter()
                    .map(|s| a.body.pos.distance(*s))
                    .fold(f32::INFINITY, f32::min);
                assert!(d >= 8.0, "seed {seed}: hider {:?} {d}", a.id);
                assert!(d > crate::rules::CATCH_DIST);
                assert_eq!(a.status, Status::Active);
            }
        }
        for c in 1..=n {
            let caught = net
                .take(c)
                .into_iter()
                .any(|m| matches!(m, ServerMsg::Caught { .. }));
            assert!(!caught, "seed {seed}: a catch on the first seek tick");
        }
    }
}

#[test]
fn resuming_over_an_open_socket_tells_the_old_one_it_was_replaced() {
    let mut net = Net::new(1);
    let a = net.join(1, None);
    net.take(1);
    net.join(2, Some(a));
    assert!(
        net.take(1).iter().any(|m| matches!(m, ServerMsg::Replaced)),
        "the displaced socket learns why it closes, so it does not resume again"
    );
}

#[test]
fn only_the_host_takes_a_running_round_back_to_the_lobby() {
    let (mut net, _, _) = two_humans();
    net.take(2);
    net.send(2, &ClientMsg::ToLobby);
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost]);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));

    net.send(1, &ClientMsg::ToLobby);
    assert_eq!(net.room.phase(), Phase::Lobby);
    net.tick();
    let (phase, _, avatars) = last_snapshot(&net.take(2));
    assert_eq!(phase, Phase::Lobby, "the guest is told");
    assert!(avatars.is_empty());

    net.configure(
        1,
        LobbyConfig {
            seek_secs: 45,
            ..net.room.config()
        },
    );
    assert_eq!(net.room.config().seek_secs, 45, "settings open again");
    net.send(1, &ClientMsg::ToLobby);
    assert!(refusals(&net.take(1)).is_empty(), "a no-op in the lobby");
    net.start(1);
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
}

#[test]
fn a_waiting_guest_who_becomes_host_restarts_at_once_with_new_settings() {
    let (mut net, _, [waiting, _]) = three();
    let conn = u64::from(waiting.0);
    net.send(conn, &ClientMsg::SitOut);
    while net.room.host() != Some(waiting) {
        let host = net.room.host().expect("someone is left");
        net.send(u64::from(host.0), &ClientMsg::Leave);
    }
    net.take(conn);

    let config = LobbyConfig {
        players: 6,
        ..net.room.config()
    };
    net.send(conn, &ClientMsg::ToLobby);
    net.send(conn, &ClientMsg::Configure(config));
    net.start(conn);
    assert!(refusals(&net.take(conn)).is_empty());
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    assert_eq!(net.room.avatars().len(), 6);
    assert!(net.room.avatars().iter().any(|a| a.id == waiting));
}

#[test]
fn going_to_the_lobby_from_the_results_stops_the_next_round() {
    let (mut net, _, _) = two_humans();
    round(&mut net).clock = Clock::Results {
        until: net.room.now().plus(5),
    };
    net.send(1, &ClientMsg::ToLobby);
    net.ticks(20);
    assert_eq!(net.room.phase(), Phase::Lobby);
    assert_eq!(round_starts(&net.take(2)), 1, "only the first round");
}

/// Three humans in a kitchen, the seek begun. Returns the net, the seeker,
/// and the two hiders. Everyone stands still unless moved.
fn three() -> (Net, PlayerId, [PlayerId; 2]) {
    let mut net = Net::new(5);
    let ids = [net.join(1, None), net.join(2, None), net.join(3, None)];
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            seek_secs: 600,
            ..config(3)
        },
    );
    net.start(1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    let seeker = net.seeker();
    let mut hiders = ids.into_iter().filter(|&id| id != seeker);
    let hiders = [
        hiders.next().expect("two hiders"),
        hiders.next().expect("two hiders"),
    ];
    (net, seeker, hiders)
}

fn round(net: &mut Net) -> &mut Round {
    match &mut net.room.stage {
        Stage::Round(r) => r,
        Stage::Lobby | Stage::Starting { .. } => panic!("no round"),
    }
}

/// An open spot where a seeker facing +Z (yaw 0) can catch a hider one
/// metre ahead.
fn open_spot(net: &mut Net) -> Vec2 {
    let r = round(net);
    let at = |pos: Vec2| Body {
        pos,
        ..Body::default()
    };
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|&p| {
            crate::physics::sleigh_fits(at(p), &r.world)
                && can_catch(at(p), at(p + Vec2::new(0.0, 1.0)), &r.world, r.tuning)
        })
        .expect("an open spot")
}

/// A reachable spot more than 12 m from each of `from`.
fn far_from(net: &mut Net, from: &[Vec2]) -> Vec2 {
    let r = round(net);
    r.nav
        .reachable()
        .map(|i| r.nav.center(i))
        .find(|p| from.iter().all(|f| p.distance(*f) > 12.0))
        .expect("a far spot")
}

fn status(net: &Net, id: PlayerId) -> Status {
    net.room
        .avatars()
        .iter()
        .find(|a| a.id == id)
        .expect("the hider plays")
        .status
}

fn place(net: &mut Net, id: PlayerId, pos: Vec2) {
    let a = round(net).avatars.get_mut(&id).expect("it plays");
    a.state.body = Body {
        pos,
        ..Body::default()
    };
}

/// `id` in the air at `at`, level with feet at `y`.
fn place_up(net: &mut Net, id: PlayerId, at: Body) {
    let a = round(net).avatars.get_mut(&id).expect("it plays");
    a.state.body = Body {
        pos: at.pos,
        y: at.y,
        ..Body::default()
    };
}

fn thaws(msgs: &[ServerMsg]) -> Vec<(PlayerId, PlayerId)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Thawed { hider, by } => Some((*hider, *by)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_caught_hider_freezes_until_a_teammate_reaches_it() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    place(&mut net, b, far);
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    assert!(
        matches!(net.room.phase(), Phase::Seeking { .. }),
        "b is free"
    );
    // Frozen hiders don't move, whatever they send.
    let before = net
        .room
        .avatars()
        .iter()
        .find(|s| s.id == a)
        .map(|s| s.body);
    let conn = u64::from(a.0);
    for tick in 1..=3 {
        let input = Input {
            tick: Tick(tick),
            mv: Vec2::new(1.0, 0.0),
            ..Input::default()
        };
        net.send(conn, &ClientMsg::Input(input));
        net.tick();
    }
    assert_eq!(
        net.room
            .avatars()
            .iter()
            .find(|s| s.id == a)
            .map(|s| s.body),
        before
    );

    place(&mut net, seeker, far);
    net.take(1);
    let frozen_at = round(&mut net).avatars[&a].state.body;
    let beside = Body {
        pos: frozen_at.pos + Vec2::new(0.8, 0.0),
        ..frozen_at
    };
    place(&mut net, b, beside.pos);
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen, "out of reach below it");
    place_up(&mut net, b, beside);
    net.tick();
    assert_eq!(status(&net, a), Status::Active);
    let msgs = net.take(1);
    assert_eq!(thaws(&msgs), [(a, b)]);
    let (_, _, avatars) = last_snapshot(&msgs);
    let score = |id| avatars.iter().find(|s| s.id == id).expect("plays").score;
    assert_eq!(score(seeker).catches, 1, "Santa's catch reaches the client");
    assert_eq!(score(b).rescues, 1, "so does b's rescue");
    assert_eq!(score(a), Score::default(), "being rescued scores nothing");
}

#[test]
fn a_frozen_hider_nobody_reaches_thaws_on_its_own_after_the_thaw_time() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    let far = far_from(&mut net, &[spot]);
    place(&mut net, b, far);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    let away = far_from(&mut net, &[spot, far]);
    place(&mut net, seeker, away);
    net.take(1);
    let thaw = secs(round(&mut net).tuning.thaw_secs.into());
    assert!(thaw > 0);
    for _ in 1..thaw {
        net.tick();
    }
    assert_eq!(status(&net, a), Status::Frozen, "not yet");
    net.tick();
    assert_eq!(status(&net, a), Status::Active);
    assert_eq!(thaws(&net.take(1)), [(a, a)], "it thawed itself");
    assert_eq!(
        round(&mut net).avatars[&a].state.score.rescues,
        0,
        "thawing out on your own is no rescue"
    );
}

#[test]
fn a_tag_hangs_the_hider_frozen_on_the_tree_in_the_next_free_slot() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    net.tick();
    let body = |net: &mut Net, id| round(net).avatars[&id].state.body;
    assert_eq!(status(&net, a), Status::Frozen);
    assert_eq!(
        body(&mut net, a),
        rules::hung_on_tree(crate::world::tree_slot(0))
    );
    assert!(body(&mut net, a).y > 4.0, "up on the boughs");
    for _ in 0..20 {
        net.tick();
    }
    assert_eq!(
        body(&mut net, a),
        rules::hung_on_tree(crate::world::tree_slot(0)),
        "it hangs there and does not fall"
    );

    place(&mut net, b, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(status(&net, b), Status::Frozen);
    assert_eq!(
        body(&mut net, b),
        rules::hung_on_tree(crate::world::tree_slot(1)),
        "the first slot is taken"
    );
}

#[test]
fn a_hider_rides_the_pad_under_a_frozen_one_up_and_thaws_it() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    let hung = round(&mut net).avatars[&a].state.body;
    let far = far_from(&mut net, &[hung.pos, spot]);
    place(&mut net, seeker, far);
    let pad = round(&mut net)
        .world
        .pads
        .iter()
        .find(|d| d.y == 0.0 && d.center.distance(hung.pos) < 0.01)
        .map(|d| d.center)
        .expect("a pad right under the slot");
    place(&mut net, b, pad);
    let mut thawed = false;
    for _ in 0..secs(2) {
        net.tick();
        if status(&net, a) == Status::Active {
            thawed = true;
            break;
        }
    }
    assert!(thawed, "the pad throws b up past a");
    assert_eq!(thaws(&net.take(1)), [(a, b)]);
}

#[test]
fn a_thawed_hider_is_safe_from_santa_for_a_moment() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    net.tick();
    let hung = round(&mut net).avatars[&a].state.body;
    let at = hung.pos;

    // Santa hovers beside the tree, facing the frozen hider, when b
    // thaws it.
    let r = round(&mut net);
    let guard = at - Vec2::new(0.0, 1.0);
    let body = |pos| Body {
        pos,
        y: hung.y,
        ..Body::default()
    };
    assert!(can_catch(body(guard), body(at), &r.world, r.tuning));
    place_up(&mut net, seeker, body(guard));
    place_up(&mut net, b, body(at + Vec2::new(0.8, 0.0)));
    net.tick();
    assert_eq!(status(&net, a), Status::Active, "thawed, and not tagged");
    // b stands in reach too, so keep it out of the way.
    let far = far_from(&mut net, &[at]);
    place(&mut net, b, far);
    for _ in 1..secs(rules::THAW_GRACE_SECS) {
        place_up(&mut net, seeker, body(guard));
        place_up(&mut net, a, body(at));
        net.tick();
        assert_eq!(status(&net, a), Status::Active, "still safe");
    }
    place_up(&mut net, seeker, body(guard));
    place_up(&mut net, a, body(at));
    net.tick();
    net.tick();
    assert_eq!(
        status(&net, a),
        Status::Frozen,
        "tagged once the grace ends"
    );
}

#[test]
fn the_round_ends_once_every_hider_is_frozen() {
    let (mut net, seeker, [a, b]) = three();
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    // Both in reach at once: a hider frozen this tick thaws no one.
    place(&mut net, a, spot + Vec2::new(-0.2, 1.0));
    place(&mut net, b, spot + Vec2::new(0.2, 1.0));
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    assert_eq!(status(&net, b), Status::Frozen);
    let msgs = net.take(1);
    assert_eq!(round_ends(&msgs), 1);
    let (_, _, avatars) = last_snapshot(&msgs);
    let santa = avatars
        .iter()
        .find(|s| s.id == seeker)
        .expect("Santa plays");
    assert_eq!(santa.score.catches, 2, "a catch each, in one tick");
}

#[test]
fn bot_rounds_finish_and_hider_bots_thaw_each_other() {
    let mut thawed = 0;
    for seed in 0..3 {
        let mut net = Net::new(99);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                seed: Some(seed),
                seek_secs: 180,
                ..config(12)
            },
        );
        net.start(1);
        bot_santa(&mut net);
        net.tick_until(20 * 200, |p| matches!(p, Phase::Results { .. }));
        thawed += thaws(&net.take(1)).len();
    }
    assert!(thawed > 0, "no bot ever thawed a teammate");
}

/// A round of six bots, Santa playing at `seeker` and hiders at
/// `hider`. The host's seat goes to a bot too. How many hiders ended it
/// frozen, and how many there were.
fn bot_round(seed: u64, seeker: Difficulty, hider: Difficulty) -> (usize, usize) {
    let r = timed_bot_round(seed, (seeker, hider), 5, 90);
    (r.frozen, r.hiders)
}

/// How a bot round went: hiders frozen at the end, tags made, hiders in
/// all, and the seconds the seek lasted.
struct BotRound {
    frozen: usize,
    tags: usize,
    hiders: usize,
    seek_secs: f32,
}

/// A round of `bots` bots plus the host's seat, also a bot, seeking for at
/// most `seek_secs` after 15 s to hide.
fn timed_bot_round(
    seed: u64,
    (seeker, hider): (Difficulty, Difficulty),
    bots: u8,
    seek_secs: u16,
) -> BotRound {
    let mut net = Net::new(99);
    net.join(1, None);
    net.configure(
        1,
        LobbyConfig {
            seed: Some(seed),
            hide_secs: 15,
            seek_secs,
            ..config(1 + bots)
        },
    );
    net.start(1);
    let mut hiders = 0;
    for a in round(&mut net).avatars.values_mut() {
        let role = a.state.role;
        hiders += usize::from(role == Role::Hider);
        let level = if role == Role::Seeker { seeker } else { hider };
        a.driver = Driver::Bot(Box::new(Brain::new(role, level)));
    }
    net.tick_until(20 * 20, |p| matches!(p, Phase::Seeking { .. }));
    net.take(1);
    let (mut ticks, mut tags) = (0u32, 0);
    while !matches!(net.room.phase(), Phase::Results { .. }) {
        assert!(ticks <= 20 * u32::from(seek_secs) + 20, "the seek ends");
        net.tick();
        ticks += 1;
        let msgs = net.take(1);
        tags += msgs
            .iter()
            .filter(|m| matches!(m, ServerMsg::Caught { .. }))
            .count();
        // Friends out of the Gingerbread Houses hide too.
        hiders += msgs
            .iter()
            .filter(|m| matches!(m, ServerMsg::Freed { .. }))
            .count();
    }
    let frozen = net
        .room
        .avatars()
        .iter()
        .filter(|a| a.role == Role::Hider && a.status == Status::Frozen)
        .count();
    BotRound {
        frozen,
        tags,
        hiders,
        seek_secs: ticks as f32 / 20.0,
    }
}

/// Prints the share of hiders Medium bot seekers leave frozen among Medium
/// bot hiders in the kitchen, and how long the seek lasts, over ten seeds:
/// a five-bot round of 60 s, the lobby's default of 180 s, and a full room.
/// Run with `cargo test --release -p game scene_benchmark -- --ignored --nocapture`.
#[test]
#[ignore = "slow: a table for tuning the kitchen"]
fn scene_benchmark() {
    let level = (Difficulty::Medium, Difficulty::Medium);
    let setups: [(u8, u16); 3] = [(4, 60), (4, 180), (15, 180)];
    for (bots, secs) in setups {
        print!("{:>22}", format!("<={} players {secs}s", bots + 1));
    }
    println!();
    for (bots, secs) in setups {
        let runs: Vec<BotRound> = (0..10)
            .map(|seed| timed_bot_round(seed, level, bots, secs))
            .collect();
        let frozen: usize = runs.iter().map(|r| r.frozen).sum();
        let hiders: usize = runs.iter().map(|r| r.hiders).sum();
        let mean = runs.iter().map(|r| r.seek_secs).sum::<f32>() / runs.len() as f32;
        let share = frozen as f32 / hiders.max(1) as f32;
        print!("{:>22}", format!("{share:.2} frozen {mean:>5.1}s"));
    }
    println!();
}

/// The share of hiders left frozen over `seeds`.
fn catch_rate(seeds: std::ops::Range<u64>, seeker: Difficulty, hider: Difficulty) -> f32 {
    let (mut frozen, mut all) = (0, 0);
    for seed in seeds {
        let (c, n) = bot_round(seed, seeker, hider);
        frozen += c;
        all += n;
    }
    frozen as f32 / all.max(1) as f32
}

/// Prints how often bot seekers catch bot hiders at each pair of levels.
/// Run with `cargo test --release -p game bot_benchmark -- --ignored --nocapture`.
#[test]
#[ignore = "slow: a table for tuning the bot levels"]
fn bot_benchmark() {
    print!("seeker \\ hider");
    for h in Difficulty::ALL {
        print!("{:>9?}", h);
    }
    println!();
    for k in Difficulty::ALL {
        print!("{:<14?}", k);
        for h in Difficulty::ALL {
            print!("{:>9.2}", catch_rate(0..10, k, h));
        }
        println!();
    }
}

#[test]
fn cleverer_bots_catch_more_and_hide_better() {
    use Difficulty::{Easy, Hard, Medium};
    // Hiders thaw each other at the tree, so neighbouring levels are close;
    // levels far enough apart tell in a few rounds. Costumes that only walk
    // are easy prey for any Santa, so it takes eight.
    let rate = |seeker, hider| catch_rate(0..8, seeker, hider);
    let (easy, hard) = (rate(Easy, Easy), rate(Hard, Easy));
    assert!(easy < hard, "Santas: {easy} {hard}");
    // Rescues on the tree's pads undo most tags, so how well hiders hide
    // shows in how often they are tagged at all.
    // Each tag per hider that ever hid, friends out of the houses too.
    let tags = |hider| {
        let runs: Vec<BotRound> = (0..4)
            .map(|seed| timed_bot_round(seed, (Medium, hider), 5, 90))
            .collect();
        let tags: usize = runs.iter().map(|r| r.tags).sum();
        let hiders: usize = runs.iter().map(|r| r.hiders).sum();
        tags as f32 / hiders.max(1) as f32
    };
    let (plain, sly) = (tags(Easy), tags(Hard));
    assert!(
        sly < plain,
        "hard hiders tagged {sly} times each, easy ones {plain}"
    );
}

#[test]
fn a_host_who_leaves_hands_the_room_on_at_once() {
    let mut net = Net::new(1);
    net.join(1, None);
    let b = net.join(2, None);
    let c = net.join(3, None);
    net.send(1, &ClientMsg::Leave);
    assert!(!net.open.contains(&ConnId(1)), "the room closes the leaver");
    assert_eq!(net.room.host(), Some(b), "no grace on a leave");
    let (host, roster) = last_roster(&net.take(3));
    assert_eq!(host, Some(b));
    assert_eq!(roster.iter().map(|m| m.id).collect::<Vec<_>>(), [b, c]);
    net.leave(1);
    assert_eq!(net.room.host(), Some(b), "the late socket close is a no-op");
}

#[test]
fn the_room_is_empty_once_its_last_player_leaves() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    net.send(1, &ClientMsg::Leave);
    assert!(!net.room.is_empty());
    net.leave(2);
    assert!(!net.room.is_empty(), "a dropped socket keeps its grace");
    net.ticks(GRACE_TICKS);
    assert!(net.room.is_empty());
    assert_eq!(net.room.host(), None);
}

#[test]
fn the_summary_counts_players_and_names_the_host() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    let s = net.room.summary();
    assert_eq!(s.players, 2);
    assert_eq!(s.host.as_deref(), Some("c1"));
    assert_eq!(s.stage, crate::rooms::Stage::Lobby);
    net.configure(1, config(6));
    assert_eq!(net.room.summary().capacity, 6);
    net.configure(1, config(MAX_PLAYERS));
    assert_eq!(net.room.summary().capacity, MAX_HUMANS, "humans cap it");
    net.send(1, &ClientMsg::Start);
    assert_eq!(
        net.room.summary().stage,
        crate::rooms::Stage::Lobby,
        "joinable while counting down"
    );
    net.ticks(secs(COUNTDOWN_SECS));
    assert_eq!(net.room.summary().stage, crate::rooms::Stage::Playing);
}

#[test]
fn sitting_out_drops_your_avatar_and_ends_a_round_left_without_a_seeker() {
    let (mut net, seeker, conn) = two_humans();
    let other = 3 - conn;
    net.take(other);
    net.send(conn, &ClientMsg::SitOut);
    assert!(net.room.avatars().iter().all(|a| a.id != seeker));
    assert!(matches!(net.room.phase(), Phase::Results { .. }));
    assert_eq!(round_ends(&net.take(other)), 1);
    let (_, roster) = last_roster(&net.take(conn));
    let me = roster
        .iter()
        .find(|m| m.id == seeker)
        .expect("still in the room");
    assert_eq!(me.seat, Seat::Spectating);
    assert_eq!(me.link, Link::Online);
}

#[test]
fn sitting_out_in_the_lobby_is_refused() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.send(1, &ClientMsg::SitOut);
    assert_eq!(refusals(&net.take(1)), [Refusal::NotInRound]);
}

#[test]
fn numbered_room_reserves_human_seats_and_rejects_stale_requests() {
    use crate::Replica;
    let mut room = Room::new(42);
    let rejected = |step: Step, conn| {
        assert_eq!(step.close, [ConnId(conn)]);
        assert_eq!(step.send.len(), 1);
        assert!(rooms::is_unavailable(step.send[0].1.as_bytes()));
    };
    let create = Replica::create("Anna");
    let join = Replica::join("Ben");
    room.join(ConnId(1), create.as_bytes()).unwrap();
    rejected(room.join(ConnId(2), create.as_bytes()).unwrap(), 2);
    room.frame(ConnId(1), Replica::configure(config(2)).as_bytes())
        .unwrap();
    assert_eq!(room.summary().capacity, 2);
    room.join(ConnId(2), join.as_bytes()).unwrap();
    rejected(room.join(ConnId(3), join.as_bytes()).unwrap(), 3);
    let guest = room.roster()[1].id;
    room.leave(ConnId(2));
    rejected(room.join(ConnId(4), join.as_bytes()).unwrap(), 4);
    room.join(ConnId(5), Replica::hello("Ben", Some(guest)).as_bytes())
        .unwrap();
    room.frame(ConnId(1), Replica::rename("Ada").as_bytes())
        .unwrap();
    assert_eq!(room.summary().host.as_deref(), Some("Ada"));
    room.frame(ConnId(1), Replica::start().as_bytes()).unwrap();
    room.frame(ConnId(5), Replica::leave().as_bytes()).unwrap();
    for _ in 0..secs(COUNTDOWN_SECS) {
        room.tick();
    }
    assert_eq!(room.summary().stage, rooms::Stage::Playing);
    rejected(room.join(ConnId(6), join.as_bytes()).unwrap(), 6);
    assert_eq!(room.summary().players, 1);
}

#[test]
fn a_link_to_an_emptied_room_opens_a_fresh_one_with_its_opener_as_host() {
    use crate::Replica;
    let changed = LobbyConfig {
        difficulty: Difficulty::Hard,
        map: crate::MapChoice::Streets(crate::Landmark::Sydney),
        ..config(2)
    };
    // The last player presses Leave, or drops and runs out of grace, from a
    // paused round.
    for dropped in [false, true] {
        let mut room = Room::new(42);
        room.join(ConnId(1), Replica::create("Ann").as_bytes())
            .unwrap();
        let ann = room.host().unwrap();
        for f in [Replica::configure(changed), Replica::start()] {
            room.frame(ConnId(1), f.as_bytes()).unwrap();
        }
        for _ in 0..secs(COUNTDOWN_SECS) {
            room.tick();
        }
        assert_eq!(room.summary().stage, rooms::Stage::Playing);
        room.frame(ConnId(1), Replica::pause(true).as_bytes())
            .unwrap();
        if dropped {
            room.leave(ConnId(1));
            for _ in 0..GRACE_TICKS {
                assert!(!room.is_empty(), "the seat is held");
                room.tick();
            }
        } else {
            room.frame(ConnId(1), Replica::leave().as_bytes()).unwrap();
        }
        assert!(room.is_empty());

        room.join(ConnId(2), Replica::join("Ben").as_bytes())
            .unwrap();
        let roster = room.roster();
        assert_eq!(roster.len(), 1);
        assert_eq!(roster[0].name, "Ben");
        assert_eq!(room.host(), Some(roster[0].id));
        assert_ne!(room.host(), Some(ann), "Ann's tab holds no claim on Ben");
        assert_eq!(room.config(), LobbyConfig::default());
        assert_eq!(room.phase(), Phase::Lobby);
        assert!(!room.paused());

        // Ann's old tab still asks for her old seat: she joins as a guest.
        room.join(ConnId(3), Replica::hello("Ann", Some(ann)).as_bytes())
            .unwrap();
        assert_eq!(room.summary().players, 2);
        assert_eq!(room.host(), Some(roster[0].id));
    }
}

#[test]
fn a_tab_whose_seat_has_gone_hosts_an_empty_room_and_is_refused_a_running_round() {
    use crate::Replica;
    let stale = Replica::hello("Ann", Some(PlayerId(7)));
    let mut room = Room::new(42);
    room.join(ConnId(1), stale.as_bytes()).unwrap();
    assert_eq!(room.host(), Some(room.roster()[0].id));
    let step = room
        .join(ConnId(2), Replica::create("Ben").as_bytes())
        .unwrap();
    assert!(
        rooms::is_unavailable(step.send[0].1.as_bytes()),
        "Start Game never lands in a room someone opened first"
    );
    room.frame(ConnId(1), Replica::start().as_bytes()).unwrap();
    for _ in 0..secs(COUNTDOWN_SECS) {
        room.tick();
    }
    let step = room.join(ConnId(3), stale.as_bytes()).unwrap();
    assert!(rooms::is_unavailable(step.send[0].1.as_bytes()));
    assert_eq!(room.summary().players, 1);
}

#[test]
fn santa_waits_three_seconds_by_default() {
    let mut net = Net::new(5);
    net.join(1, None);
    net.start(1);
    for _ in 0..secs(3) {
        assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
        net.tick();
    }
    assert!(matches!(net.room.phase(), Phase::Seeking { .. }));
}

fn pauses(msgs: &[ServerMsg]) -> Vec<bool> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Paused(on) => Some(*on),
            _ => None,
        })
        .collect()
}

fn bodies(net: &Net) -> Vec<(PlayerId, Body)> {
    net.room.avatars().iter().map(|a| (a.id, a.body)).collect()
}

fn ticks_left(net: &Net) -> u32 {
    match net.room.phase() {
        Phase::Starting { until }
        | Phase::Hiding { until }
        | Phase::Seeking { until }
        | Phase::Results { until, .. } => net.room.now().until(until),
        Phase::Lobby => panic!("no deadline in the lobby"),
    }
}

#[test]
fn only_the_host_may_pause_and_not_in_the_lobby() {
    let mut net = Net::new(1);
    net.join(1, None);
    net.join(2, None);
    net.send(1, &ClientMsg::Pause(true));
    assert_eq!(refusals(&net.take(1)), [Refusal::NotInRound]);
    net.configure(1, config(4));
    net.start(1);
    net.take(1);
    net.take(2);

    net.send(2, &ClientMsg::Pause(true));
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost]);
    assert!(!net.room.paused());
    assert!(pauses(&net.take(1)).is_empty(), "nobody hears of a refusal");

    net.send(1, &ClientMsg::Pause(true));
    net.send(1, &ClientMsg::Pause(true));
    assert!(net.room.paused());
    assert_eq!(pauses(&net.take(2)), [true], "a repeat is a no-op");
    net.send(2, &ClientMsg::Pause(false));
    assert_eq!(refusals(&net.take(2)), [Refusal::NotHost]);
    assert!(net.room.paused(), "nor may a guest resume");
}

#[test]
fn a_pause_holds_avatars_bots_catches_and_the_clock_and_acks_inputs() {
    let mut net = Net::new(5);
    let ids = [net.join(1, None), net.join(2, None)];
    net.configure(
        1,
        LobbyConfig {
            hide_secs: 1,
            seek_secs: 600,
            ..config(6)
        },
    );
    net.start(1);
    net.tick_until(100, |p| matches!(p, Phase::Seeking { .. }));
    // Both humans' parts are scripted: Santa stands still at the keys, and
    // the other human hides one metre ahead of it.
    let santa = net.seeker();
    let hider = round(&mut net)
        .avatars
        .values()
        .find(|a| a.state.role == Role::Hider && !ids.contains(&a.state.id))
        .map(|a| a.state.id)
        .expect("a bot hider");
    let human_hider = ids.into_iter().find(|&id| id != santa);
    let target = human_hider.unwrap_or(hider);
    round(&mut net)
        .avatars
        .get_mut(&santa)
        .expect("santa")
        .driver = Driver::Human(Inputs::default());
    net.ticks(20);

    net.send(1, &ClientMsg::Pause(true));
    let spot = open_spot(&mut net);
    place(&mut net, santa, spot);
    place(&mut net, target, spot + Vec2::new(0.0, 1.0));
    let held = bodies(&net);
    let left = ticks_left(&net);
    let conn = if ids[0] == santa { 1 } else { 2 };
    for tick in 1..=40 {
        let input = Input {
            tick: Tick(tick),
            mv: Vec2::new(1.0, 0.0),
            ..Input::default()
        };
        net.send(conn, &ClientMsg::Input(input));
        net.tick();
        assert_eq!(last_snapshot(&net.take(conn)).1, Tick(tick), "acked");
    }
    assert_eq!(bodies(&net), held, "nobody moved, bots included");
    assert_eq!(
        status(&net, target),
        Status::Active,
        "no catch while paused"
    );
    assert_eq!(ticks_left(&net), left, "the clock stood still");

    net.send(1, &ClientMsg::Pause(false));
    net.tick();
    assert_eq!(status(&net, target), Status::Frozen, "caught once resumed");
    let moved = bodies(&net)
        .iter()
        .zip(&held)
        .any(|((id, b), (_, h))| *id != santa && *id != target && b.pos != h.pos);
    assert!(moved, "the bots move again");
}

#[test]
fn a_resumed_round_ends_exactly_as_many_ticks_later_as_were_left() {
    let (mut net, _, _) = three();
    let now = net.room.now();
    round(&mut net).clock = Clock::Seeking {
        until: now.plus(40),
    };
    net.ticks(15);
    net.send(1, &ClientMsg::Pause(true));
    net.ticks(500);
    assert!(net.room.paused());
    assert_eq!(ticks_left(&net), 25);
    net.send(1, &ClientMsg::Pause(false));
    net.ticks(24);
    assert!(matches!(net.room.phase(), Phase::Seeking { .. }));
    net.tick();
    assert!(matches!(net.room.phase(), Phase::Results { .. }));
}

#[test]
fn a_host_who_leaves_a_paused_room_hands_on_the_pause_or_ends_it() {
    let (mut net, _, _) = three();
    net.send(1, &ClientMsg::Pause(true));
    net.send(1, &ClientMsg::Leave);
    let next = net.room.host().expect("handed on");
    assert!(net.room.paused(), "the new host decides");
    let conn = u64::from(next.0);
    net.send(conn, &ClientMsg::Pause(false));
    assert!(refusals(&net.take(conn)).is_empty());
    assert!(!net.room.paused());

    net.send(conn, &ClientMsg::Pause(true));
    let other = net
        .room
        .roster()
        .iter()
        .map(|m| m.id)
        .find(|&id| id != next)
        .expect("a third human");
    net.leave(conn);
    net.ticks(GRACE_TICKS);
    assert_eq!(net.room.host(), Some(other), "handed on after the grace");
    assert!(net.room.paused());

    let mut alone = Net::new(5);
    alone.join(1, None);
    alone.configure(1, config(4));
    alone.start(1);
    alone.send(1, &ClientMsg::Pause(true));
    alone.leave(1);
    alone.ticks(GRACE_TICKS);
    assert_eq!(alone.room.host(), None);
    assert!(!alone.room.paused(), "nobody is left to resume");
}

#[test]
fn every_socket_learns_of_the_pause_and_so_does_one_that_joins_or_resumes() {
    let mut net = Net::new(1);
    net.join(1, None);
    let b = net.join(2, None);
    net.configure(1, config(4));
    net.send(1, &ClientMsg::Start);
    net.send(1, &ClientMsg::Pause(true));
    assert_eq!(pauses(&net.take(1)), [true]);
    assert_eq!(pauses(&net.take(2)), [true]);
    let left = ticks_left(&net);
    net.ticks(secs(COUNTDOWN_SECS) * 2);
    assert_eq!(ticks_left(&net), left, "the countdown is held too");

    net.join(3, None);
    assert_eq!(pauses(&net.take(3)), [true], "a joiner hears it");
    net.send(1, &ClientMsg::Pause(false));
    net.ticks(secs(COUNTDOWN_SECS));
    assert!(matches!(net.room.phase(), Phase::Hiding { .. }));
    net.send(1, &ClientMsg::Pause(true));
    net.leave(2);
    net.take(4);
    assert_eq!(net.join(4, Some(b)), b);
    assert_eq!(pauses(&net.take(4)), [true], "a resumed socket hears it");

    net.send(1, &ClientMsg::ToLobby);
    assert!(!net.room.paused(), "the lobby is never paused");
    assert_eq!(pauses(&net.take(4)), [false]);
}

/// Where the round's first glowing gift lies, on the floor.
fn first_gift(net: &mut Net) -> Vec2 {
    let r = round(net);
    match r.gifts.all().first().map(|g| g.state) {
        Some(crate::gifts::GiftState::Loose { at, .. }) => Vec2::new(at.x, at.z),
        other => panic!("a loose gift, not {other:?}"),
    }
}

fn carrier(net: &mut Net) -> Option<PlayerId> {
    round(net).gifts.all().iter().find_map(|g| g.carrier())
}

#[test]
fn a_hider_carries_a_gift_to_a_house_and_a_new_friend_comes_out() {
    let (mut net, seeker, [a, b]) = three();
    let gift = first_gift(&mut net);
    let far = far_from(&mut net, &[gift]);
    place(&mut net, seeker, far);
    let away = far_from(&mut net, &[gift, far]);
    place(&mut net, b, away);
    place(&mut net, a, gift);
    net.ticks(secs(rules::PICKUP_SECS) - 1);
    assert_eq!(carrier(&mut net), None, "not yet");
    net.ticks(2);
    assert_eq!(carrier(&mut net), Some(a));

    let door = round(&mut net).world.houses[0].door;
    let before = net.room.avatars().len();
    net.take(1);
    place(&mut net, a, door);
    net.tick();
    let msgs = net.take(1);
    let delivered = msgs
        .iter()
        .any(|m| matches!(m, ServerMsg::Delivered { by, house: 0, .. } if *by == a));
    assert!(delivered, "a delivery is announced");
    let (_, _, avatars) = last_snapshot(&msgs);
    let score = |id| avatars.iter().find(|s| s.id == id).expect("plays").score;
    assert_eq!(score(a).gifts, 1, "the delivery reaches the client");
    assert_eq!(score(b).gifts, 0);
    assert_eq!(carrier(&mut net), None, "it unwraps at the house");
    let away = far_from(&mut net, &[door, far]);
    place(&mut net, a, away);
    let unwrap = secs(round(&mut net).tuning.unwrap_secs.into());
    net.ticks(unwrap - 1);
    assert_eq!(net.room.avatars().len(), before, "still unwrapping");
    net.tick();
    let msgs = net.take(1);
    let freed: Vec<PlayerId> = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Freed { hider, house: 0 } => Some(*hider),
            _ => None,
        })
        .collect();
    assert_eq!(freed.len(), 1, "one new friend");
    // The roster names the friend before the news of it, so a client can
    // say who came out.
    let named = msgs
        .iter()
        .position(|m| matches!(m, ServerMsg::Roster { roster, .. } if roster.iter().any(|m| m.id == freed[0])));
    let news = msgs
        .iter()
        .position(|m| matches!(m, ServerMsg::Freed { .. }));
    assert!(named < news, "roster at {named:?}, news at {news:?}");
    let new = net
        .room
        .avatars()
        .into_iter()
        .find(|s| s.id == freed[0])
        .expect("the friend plays");
    assert_eq!((new.role, new.status), (Role::Hider, Status::Active));
    assert!(new.body.pos.distance(door) < 1.0, "out of the door");
    assert_eq!(net.room.avatars().len(), before + 1);
    let (_, roster) = last_roster(&msgs);
    let member = roster
        .iter()
        .find(|m| m.id == new.id)
        .expect("on the roster");
    assert_eq!(member.control, Control::Bot);
    let loose = round(&mut net)
        .gifts
        .all()
        .iter()
        .filter(|g| matches!(g.state, crate::gifts::GiftState::Loose { .. }))
        .count();
    let gifts = usize::from(round(&mut net).world.gifts);
    assert_eq!(loose, gifts, "a fresh gift takes the delivered one's place");
}

#[test]
fn santa_tagging_a_carrier_drops_the_gift_where_it_was_caught() {
    let (mut net, seeker, [a, b]) = three();
    let gift = first_gift(&mut net);
    let far = far_from(&mut net, &[gift]);
    place(&mut net, seeker, far);
    let away = far_from(&mut net, &[gift, far]);
    place(&mut net, b, away);
    place(&mut net, a, gift);
    net.ticks(secs(rules::PICKUP_SECS) + 1);
    assert_eq!(carrier(&mut net), Some(a));
    let spot = open_spot(&mut net);
    place(&mut net, seeker, spot);
    place(&mut net, a, spot + Vec2::new(0.0, 1.0));
    net.tick();
    assert_eq!(status(&net, a), Status::Frozen);
    assert_eq!(carrier(&mut net), None, "dropped");
    let dropped = round(&mut net)
        .gifts
        .all()
        .iter()
        .find_map(|g| match g.state {
            crate::gifts::GiftState::Loose { at, .. } => {
                let p = Vec2::new(at.x, at.z);
                // Give or take the step that pushed it off a wall.
                (p.distance(spot + Vec2::new(0.0, 1.0)) < 0.3).then_some(at.y)
            }
            _ => None,
        });
    assert_eq!(
        dropped,
        Some(0.0),
        "it lies on the floor where the catch was"
    );
}

#[test]
fn a_full_round_lets_no_more_friends_out() {
    let (mut net, _, [a, _]) = three();
    let r = round(&mut net);
    let mut id = 1000;
    while r.avatars.len() < usize::from(MAX_PLAYERS) {
        let mut state = r.avatars[&a].state;
        state.id = PlayerId(id);
        id += 1;
        r.avatars.insert(
            state.id,
            Avatar {
                state,
                driver: Driver::Bot(Box::new(Brain::new(Role::Hider, Difficulty::Easy))),
                safe_until: Tick(0),
                thaws_at: Tick(0),
            },
        );
    }
    r.releases.push(0);
    net.tick();
    assert_eq!(net.room.avatars().len(), usize::from(MAX_PLAYERS));
    assert!(
        round(&mut net).releases.is_empty(),
        "the owed friend is let go"
    );
}

#[test]
fn bot_hiders_fetch_gifts_and_bring_new_friends_out_of_the_houses() {
    let (mut delivered, mut freed) = (0, 0);
    for seed in 0..3 {
        let mut net = Net::new(7);
        net.join(1, None);
        net.configure(
            1,
            LobbyConfig {
                seed: Some(seed),
                difficulty: Difficulty::Hard,
                seek_secs: 90,
                ..config(6)
            },
        );
        net.start(1);
        net.tick_until(20 * 110, |p| matches!(p, Phase::Results { .. }));
        for m in net.take(1) {
            match m {
                ServerMsg::Delivered { .. } => delivered += 1,
                ServerMsg::Freed { .. } => freed += 1,
                _ => {}
            }
        }
    }
    assert!(delivered > 0, "bots deliver gifts");
    assert!(freed > 0, "and friends come out");
}

#[test]
fn a_round_in_the_streets_runs_with_bots_delivering_and_the_sleigh_clears_the_roofs() {
    use crate::model::Landmark;
    for landmark in Landmark::ALL {
        a_round_in_the_streets_of(landmark);
    }
}

fn a_round_in_the_streets_of(landmark: crate::model::Landmark) {
    use crate::model::MapChoice;
    let mut net = Net::new(99);
    net.join(1, None);
    let streets = LobbyConfig {
        seek_secs: 180,
        map: MapChoice::Streets(landmark),
        // A round, not a sweep: over the low roofs Santa sees far, and
        // in some rounds catches everyone before a gift gets home.
        seed: Some(4),
        ..config(8)
    };
    net.configure(1, streets);
    assert!(refusals(&net.take(1)).is_empty());
    let started = std::time::Instant::now();
    net.start(1);
    let r = round(&mut net);
    let expected = match landmark {
        crate::model::Landmark::Sydney => crate::world::Setting::Harbour,
        _ => crate::world::Setting::Outdoors,
    };
    assert_eq!(r.world.setting, expected);
    // At Santa's end of the ease, the sleigh clears every roof in play.
    let (santa_top, _) = rules::Knob::SleighTop.ends(1);
    let roofs = r
        .world
        .solids
        .iter()
        .filter(|s| r.world.bounds.overlaps(&s.shape.bounds()))
        .filter(|s| s.shape.distance(crate::geom::Vec2::ZERO) > 2.0)
        .map(|s| s.height)
        .fold(0.0, f32::max);
    assert!(
        r.world.sky * santa_top > roofs,
        "the sleigh tops out at {} under a roof at {roofs}",
        r.world.sky * santa_top
    );
    bot_santa(&mut net);
    net.tick_until(20 * 200, |p| matches!(p, Phase::Results { .. }));
    let took = started.elapsed();
    let msgs = net.take(1);
    assert_eq!(round_ends(&msgs), 1);
    let delivered = msgs
        .iter()
        .filter(|m| matches!(m, ServerMsg::Delivered { .. }))
        .count();
    assert!(
        delivered > 0,
        "{landmark:?}: bots carry gifts to the houses in the streets"
    );
    assert!(
        took.as_secs() < 60,
        "{landmark:?}: a whole round in {took:?}"
    );
}
