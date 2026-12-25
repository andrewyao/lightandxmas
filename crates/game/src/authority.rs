//! The server half of the protocol: one `Room` per room name.
//!
//! The lobby rules, membership, rounds, bots, and the fixed-step simulation
//! live here so a whole round runs in a test without a socket. The server
//! crate owns the tokio task and the sockets, calls these methods, and
//! performs the returned `Step`.
//!
//! The room task owns its `Room` exclusively, so it needs no lock.
//!
//! Membership per human: Connected(conn) -> Grace(until) -> Gone. A `Hello`
//! with `resume` inside the grace period reclaims the avatar.

use std::collections::{BTreeMap, VecDeque};

use crate::bots::{Brain, Senses};
use crate::costume::Costume;
use crate::geom::Vec2;
use crate::gifts::{Gifts, Happened};
use crate::model::{
    AvatarState, Body, ConnId, Control, Input, Link, LobbyConfig, Member, Part, Phase, PlayerId,
    Refusal, Role, Seat, Status, Tick,
};
use crate::rng::Rng;
use crate::rooms;
use crate::rules::{
    self as rules, COUNTDOWN_SECS, GRACE_TICKS, MAX_EASE, MAX_NAME, MAX_PLAYERS, MIN_PLAYERS,
    RESULTS_TICKS, THAW_GRACE_SECS, Tuning, advance, can_catch, can_thaw, capacity, free_slot,
    hung_on_tree, secs,
};
use crate::score::Score;
use crate::wire::{self, ClientMsg, Frame, ServerMsg, WireError};
use crate::world::World;
use crate::world::nav::NavGrid;

/// Queued inputs beyond this drop the oldest, so a burst cannot build lag.
const MAX_QUEUED: usize = 4;

pub use lightrooms::To;

/// What the shell must do after one call: send each frame, then close each
/// listed connection (a resume took its player over).
pub type Step = lightrooms::Step<Frame>;

/// `Step`'s frame builders. A trait, since `Step` is lightrooms'.
trait Emit {
    fn push(&mut self, to: To, msg: &ServerMsg);
}

impl Emit for Step {
    fn push(&mut self, to: To, msg: &ServerMsg) {
        self.send.push((to, wire::frame(msg)));
    }
}

#[derive(Debug)]
enum Presence {
    Connected(ConnId),
    Grace { until: Tick },
}

#[derive(Debug)]
struct Human {
    name: String,
    presence: Presence,
    /// The part it asked for, every round until it picks again.
    plays: Option<Part>,
}

#[derive(Debug)]
enum Stage {
    Lobby,
    /// Start was pressed; the round begins at `until`.
    Starting {
        until: Tick,
    },
    Round(Box<Round>),
}

#[derive(Debug)]
struct Round {
    world: World,
    nav: NavGrid,
    clock: Clock,
    avatars: BTreeMap<PlayerId, Avatar>,
    tuning: Tuning,
    gifts: Gifts,
    /// Houses whose gift has unwrapped, each owed a new friend.
    releases: Vec<u8>,
}

/// A round's phases. `Phase` adds `Lobby` for the wire.
#[derive(Copy, Clone, Debug)]
enum Clock {
    Hiding { until: Tick },
    Seeking { until: Tick },
    Results { until: Tick },
}

impl Clock {
    fn phase(self) -> Phase {
        match self {
            Clock::Hiding { until } => Phase::Hiding { until },
            Clock::Seeking { until } => Phase::Seeking { until },
            Clock::Results { until } => Phase::Results { until },
        }
    }
}

#[derive(Debug)]
struct Avatar {
    state: AvatarState,
    driver: Driver,
    /// Santa cannot tag this one again before this tick: it was just
    /// thawed.
    safe_until: Tick,
    /// Frozen, it thaws on its own at this tick.
    thaws_at: Tick,
}

#[derive(Debug)]
enum Driver {
    Human(Inputs),
    Bot(Box<Brain>),
}

/// One human's input stream. The room consumes at most one per tick and
/// repeats the last when the queue is empty, so sending faster buys nothing.
#[derive(Debug, Default)]
struct Inputs {
    queue: VecDeque<Input>,
    /// The last consumed input, repeated while the queue is empty. Its tick
    /// is the `ack`.
    last: Input,
    /// Highest tick accepted, so duplicates and reorders are dropped.
    received: Tick,
}

impl Inputs {
    fn push(&mut self, input: Input) {
        if input.tick <= self.received {
            return;
        }
        self.received = input.tick;
        if self.queue.len() == MAX_QUEUED {
            self.queue.pop_front();
        }
        self.queue.push_back(input);
    }

