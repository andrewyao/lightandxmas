//! The client half of the protocol.
//!
//! One `Replica` per connection. It holds what the room last said, predicts
//! the local avatar, and interpolates everyone else. The shell forwards
//! bytes, calls `input` once per 50 ms client tick, and reads `view`.
//!
//! Prediction: every unacked `Input` stays in `pending`. On each snapshot
//! the local avatar restarts from the server's position and replays
//! `pending` through `physics::step`, the function the room runs, so with
//! steady delivery the prediction equals the server's result exactly.
//!
//! The crate has no clock, so the shell passes `now_ms` (any monotonic
//! milliseconds) to `receive` and `view` for interpolation.

use std::collections::VecDeque;

use crate::costume::Costume;
use crate::geom::Vec2;
use crate::gifts::{Gift, GiftId};
use crate::model::{
    AvatarState, Body, Control, Input, LobbyConfig, Member, Phase, PlayerId, Refusal, Role, Status,
    Tick,
};
use crate::rules::{TICK_HZ, Tuning, advance};
use crate::score::{Standing, standings};
use crate::wire::{self, ClientMsg, Frame, ServerMsg, WireError};
use crate::world::World;

const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// Other avatars render this far behind the newest snapshot.
const INTERP_MS: f64 = 100.0;
const KEPT_SNAPSHOTS: usize = 10;
/// Unacked inputs beyond this drop the oldest. The room keeps far fewer.
const MAX_PENDING: usize = 64;
/// A clock sample this far off the estimate replaces it outright.
const CLOCK_SNAP_MS: f64 = 250.0;

/// Something the HUD may want to toast. Every frame updates the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Roster,
    RoundStart,
    /// A seeker caught `hider`, who stands frozen until thawed.
    Caught {
        hider: PlayerId,
        by: PlayerId,
    },
    RoundEnd,
    Refused(Refusal),
    /// A newer socket resumed this player; this one is about to close.
    Replaced,
    Thawed {
        hider: PlayerId,
        by: PlayerId,
    },
    /// The host paused the room, or resumed it.
    Paused(bool),
    /// `by` brought `gift` to the door of `World::houses[house]`.
    Delivered {
        gift: GiftId,
        by: PlayerId,
        house: u8,
    },
    /// A new friend, `hider`, came out of `World::houses[house]`.
    Freed {
        hider: PlayerId,
        house: u8,
    },
}

/// One avatar as the engine should draw it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AvatarView {
    pub id: PlayerId,
    pub body: Body,
    pub role: Role,
    pub status: Status,
    pub control: Control,
    pub costume: Costume,
}

/// Everything the engine and HUD read for one frame.
#[derive(Debug)]
pub struct ViewState<'a> {
    pub you: PlayerId,
    pub host: Option<PlayerId>,
    pub config: LobbyConfig,
    pub roster: &'a [Member],
    pub phase: Phase,
    /// `None` in the lobby.
    pub world: Option<&'a World>,
    /// Your avatar, predicted. `None` while spectating or in the lobby.
    pub me: Option<AvatarView>,
    /// Everyone else, interpolated. While hiding, a seeker receives none.
    pub others: Vec<AvatarView>,
    /// Hiders not frozen.
    pub hiders_left: usize,
    /// Until the current phase's deadline, by the estimated server clock.
    pub seconds_left: f32,
    /// The round's numbers, drawn from the lobby's ease at Start, as
    /// prediction runs them.
    pub tuning: Tuning,
    /// The host stopped the room: nothing moves and the clock stands.
    pub paused: bool,
    /// Every gift in the round, as the newest snapshot has them.
    pub gifts: &'a [Gift],
    /// The newest snapshot's tick, to read gift progress against.
    pub tick: Tick,
    /// Everyone in the newest snapshot, ranked by points.
    pub standings: Vec<Standing>,
}

impl ViewState<'_> {
    /// The gift you carry, if any.
    pub fn carrying(&self) -> Option<&Gift> {
        self.gifts.iter().find(|g| g.carrier() == Some(self.you))
    }

    /// How far along you are picking up a gift, 0 to 1, if you are.
    pub fn picking_up(&self) -> Option<f32> {
        self.gifts
            .iter()
            .filter_map(|g| g.pickup(self.tick))
            .find(|(by, _)| *by == self.you)
            .map(|(_, part)| part)
    }

    /// The seeker's screen stays black while hiders hide.
    pub fn blind(&self) -> bool {
        matches!(self.phase, Phase::Hiding { .. })
            && self.me.is_some_and(|m| m.role == Role::Seeker)
    }
}

