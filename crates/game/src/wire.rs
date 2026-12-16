//! The byte format. Everything here except `Frame` and `WireError` is private.
//!
//! `Room` and `Replica` take bytes and return `Frame`s, so neither shell
//! names a message and postcard stays changeable in this file.
//!
//! Layout: byte 0 is `VERSION`, the rest is postcard. Decode rejects another
//! version, trailing bytes, and non-finite floats (via `geom`'s leaf types).
//!
//! WIRE STABILITY: enum variants and struct fields are append-only.

use serde::{Deserialize, Serialize};

use crate::gifts::{Gift, GiftId};
use crate::model::{AvatarState, Input, LobbyConfig, Member, Phase, PlayerId, Refusal, Tick};
use crate::rules::Tuning;
use crate::world::World;

/// The largest frame a client may send; the server closes a socket that
/// sends more. A hello with the longest name is far below it.
pub const MAX_CLIENT_FRAME: usize = 64 * 1024;

/// The largest frame the room sends, a streets `RoundStart`. Cloudflare
/// refuses a WebSocket message over 1 MiB.
pub const MAX_SERVER_FRAME: usize = 768 * 1024;

pub(crate) const VERSION: u8 = 26;

/// One WebSocket binary message. Opaque to shells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame(pub(crate) Vec<u8>);