    /// A repeat of `last` never jumps: one press is one jump.
    fn next(&mut self) -> Input {
        match self.queue.pop_front() {
            Some(i) => {
                self.last = i;
                i
            }
            None => Input {
                jump: false,
                ..self.last
            },
        }
    }

    /// A fresh client numbers its inputs from 1 again.
    fn restart(&mut self) {
        *self = Inputs {
            last: Input {
                yaw: self.last.yaw,
                ..Input::default()
            },
            ..Inputs::default()
        };
    }
}

#[derive(Debug)]
pub struct Room {
    rng: Rng,
    now: Tick,
    /// Never reused.
    next_id: u32,
    numbered: bool,
    initial_id: u32,
    config: LobbyConfig,
    host: Option<PlayerId>,
    humans: BTreeMap<PlayerId, Human>,
    /// Stable bot ids, grown as rounds need more.
    bots: Vec<PlayerId>,
    stage: Stage,
    /// The host stopped the clock: `now` runs on, every deadline with it.
    paused: bool,
}

impl Room {
    /// The shell seeds the room from OS entropy. `LobbyConfig::seed`
    /// overrides it at `Start`.
    pub fn new(seed: u64) -> Room {
        Room {
            rng: Rng::new(seed),
            now: Tick(0),
            next_id: 1,
            numbered: false,
            // Reused room numbers must not reclaim a previous host's tab.
            initial_id: 1 + (seed as u32 & 0x7fff_ffff),
            config: LobbyConfig::default(),
            host: None,
            humans: BTreeMap::new(),
            bots: Vec::new(),
            stage: Stage::Lobby,
            paused: false,
        }
    }

    /// Create an empty room, request a seat, or resume via Hello. A resume of a
    /// known player reclaims it under the hello's name, and if that player
    /// still had a socket the step closes it. Whoever comes to an empty room
    /// by its link hosts it, like its creator, but `Create` never lands in a
    /// room someone else has taken. A resume of a seat since given up asks
    /// for a new one.
    pub fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step, WireError> {
        let mut step = Step::default();
        let open = !self.is_empty()
            && self.humans.len() < usize::from(capacity(self.config.players))
            && !matches!(self.phase(), Phase::Hiding { .. } | Phase::Seeking { .. });
        let (name, resumed) = match wire::decode(hello)? {
            ClientMsg::Create(name)
            | ClientMsg::Join(name)
            | ClientMsg::Hello {
                name,
                resume: Some(_),
            } if self.is_empty() => {
                self.numbered = true;
                self.next_id = self.initial_id;
                (name, None)
            }
            ClientMsg::Hello {
                name,
                resume: Some(id),
            } if self.humans.contains_key(&id) => (name, Some(id)),
            ClientMsg::Join(name)
            | ClientMsg::Hello {
                name,
                resume: Some(_),
            } if open => (name, None),
            // Existing unnumbered clients use Hello for both creation and spectating.
            ClientMsg::Hello { name, resume: None } if !self.numbered => (name, None),
            ClientMsg::Create(_) | ClientMsg::Join(_) | ClientMsg::Hello { .. } => {
                step.push(To::One(conn), &ServerMsg::Unavailable);
                step.close.push(conn);
                return Ok(step);
            }
            _ => return Err(WireError::Unexpected),
        };
        // Keep the fallback name short even when the room uses a random ID base.
        let offset = self.id_offset();
        let you = match resumed {
            Some(id) => {
                let human = self.humans.get_mut(&id).expect("checked above");
                if let Presence::Connected(old) = human.presence {
                    step.push(To::One(old), &ServerMsg::Replaced);
                    step.close.push(old);
                }
                human.presence = Presence::Connected(conn);
                human.name = clean_name(&name, id.0 - offset);
                if let Some(inputs) = self.inputs_mut(id) {
                    inputs.restart();
                }
                id
            }
            None => {
                let id = self.mint();
                let name = clean_name(&name, id.0 - offset);
                self.humans.insert(
                    id,
                    Human {
                        name,
                        presence: Presence::Connected(conn),
                        plays: None,
                    },
                );
                self.host.get_or_insert(id);
                id
            }
        };
        let roster = self.roster();
        step.push(
            To::One(conn),
            &ServerMsg::Welcome {
                you,
                host: self.host,
                config: self.config,
                roster: roster.clone(),
            },
        );
        if let Stage::Round(r) = &self.stage {
            step.push(
                To::One(conn),
                &ServerMsg::RoundStart {
                    world: r.world.clone(),
                    tuning: r.tuning,
                    roster,
                },
            );
        }
        if self.paused {
            step.push(To::One(conn), &ServerMsg::Paused(true));
        }
        self.push_roster(&mut step);
        Ok(step)
    }