#[derive(Debug)]
struct Snapshot {
    tick: Tick,
    avatars: Vec<AvatarState>,
    gifts: Vec<Gift>,
}

#[derive(Debug)]
pub struct Replica {
    you: PlayerId,
    host: Option<PlayerId>,
    config: LobbyConfig,
    roster: Vec<Member>,
    phase: Phase,
    /// The round's world. `None` in the lobby.
    world: Option<World>,
    /// The round's numbers, from its `RoundStart`.
    tuning: Tuning,
    /// Oldest first.
    snapshots: VecDeque<Snapshot>,
    /// Unacked inputs, oldest first.
    pending: VecDeque<Input>,
    next_input: u32,
    /// The local avatar: server state plus `pending` replayed.
    predicted: Option<AvatarState>,
    /// Estimated `local_ms - server_tick * TICK_MS`.
    clock: Option<f64>,
    paused: bool,
}

impl Replica {
    /// The first frame on every socket. `resume` is the id from an earlier
    /// `Replica` of this room, to reclaim its avatar after a reload.
    pub fn hello(name: &str, resume: Option<PlayerId>) -> Frame {
        wire::frame(&ClientMsg::Hello {
            name: name.to_owned(),
            resume,
        })
    }

    /// Claim an empty room or fail if another host got there first.
    pub fn create(name: &str) -> Frame {
        wire::frame(&ClientMsg::Create(name.into()))
    }

    /// Request a human seat, or host the room if nobody is in it.
    pub fn join(name: &str) -> Frame {
        wire::frame(&ClientMsg::Join(name.into()))
    }

    pub fn rename(name: &str) -> Frame {
        wire::frame(&ClientMsg::Rename(name.into()))
    }

    /// The part to ask for from the next round on, or `None` for what
    /// the draw gives.
    pub fn pick(part: Option<crate::model::Part>) -> Frame {
        wire::frame(&ClientMsg::Pick(part))
    }

    pub fn configure(config: LobbyConfig) -> Frame {
        wire::frame(&ClientMsg::Configure(config))
    }

    pub fn start() -> Frame {
        wire::frame(&ClientMsg::Start)
    }

    /// Host only: end the round and go back to the lobby.
    pub fn to_lobby() -> Frame {
        wire::frame(&ClientMsg::ToLobby)
    }

    /// Leave the room for good. The room closes the socket in reply.
    pub fn leave() -> Frame {
        wire::frame(&ClientMsg::Leave)
    }

    /// Leave the running round but stay in the room for the next one.
    pub fn sit_out() -> Frame {
        wire::frame(&ClientMsg::SitOut)
    }

    /// Host only: stop or restart the whole room's clock.
    pub fn pause(on: bool) -> Frame {
        wire::frame(&ClientMsg::Pause(on))
    }

    /// Builds a replica from the room's first frame, which is `Welcome`.
    pub fn new(welcome: &[u8]) -> Result<Replica, WireError> {
        let ServerMsg::Welcome {
            you,
            host,
            config,
            roster,
        } = wire::decode(welcome)?
        else {
            return Err(WireError::Unexpected);
        };
        Ok(Replica {
            you,
            host,
            config,
            roster,
            phase: Phase::Lobby,
            world: None,
            tuning: Tuning::default(),
            snapshots: VecDeque::new(),
            pending: VecDeque::new(),
            next_input: 1,
            predicted: None,
            clock: None,
            paused: false,
        })
    }

    pub fn you(&self) -> PlayerId {
        self.you
    }

