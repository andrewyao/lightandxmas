//! The shared vocabulary of a room: ids, roles, inputs, phases, the roster.

use serde::{Deserialize, Serialize};

use crate::costume::Costume;
use crate::geom::{Vec2, finite};
use crate::rules::MAX_EASE;
use crate::score::Score;

/// A player in one room. Never reused within the room. Bots get one too.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

pub use lightrooms::ConnId;

/// One fixed 50 ms step. Every deadline is a `Tick`.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Tick(pub u32);

impl Tick {
    pub fn plus(self, ticks: u32) -> Tick {
        Tick(self.0 + ticks)
    }

    /// Ticks from `self` until `later`, 0 if `later` has passed.
    pub fn until(self, later: Tick) -> u32 {
        later.0.saturating_sub(self.0)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Role {
    Seeker,
    Hider,
}

/// A frozen hider stands where it was caught until another hider reaches
/// it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    Active,
    Frozen,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Control {
    Human,
    Bot,
}

/// Where an avatar stands and which way it faces. `yaw` is radians about +Y,
/// see `geom::facing`. `pos` is on the ground plane and `y` is the height of
/// the feet above it; `vy` is vertical speed, 0 while standing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub pos: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    #[serde(deserialize_with = "finite")]
    pub y: f32,
    #[serde(deserialize_with = "finite")]
    pub vy: f32,
}

/// One client tick of intent. The client sends exactly one per 50 ms.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    /// The client's own counter, echoed back as `ack`. Strictly increasing.
    pub tick: Tick,
    /// `x` is forward, `y` is strafe-right. Length at most 1 after `clamped`.
    pub mv: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// Jump if standing. Holding it hops again on landing.
    pub jump: bool,
    /// A flyer's chosen vertical speed instead of gliding: -1 drops at
    /// `physics::DIVE`, 0 holds its height, 1 climbs at `physics::RISE`.
    /// `None` glides. Walkers ignore it.
    #[serde(deserialize_with = "finite_climb")]
    pub climb: Option<f32>,
}

fn finite_climb<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    match Option::<f32>::deserialize(d)? {
        Some(r) if !r.is_finite() => Err(serde::de::Error::custom("non-finite climb")),
        climb => Ok(climb),
    }
}

impl Input {
    /// Scales `mv` down to unit length by the vector, not per axis, so a
    /// diagonal is no faster than straight ahead, and holds `climb` to
    /// -1..=1.
    pub fn clamped(self) -> Input {
        let len = self.mv.length();
        let mv = if len > 1.0 {
            self.mv * (1.0 / len)
        } else {
            self.mv
        };
        let climb = self.climb.map(|r| r.clamp(-1.0, 1.0));
        Input { mv, climb, ..self }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Lobby,
    /// The seeker is frozen and blind until `until`.
    Hiding {
        until: Tick,
    },
    Seeking {
        until: Tick,
    },
    Results {
        until: Tick,
    },
    /// The host pressed Start. Humans may still join, and the round begins
    /// at `until`.
    Starting {
        until: Tick,
    },
}

/// How hard the round is: how clever the bots play, and how few Santas
/// there are (`rules::santas`). Medium is the original brain; Hard
/// remembers more, anticipates more, and hides better.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

impl Difficulty {
    pub const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard];
}

/// What the host sets in the lobby. `seed`, `hide_secs`, and `seek_secs` are
/// also test knobs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyConfig {
    /// Everyone in the round, host and bots included. Humans join up to
    /// `rules::capacity` of it, and bots fill the rest when it starts.
    pub players: u8,
    /// Overrides the room's seed at `Start`, so the rounds that follow are
    /// reproducible.
    pub seed: Option<u64>,
    pub hide_secs: u8,
    pub seek_secs: u16,
    /// Who the round's numbers favour, 0 (easy for Santa) to
    /// `rules::MAX_EASE` (easy for the hiders). `rules::Tuning::draw` turns
    /// it into the round's numbers.
    pub ease: u8,
    /// How clever every bot plays, and how many Santas `rules::santas`
    /// draws.
    pub difficulty: Difficulty,
    /// The host's part in the next round, to try one out. `None` draws it
    /// like everyone's. The room clears it once that round starts.
    pub host_plays: Option<Part>,
    /// Where the round is played.
    pub map: MapChoice,
}