    /// Handles any later frame. An `Err` means the client broke the protocol:
    /// the shell closes that socket and calls `leave`.
    pub fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, WireError> {
        let from = self.player_of(conn).ok_or(WireError::Unexpected)?;
        let mut step = Step::default();
        match wire::decode(bytes)? {
            ClientMsg::Hello { .. } | ClientMsg::Create(_) | ClientMsg::Join(_) => {
                return Err(WireError::Unexpected);
            }
            ClientMsg::Rename(name) => {
                self.humans.get_mut(&from).expect("connected").name =
                    clean_name(&name, from.0 - self.id_offset());
                self.push_roster(&mut step);
            }
            ClientMsg::Pick(plays) => {
                self.humans.get_mut(&from).expect("connected").plays = plays;
                self.push_roster(&mut step);
            }
            ClientMsg::Input(input) => {
                if let Some(inputs) = self.inputs_mut(from) {
                    inputs.push(input.clamped());
                }
            }
            ClientMsg::Configure(config) => match self.lobby_gate(from) {
                Err(why) => step.push(To::One(conn), &ServerMsg::Refused(why)),
                Ok(()) if !valid(&config) => {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::BadConfig));
                }
                Ok(()) => {
                    self.config = config;
                    self.push_roster(&mut step);
                }
            },
            ClientMsg::Start => match self.lobby_gate(from) {
                Err(why) => step.push(To::One(conn), &ServerMsg::Refused(why)),
                Ok(()) => {
                    if let Some(seed) = self.config.seed {
                        self.rng = Rng::new(seed);
                    }
                    let until = self.now.plus(secs(COUNTDOWN_SECS));
                    self.stage = Stage::Starting { until };
                }
            },
            ClientMsg::Leave => {
                self.remove_humans(&[from], &mut step);
                step.close.push(conn);
            }
            ClientMsg::SitOut => {
                let seated = match &mut self.stage {
                    Stage::Round(r) => r.remove(from),
                    Stage::Lobby | Stage::Starting { .. } => false,
                };
                if seated {
                    self.settle(&mut step);
                    self.push_roster(&mut step);
                } else {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotInRound));
                }
            }
            ClientMsg::ToLobby => {
                if self.host != Some(from) {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotHost));
                } else if !matches!(self.stage, Stage::Lobby) {
                    self.stage = Stage::Lobby;
                    self.set_paused(false, &mut step);
                    self.push_roster(&mut step);
                }
            }
            ClientMsg::Pause(on) => {
                if self.host != Some(from) {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotHost));
                } else if on && matches!(self.stage, Stage::Lobby) {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotInRound));
                } else {
                    self.set_paused(on, &mut step);
                }
            }
        }
        Ok(step)
    }

    /// The socket closed. Its player freezes for the grace period. A no-op
    /// for a connection that no longer holds a player.
    pub fn leave(&mut self, conn: ConnId) -> Step {
        let mut step = Step::default();
        let Some(id) = self.player_of(conn) else {
            return step;
        };
        let until = self.now.plus(GRACE_TICKS);
        if let Some(h) = self.humans.get_mut(&id) {
            h.presence = Presence::Grace { until };
        }
        if let Some(inputs) = self.inputs_mut(id) {
            inputs.queue.clear();
            inputs.last.mv = Vec2::ZERO;
        }
        self.push_roster(&mut step);
        step
    }

    /// Advances exactly one 50 ms step.
    pub fn tick(&mut self) -> Step {
        let mut step = Step::default();
        self.now = self.now.plus(1);
        self.expire_grace(&mut step);
        if self.paused {
            self.hold();
        } else {
            self.advance(&mut step);
        }
        self.push_snapshots(&mut step);
        step
    }

    pub fn now(&self) -> Tick {
        self.now
    }

    pub fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Lobby => Phase::Lobby,
            Stage::Starting { until } => Phase::Starting { until: *until },
            Stage::Round(r) => r.clock.phase(),
        }
    }

    pub fn host(&self) -> Option<PlayerId> {
        self.host
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// No players at all, not even one within its reconnect grace. A shell
    /// stops such a room once it holds no sockets either.
    pub fn is_empty(&self) -> bool {
        self.humans.is_empty()
    }

    /// The room as the room list shows it.
    pub fn summary(&self) -> rooms::Summary {
        rooms::Summary {
            capacity: capacity(self.config.players),
            players: self.humans.len().min(u8::MAX as usize) as u8,
            host: self
                .host
                .and_then(|h| self.humans.get(&h))
                .map(|h| h.name.clone()),
            stage: match self.phase() {
                Phase::Lobby | Phase::Starting { .. } => rooms::Stage::Lobby,
                Phase::Hiding { .. } | Phase::Seeking { .. } => rooms::Stage::Playing,
                Phase::Results { .. } => rooms::Stage::Results,
            },
        }
    }

    pub fn config(&self) -> LobbyConfig {
        self.config
    }

    pub fn world(&self) -> Option<&World> {
        self.round().map(|r| &r.world)
    }

    /// Every avatar, unfiltered, in id order.
    pub fn avatars(&self) -> Vec<AvatarState> {
        self.round()
            .map(|r| r.avatars.values().map(|a| a.state).collect())
            .unwrap_or_default()
    }

    fn round(&self) -> Option<&Round> {
        match &self.stage {
            Stage::Round(r) => Some(r),
            Stage::Lobby | Stage::Starting { .. } => None,
        }
    }

    pub fn roster(&self) -> Vec<Member> {
        let round = self.round();
        let mut lobby_seats = usize::from(capacity(self.config.players));
        let mut out: Vec<Member> = self
            .humans
            .iter()
            .map(|(&id, h)| {
                let online = matches!(h.presence, Presence::Connected(_));
                let playing = match round {
                    Some(r) => r.avatars.contains_key(&id),
                    None if online && lobby_seats > 0 => {
                        lobby_seats -= 1;
                        true
                    }
                    None => false,
                };
                Member {
                    id,
                    name: h.name.clone(),
                    control: Control::Human,
                    seat: if playing {
                        Seat::Playing
                    } else {
                        Seat::Spectating
                    },
                    link: if online { Link::Online } else { Link::Away },
                    plays: h.plays,
                }
            })
            .collect();
        if let Some(r) = round {
            for (k, id) in self.bots.iter().enumerate() {
                if r.avatars.contains_key(id) {
                    out.push(Member {
                        id: *id,
                        name: format!("Bot {}", k + 1),
                        control: Control::Bot,
                        seat: Seat::Playing,
                        link: Link::Online,
                        plays: None,
                    });
                }
            }
        }
        out
    }

    fn id_offset(&self) -> u32 {
        if self.numbered {
            self.initial_id - 1
        } else {
            0
        }
    }

    fn mint(&mut self) -> PlayerId {
        let id = PlayerId(self.next_id);
        self.next_id += 1;
        id
    }

    fn player_of(&self, conn: ConnId) -> Option<PlayerId> {
        self.humans
            .iter()
            .find(|(_, h)| matches!(h.presence, Presence::Connected(c) if c == conn))
            .map(|(id, _)| *id)
    }

    fn connected(&self) -> impl Iterator<Item = (PlayerId, ConnId)> + '_ {
        self.humans.iter().filter_map(|(id, h)| match h.presence {
            Presence::Connected(c) => Some((*id, c)),
            Presence::Grace { .. } => None,
        })
    }

    fn inputs_mut(&mut self, id: PlayerId) -> Option<&mut Inputs> {
        let Stage::Round(r) = &mut self.stage else {
            return None;
        };
        match &mut r.avatars.get_mut(&id)?.driver {
            Driver::Human(inputs) => Some(inputs),
            Driver::Bot(_) => None,
        }
    }

    fn lobby_gate(&self, from: PlayerId) -> Result<(), Refusal> {
        if self.host != Some(from) {
            Err(Refusal::NotHost)
        } else if !matches!(self.stage, Stage::Lobby) {
            Err(Refusal::NotInLobby)
        } else {
            Ok(())
        }
    }

    /// Seats the connected humans, up to the room's capacity, and bots for
    /// the rest of `config.players` on a fresh world, with
    /// `rules::santas` of them drawn as Santa. Falls back to the lobby
    /// when no human is here to play.
    fn start_round(&mut self, step: &mut Step) {
        let players = usize::from(self.config.players);
        let mut seated: Vec<PlayerId> = self
            .connected()
            .map(|(id, _)| id)
            .take(usize::from(capacity(self.config.players)))
            .collect();
        if seated.is_empty() {
            self.stage = Stage::Lobby;
            self.push_roster(step);
            return;
        }
        while self.bots.len() < players.saturating_sub(seated.len()) {
            let id = self.mint();
            self.bots.push(id);
        }
        seated.extend(self.bots.iter().take(players.saturating_sub(seated.len())));
        let santas = rules::santas(self.config.players, self.config.difficulty);
        let mut tuning = Tuning::draw(
            self.config.ease,
            santas,
            self.config.difficulty,
            &mut self.rng,
        );
        let world = World::for_map(self.config.map, self.rng.next_u64(), tuning.houses.into());
        tuning.sleigh_top *= world.sky;
        let nav = NavGrid::new(&world);

        let plays = |id: PlayerId| self.humans.get(&id).and_then(|h| h.plays);
        let wants: BTreeMap<PlayerId, Role> = seated
            .iter()
            .filter_map(|&id| {
                let role = match plays(id)? {
                    Part::Santa => Role::Seeker,
                    Part::Hider(_) => Role::Hider,
                };
                Some((id, role))
            })
            .collect();
        let places = seat(&seated, santas, &wants, &mut self.rng, &world);
        let mut avatars = BTreeMap::new();
        for &Place { id, role, pos } in &places {
            let driver = if self.humans.contains_key(&id) {
                Driver::Human(Inputs::default())
            } else {
                Driver::Bot(Box::new(Brain::new(role, self.config.difficulty)))
            };
            // Spawn points clear one walker. Settle the wider team before
            // sending the first snapshot, while Santa is still waiting.
            let mut body = Body {
                pos,
                ..Body::default()
            };
            if role == Role::Seeker {
                body = crate::physics::step(
                    body,
                    &Input::default(),
                    crate::physics::Stride::fly(0.0),
                    &world,
                );
            }
            let state = AvatarState {
                id,
                body,
                role,
                status: Status::Active,
                costume: match plays(id) {
                    Some(Part::Hider(c)) => c,
                    _ => Costume::of(id),
                },
                score: Score::default(),
            };
            avatars.insert(
                id,
                Avatar {
                    state,
                    driver,
                    safe_until: Tick(0),
                    thaws_at: Tick(0),
                },
            );
        }
        let until = self.now.plus(secs(self.config.hide_secs.into()));
        let sent = world.clone();
        let gifts = Gifts::new(&world, tuning.unwrap_secs, &mut self.rng);
        self.stage = Stage::Round(Box::new(Round {
            world,
            nav,
            clock: Clock::Hiding { until },
            avatars,
            tuning,
            gifts,
            releases: Vec::new(),
        }));
        let msg = ServerMsg::RoundStart {
            world: sent,
            tuning,
            roster: self.roster(),
        };
        step.push(To::All, &msg);
        self.push_roster(step);
    }

    fn expire_grace(&mut self, step: &mut Step) {
        let now = self.now;
        let gone: Vec<PlayerId> = self
            .humans
            .iter()
            .filter(|(_, h)| matches!(h.presence, Presence::Grace { until } if until <= now))
            .map(|(id, _)| *id)
            .collect();
        if !gone.is_empty() {
            self.remove_humans(&gone, step);
        }
    }

    /// Takes players out of the room and their avatars out of any round. A
    /// departing host hands the room to the earliest connected human, or
    /// failing that the earliest one still within grace. The last to go
    /// takes the game along: a shell may hand an emptied room its next
    /// player before it stops the room.
    fn remove_humans(&mut self, gone: &[PlayerId], step: &mut Step) {
        for id in gone {
            self.humans.remove(id);
            if let Stage::Round(r) = &mut self.stage {
                r.remove(*id);
            }
        }
        if self.host.is_some_and(|h| gone.contains(&h)) {
            let next = self
                .connected()
                .map(|(id, _)| id)
                .next()
                .or_else(|| self.humans.keys().next().copied());
            self.host = next;
        }
        if self.is_empty() {
            *self = Room::new(self.rng.next_u64());
            return;
        }
        self.settle(step);
        self.push_roster(step);
    }

    /// Ends a live round whose seekers are all gone or whose hiders are all
    /// frozen.
    fn settle(&mut self, step: &mut Step) {
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        if let Clock::Results { .. } = r.clock {
            return;
        }
        let santa_left = r.avatars.values().any(|a| a.state.role == Role::Seeker);
        let hider_free = r
            .avatars
            .values()
            .any(|a| a.state.role == Role::Hider && a.state.status == Status::Active);
        if !santa_left || !hider_free {
            r.finish(self.now, step);
        }
    }

    fn advance(&mut self, step: &mut Step) {
        let now = self.now;
        let r = match &mut self.stage {
            Stage::Lobby => return,
            Stage::Starting { until } => {
                if now >= *until {
                    self.start_round(step);
                }
                return;
            }
            Stage::Round(r) => r,
        };
        if let Clock::Results { until, .. } = r.clock {
            if now >= until {
                self.start_round(step);
            }
            return;
        }
        r.simulate(now, &mut self.rng);
        if let Clock::Seeking { .. } = r.clock {
            r.thaw(now, step);
            r.deliver(now, &mut self.rng, step);
            r.catch(now, step);
        }
        self.release(step);
        self.settle(step);
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        match r.clock {
            Clock::Hiding { until } if now >= until => {
                let seek = secs(self.config.seek_secs.into());
                r.clock = Clock::Seeking {
                    until: now.plus(seek),
                };
            }
            Clock::Seeking { until } if now >= until => r.finish(now, step),
            _ => {}
        }
    }

    /// A new bot hider comes out of each house whose gift has unwrapped,
    /// in a costume drawn from the room's `rng`, while the round has room
    /// for it.
    fn release(&mut self, step: &mut Step) {
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        let houses = std::mem::take(&mut r.releases);
        let mut freed = Vec::new();
        for house in houses {
            let full = match &self.stage {
                Stage::Round(r) => r.avatars.len() >= usize::from(MAX_PLAYERS),
                Stage::Lobby | Stage::Starting { .. } => true,
            };
            if full {
                continue;
            }
            let id = self.mint();
            self.bots.push(id);
            let costume = Costume::WARDROBE[self.rng.below(Costume::WARDROBE.len())];
            let difficulty = self.config.difficulty;
            let Stage::Round(r) = &mut self.stage else {
                return;
            };
            let Some(h) = r.world.houses.get(usize::from(house)).copied() else {
                continue;
            };
            let state = AvatarState {
                id,
                body: Body {
                    pos: h.door,
                    yaw: h.facing,
                    ..Body::default()
                },
                role: Role::Hider,
                status: Status::Active,
                costume,
                score: Score::default(),
            };
            r.avatars.insert(
                id,
                Avatar {
                    state,
                    driver: Driver::Bot(Box::new(Brain::new(Role::Hider, difficulty))),
                    safe_until: Tick(0),
                    thaws_at: Tick(0),
                },
            );
            freed.push(ServerMsg::Freed { hider: id, house });
        }
        if freed.is_empty() {
            return;
        }
        // The roster first, so clients can name whoever came out.
        self.push_roster(step);
        for msg in &freed {
            step.push(To::All, msg);
        }
    }

    fn set_paused(&mut self, on: bool, step: &mut Step) {
        if self.paused != on {
            self.paused = on;
            step.push(To::All, &ServerMsg::Paused(on));
        }
    }

    /// One paused tick: nothing in the round moves, and every deadline
    /// moves on with `now` so a resume has exactly the time that was left.
    /// Each human's next input is still consumed so its ack keeps up.
    fn hold(&mut self) {
        let later = |t: &mut Tick| *t = t.plus(1);
        match &mut self.stage {
            Stage::Lobby => {}
            Stage::Starting { until } => later(until),
            Stage::Round(r) => {
                match &mut r.clock {
                    Clock::Hiding { until }
                    | Clock::Seeking { until }
                    | Clock::Results { until, .. } => later(until),
                }
                r.gifts.hold();
                for a in r.avatars.values_mut() {
                    later(&mut a.safe_until);
                    if let Driver::Human(inputs) = &mut a.driver {
                        inputs.next();
                    }
                }
            }
        }
    }

    fn push_roster(&self, step: &mut Step) {
        let msg = ServerMsg::Roster {
            host: self.host,
            config: self.config,
            roster: self.roster(),
        };
        step.push(To::All, &msg);
    }

    /// One snapshot per connection. While hiding, the seeker's has no
    /// hiders.
    fn push_snapshots(&self, step: &mut Step) {
        let phase = self.phase();
        for (id, conn) in self.connected() {
            let (avatars, ack, gifts) = match self.round() {
                None => (Vec::new(), Tick(0), Vec::new()),
                Some(r) => {
                    let mine = r.avatars.get(&id);
                    let blind = matches!(phase, Phase::Hiding { .. })
                        && mine.is_some_and(|a| a.state.role == Role::Seeker);
                    let avatars = r
                        .avatars
                        .values()
                        .filter(|a| !blind || a.state.role == Role::Seeker)
                        .map(|a| a.state)
                        .collect();
                    let ack = match mine.map(|a| &a.driver) {
                        Some(Driver::Human(inputs)) => inputs.last.tick,
                        _ => Tick(0),
                    };
                    let gifts = if blind {
                        Vec::new()
                    } else {
                        r.gifts.all().to_vec()
                    };
                    (avatars, ack, gifts)
                }
            };
            let msg = ServerMsg::Snapshot {
                tick: self.now,
                phase,
                ack,
                avatars,
                gifts,
            };
            step.push(To::One(conn), &msg);
        }
    }
}