    /// Applies one frame from the room. Call it from the socket handler, not
    /// the render loop, so a throttled tab still tracks the room.
    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> Result<Option<Event>, WireError> {
        Ok(match wire::decode_server(bytes)? {
            ServerMsg::Welcome { .. } | ServerMsg::Unavailable | ServerMsg::Full => {
                return Err(WireError::Unexpected);
            }
            ServerMsg::Roster {
                host,
                config,
                roster,
            } => {
                self.host = host;
                self.config = config;
                self.roster = roster;
                Some(Event::Roster)
            }
            ServerMsg::RoundStart {
                world,
                tuning,
                roster,
            } => {
                self.world = Some(world);
                self.tuning = tuning;
                self.roster = roster;
                self.snapshots.clear();
                self.pending.clear();
                self.predicted = None;
                Some(Event::RoundStart)
            }
            ServerMsg::Snapshot {
                tick,
                phase,
                ack,
                avatars,
                gifts,
            } => {
                self.observe_clock(tick, now_ms);
                self.phase = phase;
                if matches!(phase, Phase::Lobby | Phase::Starting { .. }) {
                    self.world = None;
                }
                self.reconcile(ack, &avatars, &gifts);
                self.snapshots.push_back(Snapshot {
                    tick,
                    avatars,
                    gifts,
                });
                if self.snapshots.len() > KEPT_SNAPSHOTS {
                    self.snapshots.pop_front();
                }
                None
            }
            ServerMsg::Caught { hider, by } => Some(Event::Caught { hider, by }),
            ServerMsg::RoundEnd => Some(Event::RoundEnd),
            ServerMsg::Refused(why) => Some(Event::Refused(why)),
            ServerMsg::Replaced => Some(Event::Replaced),
            ServerMsg::Thawed { hider, by } => Some(Event::Thawed { hider, by }),
            ServerMsg::Paused(on) => {
                self.paused = on;
                Some(Event::Paused(on))
            }
            ServerMsg::Delivered { gift, by, house } => Some(Event::Delivered { gift, by, house }),
            ServerMsg::Freed { hider, house } => Some(Event::Freed { hider, house }),
        })
    }

    /// One client tick of intent: `mv.x` forward, `mv.y` strafe-right, both
    /// clamped to unit length, whether Jump was pressed, and a flyer's
    /// `climb` (see `Input`). Moves the prediction and returns the frame to
    /// send, or `None` when you have no avatar.
    pub fn input(&mut self, mv: Vec2, yaw: f32, jump: bool, climb: Option<f32>) -> Option<Frame> {
        let me = self.predicted?;
        let world = self.world.as_ref()?;
        let input = Input {
            tick: Tick(self.next_input),
            mv,
            yaw,
            jump,
            climb,
        }
        .clamped();
        self.next_input += 1;
        if !self.paused {
            let carrying = self.carrying(me.id);
            let body = advance(self.phase, &me, self.tuning, carrying, &input, world);
            self.predicted = Some(AvatarState { body, ..me });
        }
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(input);
        Some(wire::frame(&ClientMsg::Input(input)))
    }

    /// Whether `id` carries a gift, as the newest snapshot has it.
    fn carrying(&self, id: PlayerId) -> bool {
        self.snapshots
            .back()
            .is_some_and(|s| s.gifts.iter().any(|g| g.carrier() == Some(id)))
    }

    fn reconcile(&mut self, ack: Tick, avatars: &[AvatarState], gifts: &[Gift]) {
        while self.pending.front().is_some_and(|i| i.tick <= ack) {
            self.pending.pop_front();
        }
        let (Some(server), Some(world)) = (
            avatars.iter().find(|a| a.id == self.you).copied(),
            self.world.as_ref(),
        ) else {
            self.predicted = None;
            return;
        };
        let mut me = server;
        let carrying = gifts.iter().any(|g| g.carrier() == Some(self.you));
        // The room consumes inputs sent while paused without moving anyone.
        let replayed = if self.paused { 0 } else { self.pending.len() };
        for input in self.pending.iter().take(replayed) {
            me.body = advance(self.phase, &me, self.tuning, carrying, input, world);
        }
        self.predicted = Some(me);
    }

    fn observe_clock(&mut self, tick: Tick, now_ms: f64) {
        let sample = now_ms - f64::from(tick.0) * TICK_MS;
        self.clock = Some(match self.clock {
            Some(c) if (sample - c).abs() < CLOCK_SNAP_MS => c + (sample - c) * 0.1,
            _ => sample,
        });
    }

    fn server_ticks(&self, now_ms: f64) -> f64 {
        match (self.clock, self.snapshots.back()) {
            (Some(c), _) => (now_ms - c) / TICK_MS,
            (None, Some(s)) => f64::from(s.tick.0),
            (None, None) => 0.0,
        }
    }