impl Frame {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8]> for Frame {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Version {
        got: u8,
    },
    Malformed,
    /// A well-formed message that is not valid at this point in the protocol.
    Unexpected,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ClientMsg {
    /// First frame on every socket. `resume` is the id a reloaded client held.
    Hello {
        name: String,
        resume: Option<PlayerId>,
    },
    Configure(LobbyConfig),
    Start,
    Input(Input),
    /// The host ends the round, or the results, and takes the room back to
    /// the lobby.
    ToLobby,
    /// The player leaves the room for good: no grace, and a host hands the
    /// room on at once.
    Leave,
    /// The player leaves the running round but stays in the room, and
    /// takes a seat again next round.
    SitOut,
    Create(String),
    Join(String),
    Rename(String),
    /// The host stops the whole room's clock, or starts it again.
    Pause(bool),
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ServerMsg {
    /// First frame on every socket.
    Welcome {
        you: PlayerId,
        host: Option<PlayerId>,
        config: LobbyConfig,
        roster: Vec<Member>,
    },
    /// The host, config, or roster changed. Sent in any phase.
    Roster {
        host: Option<PlayerId>,
        config: LobbyConfig,
        roster: Vec<Member>,
    },
    /// Also sent to anyone who joins while the round runs.
    RoundStart {
        #[serde(with = "deflated")]
        world: World,
        /// The numbers the round runs by, for prediction and the HUD.
        tuning: Tuning,
        roster: Vec<Member>,
    },
    /// Every tick during a round. Filtered per recipient: while hiding, the
    /// seeker gets no hiders. `ack` is the last `Input::tick` consumed for the
    /// recipient's avatar.
    Snapshot {
        tick: Tick,
        phase: Phase,
        ack: Tick,
        avatars: Vec<AvatarState>,
        /// Every gift in the round. Empty for a blind seeker.
        gifts: Vec<Gift>,
    },
    /// A seeker caught `hider`, who stands frozen until thawed.
    Caught {
        hider: PlayerId,
        by: PlayerId,
    },
    RoundEnd,
    Refused(Refusal),
    /// Sent to a socket whose player a newer socket resumed, just before it
    /// closes. Its client must not resume that player again.
    Replaced,
    /// `by` reached the frozen `hider` and freed it. `by` is `hider` when
    /// it thawed on its own, after the round's `Tuning::thaw_secs`.
    Thawed {
        hider: PlayerId,
        by: PlayerId,
    },
    /// Sent instead of a welcome when the hello would start a room past
    /// `rooms::MAX_ROOMS`. The socket closes after it.
    Full,
    Unavailable,
    /// Whether the host has paused the room. Sent to everyone when it
    /// changes, and to a socket that joins a paused room.
    Paused(bool),
    /// `by` brought `gift` to the door of `World::houses[house]`, where it
    /// unwraps.
    Delivered {
        gift: GiftId,
        by: PlayerId,
        house: u8,
    },
    /// A gift finished unwrapping and `hider`, a new bot, came out of
    /// `World::houses[house]`.
    Freed {
        hider: PlayerId,
        house: u8,
    },
}

/// A world as deflated postcard. A streets world is up to 1.3 MB raw, past
/// what Cloudflare carries in one message, and compresses about threefold.
mod deflated {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::world::World;

    /// Above the largest world `World::within_limits` admits, so a hostile
    /// frame cannot inflate without bound.
    const MAX_INFLATED: usize = 4 * 1024 * 1024;

    pub(super) fn serialize<S: Serializer>(world: &World, s: S) -> Result<S::Ok, S::Error> {
        let raw = postcard::to_allocvec(world).map_err(S::Error::custom)?;
        s.serialize_bytes(&miniz_oxide::deflate::compress_to_vec(&raw, 6))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<World, D::Error> {
        let packed = <&[u8]>::deserialize(d)?;
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, MAX_INFLATED)
            .map_err(|_| D::Error::custom("world does not inflate"))?;
        match postcard::take_from_bytes(&raw) {
            Ok((world, [])) => Ok(world),
            _ => Err(D::Error::custom("malformed world")),
        }
    }
}

/// The most gifts a snapshot may carry, well above a round's.
pub(crate) const MAX_GIFTS: usize = 512;

pub(crate) fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut out = vec![VERSION];
    out.extend(postcard::to_allocvec(msg).expect("in-memory encode cannot fail"));
    out
}

pub(crate) fn frame<T: Serialize>(msg: &T) -> Frame {
    Frame(encode(msg))
}

pub(crate) fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, WireError> {
    let (&version, body) = bytes.split_first().ok_or(WireError::Malformed)?;
    if version != VERSION {
        return Err(WireError::Version { got: version });
    }
    match postcard::take_from_bytes(body) {
        Ok((msg, [])) => Ok(msg),
        _ => Err(WireError::Malformed),
    }
}

/// A message from the room, with any world in it held to
/// `World::within_limits`: the client loops over a world's sizes, so an
/// oversized one is as malformed as a truncated one.
pub(crate) fn decode_server(bytes: &[u8]) -> Result<ServerMsg, WireError> {
    let msg: ServerMsg = decode(bytes)?;
    match &msg {
        ServerMsg::RoundStart { world, .. } if !world.within_limits() => Err(WireError::Malformed),
        ServerMsg::Snapshot { gifts, .. } if gifts.len() > MAX_GIFTS => Err(WireError::Malformed),
        _ => Ok(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Vec2, Vec3};
    use crate::model::Status;
    use crate::world::{Material, Prop, Shape};

    fn round_start(world: World) -> ServerMsg {
        ServerMsg::RoundStart {
            world,
            tuning: Tuning::default(),
            roster: Vec::new(),
        }
    }

    fn input(mv: Vec2, yaw: f32) -> ClientMsg {
        ClientMsg::Input(Input {
            tick: Tick(9),
            mv,
            yaw,
            jump: true,
            climb: Some(-0.5),
        })
    }

    #[test]
    fn a_generated_world_round_trips() {
        let world = World::generate(42);
        let bytes = encode(&round_start(world.clone()));
        let Ok(ServerMsg::RoundStart { world: back, .. }) = decode(&bytes) else {
            panic!("the kitchen did not decode");
        };
        assert_eq!(back, world);
    }

    #[test]
    fn every_maps_round_start_fits_a_frame_and_round_trips() {
        for map in crate::model::MapChoice::ALL {
            let world = World::for_map(map, 3, crate::world::MAX_HOUSES);
            let bytes = encode(&round_start(world.clone()));
            assert!(
                bytes.len() <= MAX_SERVER_FRAME,
                "{map:?} round start is {} bytes",
                bytes.len()
            );
            let Ok(ServerMsg::RoundStart { world: back, .. }) = decode_server(&bytes) else {
                panic!("{map:?} did not decode");
            };
            assert_eq!(back, world);
        }
    }

    #[test]
    fn a_world_that_inflates_past_its_limit_is_refused() {
        #[derive(Deserialize)]
        struct Packed(#[serde(with = "deflated")] World);
        let bomb = miniz_oxide::deflate::compress_to_vec(&vec![0; 8 * 1024 * 1024], 6);
        let bytes = postcard::to_allocvec(&bomb.as_slice()).expect("encodes");
        assert!(postcard::from_bytes::<Packed>(&bytes).map(|p| p.0).is_err());
    }

    #[test]
    fn a_room_message_with_an_oversized_world_is_malformed() {
        let world = World::generate(7);
        assert!(world.within_limits(), "the kitchen generates within limits");
        assert!(decode_server(&encode(&round_start(world))).is_ok());
        let prop = Prop {
            shape: Shape::Cylinder,
            center: Vec3::new(0.0, 0.0, 0.0),
            size: Vec3::new(1e30, 0.04, 1e30),
            color: [1, 2, 3],
            material: Material::Plain,
            yaw: 0.0,
        };
        let mut huge = World::open();
        huge.props.push(prop);
        let mut far = World::open();
        far.props.push(Prop {
            center: Vec3::new(5e6, 0.0, 0.0),
            size: Vec3::new(1.0, 1.0, 1.0),
            ..prop
        });
        let mut wide = World::open();
        wide.bounds.max = Vec2::new(1e9, 1e9);
        let mut many = World::open();
        many.props = vec![
            Prop {
                size: Vec3::new(1.0, 1.0, 1.0),
                ..prop
            };
            crate::world::MAX_PROPS + 1
        ];
        let segment = |a: Vec2, b: Vec2, radius: f32| {
            let mut w = World::open();
            w.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Segment { a, b, radius },
                1.0,
            ));
            w
        };
        let near_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(3.0, 0.0), 0.5);
        assert!(decode_server(&encode(&round_start(near_segment))).is_ok());
        let far_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(5e6, 0.0), 0.5);
        let fat_segment = segment(Vec2::new(0.0, 0.0), Vec2::new(3.0, 0.0), 1e30);
        for (what, world) in [
            ("a huge prop", huge),
            ("a far prop", far),
            ("wide bounds", wide),
            ("too many props", many),
            ("a far segment", far_segment),
            ("a huge segment", fat_segment),
        ] {
            assert_eq!(
                decode_server(&encode(&round_start(world))).err(),
                Some(WireError::Malformed),
                "{what}"
            );
        }
    }

    #[test]
    fn decode_rejects_non_finite_floats_in_inputs_and_worlds() {
        let ok = encode(&input(Vec2::new(1.0, 0.0), 0.5));
        assert!(decode::<ClientMsg>(&ok).is_ok());
        for bad in [
            input(Vec2::new(f32::NAN, 0.0), 0.0),
            input(Vec2::new(0.0, f32::INFINITY), 0.0),
            input(Vec2::ZERO, f32::NAN),
            input(Vec2::ZERO, f32::NEG_INFINITY),
            ClientMsg::Input(Input {
                climb: Some(f32::NAN),
                ..Input::default()
            }),
        ] {
            assert_eq!(
                decode::<ClientMsg>(&encode(&bad)).err(),
                Some(WireError::Malformed),
                "{bad:?}"
            );
        }

        let Ok(ClientMsg::Input(back)) = decode::<ClientMsg>(&ok) else {
            panic!("an input decodes");
        };
        assert!(back.jump, "the jump survives");
        assert_eq!(back.climb, Some(-0.5), "the climb survives");

        let snapshot = |y: f32, vy: f32| ServerMsg::Snapshot {
            tick: Tick(1),
            phase: crate::model::Phase::Lobby,
            ack: Tick(0),
            avatars: vec![AvatarState {
                id: PlayerId(1),
                body: crate::model::Body {
                    y,
                    vy,
                    ..Default::default()
                },
                role: crate::model::Role::Hider,
                status: Status::Frozen,
                costume: crate::costume::Costume::Angel,
                score: crate::score::Score::default(),
            }],
            gifts: Vec::new(),
        };
        let Ok(ServerMsg::Snapshot { avatars, .. }) =
            decode::<ServerMsg>(&encode(&snapshot(2.0, -3.0)))
        else {
            panic!("a snapshot decodes");
        };
        assert_eq!(avatars[0].status, Status::Frozen);
        for (y, vy) in [(f32::NAN, 0.0), (0.0, f32::INFINITY)] {
            assert_eq!(
                decode::<ServerMsg>(&encode(&snapshot(y, vy))).err(),
                Some(WireError::Malformed),
                "y {y} vy {vy}"
            );
        }

        let mut world = World::generate(1);
        world.solids[2].base = f32::NAN;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
        let mut world = World::generate(1);
        world.solids[3].height = f32::NAN;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
        let mut world = World::generate(1);
        world.props[0].center.y = f32::INFINITY;
        assert_eq!(
            decode::<ServerMsg>(&encode(&round_start(world))).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn a_lobby_config_carries_its_players_each_difficulty_and_the_hosts_part_and_rejects_an_unknown_difficulty()
     {
        use crate::model::Difficulty;
        for (players, difficulty) in [10, 2, 33].into_iter().zip(Difficulty::ALL) {
            let config = LobbyConfig {
                players,
                difficulty,
                ..LobbyConfig::default()
            };
            assert_eq!(decode::<LobbyConfig>(&encode(&config)), Ok(config));
        }
        for host_plays in [
            Some(crate::model::Part::Santa),
            Some(crate::model::Part::Hider(crate::Costume::Angel)),
        ] {
            let config = LobbyConfig {
                host_plays,
                ..LobbyConfig::default()
            };
            assert_eq!(decode::<LobbyConfig>(&encode(&config)), Ok(config));
        }
        for map in crate::model::MapChoice::ALL {
            let config = LobbyConfig {
                map,
                ..LobbyConfig::default()
            };
            assert_eq!(decode::<LobbyConfig>(&encode(&config)), Ok(config));
        }
        // The difficulty comes just before the host's part, here none,
        // and the map, here the room.
        let mut bytes = encode(&LobbyConfig::default());
        let last = bytes.len() - 3;
        assert_eq!(bytes[last], Difficulty::Medium as u8);
        bytes[last] = Difficulty::ALL.len() as u8;
        assert_eq!(
            decode::<LobbyConfig>(&bytes).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn a_countdown_snapshot_round_trips() {
        let starting = crate::model::Phase::Starting { until: Tick(140) };
        let bytes = encode(&ServerMsg::Snapshot {
            tick: Tick(41),
            phase: starting,
            ack: Tick(0),
            avatars: Vec::new(),
            gifts: Vec::new(),
        });
        let Ok(ServerMsg::Snapshot { phase, .. }) = decode_server(&bytes) else {
            panic!("a countdown snapshot decodes");
        };
        assert_eq!(phase, starting);
    }

    #[test]
    fn decode_rejects_a_material_it_does_not_know() {
        let mut world = World::open();
        world.props.push(Prop {
            shape: Shape::Box,
            center: Vec3::new(0.0, 0.5, 0.0),
            size: Vec3::new(1.0, 1.0, 1.0),
            color: [1, 2, 3],
            material: Material::Wood,
            yaw: 0.0,
        });
        let mut bytes = encode(&world);
        assert_eq!(decode::<World>(&bytes), Ok(world));
        // The prop's material is the last byte before its yaw, the empty
        // spawn, pad, house, and gift spot lists, the gift count, the
        // setting, and the sky.
        let at = bytes.len() - 15;
        assert_eq!(bytes[at], Material::Wood as u8);
        bytes[at] = 200;
        assert_eq!(decode::<World>(&bytes).err(), Some(WireError::Malformed));
    }

    #[test]
    fn a_catch_a_thaw_and_a_frozen_avatar_round_trip() {
        let bytes = encode(&ServerMsg::Caught {
            hider: PlayerId(5),
            by: PlayerId(6),
        });
        let Ok(ServerMsg::Caught { hider, by }) = decode_server(&bytes) else {
            panic!("a catch decodes");
        };
        assert_eq!((hider, by), (PlayerId(5), PlayerId(6)));
        let bytes = encode(&ServerMsg::Thawed {
            hider: PlayerId(5),
            by: PlayerId(7),
        });
        let Ok(ServerMsg::Thawed { hider, by }) = decode_server(&bytes) else {
            panic!("a thaw decodes");
        };
        assert_eq!((hider, by), (PlayerId(5), PlayerId(7)));
        let mut bytes = encode(&Status::Frozen);
        assert_eq!(decode::<Status>(&bytes), Ok(Status::Frozen));
        bytes[1] += 1;
        assert_eq!(decode::<Status>(&bytes).err(), Some(WireError::Malformed));
    }

    #[test]
    fn gifts_a_delivery_and_a_freed_friend_round_trip_and_too_many_gifts_are_malformed() {
        use crate::gifts::{GiftState, Picker};
        let gift = |n: u16| Gift {
            id: GiftId(n),
            state: GiftState::Loose {
                at: Vec3::new(1.0, 0.0, 2.0),
                picker: Some(Picker {
                    by: PlayerId(3),
                    since: Tick(4),
                    done: Tick(44),
                }),
            },
        };
        let snapshot = |n: usize| ServerMsg::Snapshot {
            tick: Tick(1),
            phase: crate::model::Phase::Lobby,
            ack: Tick(0),
            avatars: Vec::new(),
            gifts: (0..n).map(|k| gift(k as u16)).collect(),
        };
        let Ok(ServerMsg::Snapshot { gifts, .. }) = decode_server(&encode(&snapshot(2))) else {
            panic!("a snapshot with gifts decodes");
        };
        assert_eq!(gifts, [gift(0), gift(1)]);
        assert_eq!(
            decode_server(&encode(&snapshot(MAX_GIFTS + 1))).err(),
            Some(WireError::Malformed)
        );
        let bytes = encode(&ServerMsg::Delivered {
            gift: GiftId(7),
            by: PlayerId(2),
            house: 1,
        });
        assert!(matches!(
            decode_server(&bytes),
            Ok(ServerMsg::Delivered {
                gift: GiftId(7),
                by: PlayerId(2),
                house: 1
            })
        ));
        let bytes = encode(&ServerMsg::Freed {
            hider: PlayerId(40),
            house: 2,
        });
        assert!(matches!(
            decode_server(&bytes),
            Ok(ServerMsg::Freed {
                hider: PlayerId(40),
                house: 2
            })
        ));
        let mut nan = gift(0);
        nan.state = GiftState::Loose {
            at: Vec3::new(f32::NAN, 0.0, 0.0),
            picker: None,
        };
        let bad = ServerMsg::Snapshot {
            tick: Tick(1),
            phase: crate::model::Phase::Lobby,
            ack: Tick(0),
            avatars: Vec::new(),
            gifts: vec![nan],
        };
        assert_eq!(
            decode_server(&encode(&bad)).err(),
            Some(WireError::Malformed)
        );
    }

    #[test]
    fn decode_rejects_trailing_bytes_wrong_version_and_empty() {
        let mut bytes = encode(&ClientMsg::Start);
        assert!(decode::<ClientMsg>(&bytes).is_ok());
        bytes.push(0);
        assert_eq!(
            decode::<ClientMsg>(&bytes).err(),
            Some(WireError::Malformed)
        );

        let mut bytes = encode(&ClientMsg::Start);
        bytes[0] = VERSION + 1;
        assert_eq!(
            decode::<ClientMsg>(&bytes).err(),
            Some(WireError::Version { got: VERSION + 1 })
        );
        assert_eq!(decode::<ClientMsg>(&[]).err(), Some(WireError::Malformed));
    }
}