impl Round {
    /// Takes `id` out of the round, dropping any gift it carried at its
    /// feet. Whether it was in it.
    fn remove(&mut self, id: PlayerId) -> bool {
        let Some(a) = self.avatars.remove(&id) else {
            return false;
        };
        self.gifts.drop_from(id, a.state.body, &self.world);
        true
    }

    /// Gifts picked up, delivered, and unwrapped this tick. A gift that
    /// unwraps owes its house a new friend, whom `Room::release` mints.
    fn deliver(&mut self, now: Tick, rng: &mut Rng, step: &mut Step) {
        let everyone: Vec<AvatarState> = self.avatars.values().map(|a| a.state).collect();
        for h in self.gifts.tick(now, &everyone, &self.world, rng) {
            match h {
                Happened::PickedUp { .. } => {}
                Happened::Delivered { gift, by, house } => {
                    self.tally(&[by], |s| s.gifts = s.gifts.saturating_add(1));
                    step.push(To::All, &ServerMsg::Delivered { gift, by, house });
                }
                Happened::Unwrapped { house } => self.releases.push(house),
            }
        }
    }

    /// Each frozen hider that an active hider has reached, in id order, or
    /// that has hung the round's `thaw_secs`, stands free again, safe from
    /// Santa for `THAW_GRACE_SECS`. One that thaws on its own is its own
    /// `by`.
    fn thaw(&mut self, now: Tick, step: &mut Step) {
        let rescuers: Vec<AvatarState> = self
            .avatars
            .values()
            .map(|a| a.state)
            .filter(|s| s.role == Role::Hider && s.status == Status::Active)
            .collect();
        let mut rescued_by = Vec::new();
        for a in self.avatars.values_mut() {
            if a.state.status != Status::Frozen {
                continue;
            }
            let rescuer = rescuers.iter().find(|r| can_thaw(r.body, a.state.body));
            let by = match rescuer {
                Some(r) => {
                    rescued_by.push(r.id);
                    r.id
                }
                None if now >= a.thaws_at => a.state.id,
                None => continue,
            };
            a.state.status = Status::Active;
            a.safe_until = now.plus(secs(THAW_GRACE_SECS));
            step.push(
                To::All,
                &ServerMsg::Thawed {
                    hider: a.state.id,
                    by,
                },
            );
        }
        self.tally(&rescued_by, |s| s.rescues = s.rescues.saturating_add(1));
    }