    pub fn view(&self, now_ms: f64) -> ViewState<'_> {
        let control = |id: PlayerId| {
            let m = self.roster.iter().find(|m| m.id == id);
            m.map_or(Control::Human, |m| m.control)
        };
        let me = self.predicted.map(|s| AvatarView {
            id: s.id,
            body: s.body,
            role: s.role,
            status: s.status,
            control: Control::Human,
            costume: s.costume,
        });
        let at = self.server_ticks(now_ms) - INTERP_MS / TICK_MS;
        let others = match self.snapshots.back() {
            None => Vec::new(),
            Some(newest) => newest
                .avatars
                .iter()
                .filter(|a| a.id != self.you)
                .map(|a| AvatarView {
                    id: a.id,
                    body: self.interpolate(a, at),
                    role: a.role,
                    status: a.status,
                    control: control(a.id),
                    costume: a.costume,
                })
                .collect(),
        };
        let hiders_left = self.snapshots.back().map_or(0, |s| {
            s.avatars
                .iter()
                .filter(|a| a.role == Role::Hider && a.status == Status::Active)
                .count()
        });
        let deadline = match self.phase {
            Phase::Lobby => None,
            Phase::Starting { until }
            | Phase::Hiding { until }
            | Phase::Seeking { until }
            | Phase::Results { until } => Some(until),
        };
        // While paused each deadline moves a tick per tick, so reading it
        // against the newest snapshot rather than the running clock holds
        // the countdown still instead of flickering within a tick.
        let ticks_now = match (self.paused, self.snapshots.back()) {
            (true, Some(s)) => f64::from(s.tick.0),
            _ => self.server_ticks(now_ms),
        };
        let secs_until =
            |u: Tick| ((f64::from(u.0) - ticks_now) / f64::from(TICK_HZ)).max(0.0) as f32;
        let seconds_left = deadline.map_or(0.0, secs_until);
        ViewState {
            you: self.you,
            host: self.host,
            config: self.config,
            roster: &self.roster,
            phase: self.phase,
            world: self.world.as_ref(),
            me,
            others,
            hiders_left,
            seconds_left,
            tuning: self.tuning,
            paused: self.paused,
            gifts: self.snapshots.back().map_or(&[], |s| s.gifts.as_slice()),
            tick: self.snapshots.back().map_or(Tick(0), |s| s.tick),
            standings: self
                .snapshots
                .back()
                .map_or_else(Vec::new, |s| standings(&s.avatars)),
        }
    }

    /// `newest`'s body at server time `at`, blended between the two kept
    /// snapshots around it. Clamps at both ends.
    fn interpolate(&self, newest: &AvatarState, at: f64) -> Body {
        let body_at = |s: &Snapshot| s.avatars.iter().find(|a| a.id == newest.id).map(|a| a.body);
        let mut later: Option<(f64, Body)> = None;
        for s in self.snapshots.iter().rev() {
            let Some(body) = body_at(s) else { break };
            let t = f64::from(s.tick.0);
            if t <= at {
                return match later {
                    Some((lt, lb)) if lt > t => {
                        let fraction = ((at - t) / (lt - t)) as f32;
                        let pose = lerp(body, lb, fraction);
                        // A turn around a corner can sweep a deer through it
                        // even when both snapshots are clear.
                        if newest.role == Role::Seeker
                            && let Some(world) = &self.world
                            && !crate::physics::sleigh_fits(pose, world)
                        {
                            if fraction < 0.5 { body } else { lb }
                        } else {
                            pose
                        }
                    }
                    _ => body,
                };
            }
            later = Some((t, body));
        }
        later.map_or(newest.body, |(_, b)| b)
    }
}

fn lerp(a: Body, b: Body, t: f32) -> Body {
    let tau = std::f32::consts::TAU;
    let turn = (b.yaw - a.yaw).rem_euclid(tau);
    let turn = if turn > tau / 2.0 { turn - tau } else { turn };
    Body {
        pos: a.pos.lerp(b.pos, t),
        yaw: a.yaw + turn * t,
        y: a.y + (b.y - a.y) * t,
        vy: b.vy,
    }
}