/// Where a round is played: the living room, or the streets round a
/// landmark. WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapChoice {
    #[default]
    Room,
    Streets(Landmark),
}

impl MapChoice {
    /// Every map the lobby offers, in its order.
    pub const ALL: [MapChoice; 4] = [
        MapChoice::Room,
        MapChoice::Streets(Landmark::UnionSquare),
        MapChoice::Streets(Landmark::Rockefeller),
        MapChoice::Streets(Landmark::Sydney),
    ];

    pub fn name(self) -> &'static str {
        match self {
            MapChoice::Room => "Living Room",
            MapChoice::Streets(l) => l.name(),
        }
    }
}

/// A place whose streets are baked into the game, the big tree standing
/// at it. WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Landmark {
    UnionSquare,
    Rockefeller,
    /// Circular Quay, between the Opera House, the Harbour Bridge, and
    /// Darling Harbour.
    Sydney,
}

impl Landmark {
    pub const ALL: [Landmark; 3] = [
        Landmark::UnionSquare,
        Landmark::Rockefeller,
        Landmark::Sydney,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Landmark::UnionSquare => "Union Square",
            Landmark::Rockefeller => "Rockefeller Center",
            Landmark::Sydney => "Sydney Harbour",
        }
    }

    /// Its file name in `crates/game/maps`, and its name to the bake tool.
    pub fn slug(self) -> &'static str {
        match self {
            Landmark::UnionSquare => "union-square",
            Landmark::Rockefeller => "rockefeller",
            Landmark::Sydney => "sydney",
        }
    }

    /// Where the tree stands, as latitude and longitude.
    pub fn lat_lon(self) -> (f64, f64) {
        match self {
            // The middle of the square, by the Dewey Monument.
            Landmark::UnionSquare => (37.787_98, -122.407_47),
            // The plaza over the rink, where the tree goes up each year.
            Landmark::Rockefeller => (40.758_75, -73.978_67),
            // Circular Quay, on the water between the Opera House and the
            // Harbour Bridge.
            Landmark::Sydney => (-33.860_6, 151.210_4),
        }
    }

    /// Half the side of the square played in, in metres round the tree:
    /// Sydney's reaches the bridge and Darling Harbour.
    pub fn play(self) -> f32 {
        match self {
            Landmark::UnionSquare | Landmark::Rockefeller => 480.0,
            Landmark::Sydney => 1000.0,
        }
    }
}

/// A part to play: Santa, or a hider in a costume.
/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    Santa,
    Hider(Costume),
}

impl Default for LobbyConfig {
    fn default() -> LobbyConfig {
        LobbyConfig {
            players: 4,
            seed: None,
            hide_secs: 3,
            seek_secs: 180,
            ease: MAX_EASE / 2,
            difficulty: Difficulty::Medium,
            host_plays: None,
            map: MapChoice::Room,
        }
    }
}

/// Whether a member plays this round (or would, if the lobby started now).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seat {
    Playing,
    Spectating,
}

/// `Away` is a human inside the reconnect grace period.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Online,
    Away,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: PlayerId,
    pub name: String,
    pub control: Control,
    pub seat: Seat,
    pub link: Link,
}

/// One avatar in a snapshot.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvatarState {
    pub id: PlayerId,
    pub body: Body,
    pub role: Role,
    pub status: Status,
    /// What a hider is dressed as, and so how it moves. A seeker is Santa.
    pub costume: Costume,
    pub score: Score,
}

/// Why the room ignored a `Configure` or `Start`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    NotHost,
    NotInLobby,
    /// Outside the limits in `rules`.
    BadConfig,
    /// `SitOut` needs a round that has you in it, and `Pause` a countdown
    /// or a round.
    NotInRound,
}