    /// Every active seeker tags the active hiders in its reach that are
    /// not fresh from a thaw, and each hangs frozen on the tree.
    fn catch(&mut self, now: Tick, step: &mut Step) {
        let seekers: Vec<AvatarState> = self
            .avatars
            .values()
            .map(|a| a.state)
            .filter(|s| s.role == Role::Seeker && s.status == Status::Active)
            .collect();
        let mut frozen: Vec<Body> = self
            .avatars
            .values()
            .filter(|a| a.state.status == Status::Frozen)
            .map(|a| a.state.body)
            .collect();
        let mut catchers = Vec::new();
        for a in self.avatars.values_mut() {
            if a.state.role != Role::Hider || a.state.status != Status::Active || now < a.safe_until
            {
                continue;
            }
            let Some(by) = seekers
                .iter()
                .find(|k| can_catch(k.body, a.state.body, &self.world, self.tuning))
            else {
                continue;
            };
            self.gifts.drop_from(a.state.id, a.state.body, &self.world);
            a.state.status = Status::Frozen;
            a.thaws_at = now.plus(secs(self.tuning.thaw_secs.into()));
            a.state.body = hung_on_tree(free_slot(&frozen));
            frozen.push(a.state.body);
            catchers.push(by.id);
            let msg = ServerMsg::Caught {
                hider: a.state.id,
                by: by.id,
            };
            step.push(To::All, &msg);
        }
        self.tally(&catchers, |s| s.catches = s.catches.saturating_add(1));
    }

    /// Applies `add` to the score of each of `ids`, once per mention.
    fn tally(&mut self, ids: &[PlayerId], add: impl Fn(&mut Score)) {
        for id in ids {
            if let Some(a) = self.avatars.get_mut(id) {
                add(&mut a.state.score);
            }
        }
    }

    fn finish(&mut self, now: Tick, step: &mut Step) {
        self.clock = Clock::Results {
            until: now.plus(RESULTS_TICKS),
        };
        step.push(To::All, &ServerMsg::RoundEnd);
    }

    /// Moves every avatar one step. Bots decide from the state at the start
    /// of the tick, so avatar order does not change what they see.
    fn simulate(&mut self, now: Tick, rng: &mut Rng) {
        let everyone: Vec<AvatarState> = self.avatars.values().map(|a| a.state).collect();
        let phase = self.clock.phase();
        for a in self.avatars.values_mut() {
            let input = match &mut a.driver {
                Driver::Human(inputs) => inputs.next(),
                Driver::Bot(brain) => {
                    let senses = Senses {
                        me: a.state,
                        now,
                        phase,
                        avatars: &everyone,
                        world: &self.world,
                        nav: &self.nav,
                        tuning: self.tuning,
                        gifts: self.gifts.all(),
                    };
                    brain.think(&senses, rng).clamped()
                }
            };
            let carrying = self
                .gifts
                .all()
                .iter()
                .any(|g| g.carrier() == Some(a.state.id));
            a.state.body = advance(phase, &a.state, self.tuning, carrying, &input, &self.world);
        }
    }
}

/// Where a player starts a round, and as what.
#[derive(Copy, Clone, Debug)]
struct Place {
    id: PlayerId,
    role: Role,
    pos: Vec2,
}

/// Where each player starts and as what. `santas` of `players`, drawn
/// uniformly from `rng` whether human or bot, seek; everyone else hides,
/// and someone always does. Santas take the first spawns, so the first
/// takes the spawn set apart for it; a player beyond the world's spawns
/// starts beside one.
/// A player in `wants` is drawn first for the role it asked for: those
/// asking to seek fill Santa's seats before anyone else, and those asking
/// to hide seek only if nobody else is left to.
fn seat(
    players: &[PlayerId],
    santas: u8,
    wants: &BTreeMap<PlayerId, Role>,
    rng: &mut Rng,
    world: &World,
) -> Vec<Place> {
    let spot = |i: usize| -> Vec2 {
        let n = world.spawns.len().max(1);
        let base = world
            .spawns
            .get(i % n)
            .copied()
            .unwrap_or(world.bounds.center());
        let ring = (i / n) as f32;
        base + Vec2::new(ring * 0.8, 0.0)
    };
    let santas = usize::from(santas)
        .min(players.len().saturating_sub(1))
        .max(1);
    let want = |p: &&PlayerId| wants.get(p).copied();
    let groups = [Some(Role::Seeker), None, Some(Role::Hider)].map(|w| {
        players
            .iter()
            .filter(|p| want(p) == w)
            .copied()
            .collect::<Vec<_>>()
    });
    // Each group in turn fills what is left of Santa's seats, drawn at random.
    let (mut seekers, mut hiders) = (Vec::new(), Vec::new());
    for mut group in groups {
        let take = santas.saturating_sub(seekers.len()).min(group.len());
        for i in 0..take {
            let j = i + rng.below(group.len() - i);
            group.swap(i, j);
        }
        hiders.extend(group.split_off(take));
        seekers.extend(group);
    }
    seekers
        .into_iter()
        .chain(hiders)
        .enumerate()
        .map(|(i, id)| Place {
            id,
            role: if i < santas {
                Role::Seeker
            } else {
                Role::Hider
            },
            pos: spot(i),
        })
        .collect()
}

fn valid(c: &LobbyConfig) -> bool {
    (MIN_PLAYERS..=MAX_PLAYERS).contains(&c.players)
        && c.hide_secs >= 1
        && c.seek_secs >= 1
        && c.ease <= MAX_EASE
}

fn clean_name(raw: &str, number: u32) -> String {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        format!("Player {number}")
    } else {
        name
    }
}

#[cfg(test)]
mod tests;

impl lightrooms::Game for Room {
    type Frame = Frame;
    type Error = WireError;
    const MAX_CLIENT_FRAME: usize = crate::wire::MAX_CLIENT_FRAME;
    const MAX_SERVER_FRAME: usize = crate::wire::MAX_SERVER_FRAME;

    fn new(seed: u64) -> Room {
        Room::new(seed)
    }

    fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step, WireError> {
        Room::join(self, conn, hello)
    }

    fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, WireError> {
        Room::frame(self, conn, bytes)
    }

    fn leave(&mut self, conn: ConnId) -> Step {
        Room::leave(self, conn)
    }

    fn tick(&mut self) -> Step {
        Room::tick(self)
    }

    fn summary(&self) -> lightrooms::rooms::Summary {
        Room::summary(self)
    }

    fn is_empty(&self) -> bool {
        Room::is_empty(self)
    }

    fn full() -> Frame {
        crate::rooms::full()
    }
}
