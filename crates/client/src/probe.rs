//! The plain-JSON state behind `window.__lightxmas.state()`, for automated
//! browser checks. Positions are `game` ground coordinates: `x` is world X
//! and `y` is world Z.

use serde::Serialize;

use crate::minimap::{self, Blip};
use crate::ui::{Camera, Screen};
use game::{Phase, PlayerId, ViewState};

#[derive(Debug, Serialize)]
pub struct Probe {
    pub screen: String,
    /// "follow", or "spectate" with `watching` set.
    pub camera: String,
    pub watching: Option<u32>,
    pub phase: String,
    /// Everyone in the round, best first, as the results table ranks them.
    pub standings: Vec<Standing>,
    /// The title of your role briefing, while it shows.
    pub brief: Option<String>,
    pub you: Option<u32>,
    pub role: Option<String>,
    pub status: Option<String>,
    pub host: Option<u32>,
    /// The lobby's ease, 0 (easy for Santa) to 100 (easy for the hiders).
    pub ease: u8,
    pub roster: Vec<Member>,
    pub avatars: Vec<Avatar>,
    pub world: Option<World>,
    pub hiders_left: usize,
    pub seconds_left: f32,
    pub blind: bool,
    pub paused: bool,
    /// The minimap's blips in its local metres (you at the origin, the
    /// camera looking toward -y, +x to the right), while it shows.
    pub minimap: Option<Vec<Blip>>,
    pub gpu: String,
    pub gifts: Vec<Gift>,
    /// The id of the gift you carry.
    pub carrying: Option<u16>,
    /// How far you are through picking a gift up, 0 to 1.
    pub picking_up: Option<f32>,
}

#[derive(Debug, Serialize)]
pub struct Standing {
    pub id: u32,
    pub rank: u8,
    pub points: u32,
    pub catches: u16,
    pub gifts: u16,
    pub rescues: u16,
}

/// One glowing gift. `state` is "Loose", "Carried", or "Unwrapping".
#[derive(Debug, Serialize)]
pub struct Gift {
    pub id: u16,
    pub state: String,
    /// Where it lies, while loose.
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub up: Option<f32>,
    /// Who carries or is picking it up.
    pub by: Option<u32>,
    /// Which house it unwraps at.
    pub house: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub control: String,
    pub seat: String,
    pub link: String,
}

#[derive(Debug, Serialize)]
pub struct Avatar {
    pub id: u32,
    pub me: bool,
    pub x: f32,
    pub y: f32,
    /// Feet height above the ground.
    pub up: f32,
    pub vy: f32,
    pub yaw: f32,
    pub role: String,
    pub status: String,
    pub costume: String,
}

#[derive(Debug, Serialize)]
pub struct World {
    pub solids: usize,
    pub props: usize,
    /// Each launch pad as `[x, y, height]`.
    pub pads: Vec<[f32; 3]>,
    /// Each house's door point, `[x, y]`: a Gingerbread House in the
    /// room, a building's lit door in the streets.
    pub houses: Vec<[f32; 2]>,
    /// The lighting and ground, one of `Indoors`, `Outdoors` or `Harbour`.
    pub setting: String,
    /// The lobby's map, by name.
    pub map: String,
}

fn name(v: impl std::fmt::Debug) -> String {
    format!("{v:?}")
}

/// `yaw` is the camera's, which turns the minimap.
pub fn probe(view: Option<&ViewState<'_>>, camera: Camera, yaw: f32, gpu: &str) -> Probe {
    let (camera, watching) = match camera {
        Camera::Follow => ("follow", None),
        Camera::Spectate(PlayerId(id)) => ("spectate", Some(id)),
    };
    let mut p = Probe {
        screen: name(Screen::of(view)),
        camera: camera.into(),
        watching,
        phase: "Connecting".into(),
        standings: Vec::new(),
        brief: None,
        you: None,
        role: None,
        status: None,
        host: None,
        ease: 0,
        roster: Vec::new(),
        avatars: Vec::new(),
        world: None,
        hiders_left: 0,
        seconds_left: 0.0,
        blind: false,
        paused: false,
        minimap: None,
        gpu: gpu.into(),
        gifts: Vec::new(),
        carrying: None,
        picking_up: None,
    };
    let Some(v) = view else { return p };
    p.phase = match v.phase {
        Phase::Lobby => "Lobby",
        Phase::Starting { .. } => "Starting",
        Phase::Hiding { .. } => "Hiding",
        Phase::Seeking { .. } => "Seeking",
        Phase::Results { .. } => "Results",
    }
    .into();
    p.standings = v
        .standings
        .iter()
        .map(|s| Standing {
            id: s.avatar.id.0,
            rank: s.rank,
            points: s.avatar.score.points(),
            catches: s.avatar.score.catches,
            gifts: s.avatar.score.gifts,
            rescues: s.avatar.score.rescues,
        })
        .collect();
    p.brief = crate::ui::brief(v).map(|b| b.title);
    p.you = Some(v.you.0);
    p.role = v.me.map(|m| name(m.role));
    p.status = v.me.map(|m| name(m.status));
    p.host = v.host.map(|h| h.0);
    p.ease = v.config.ease;
    p.roster = v
        .roster
        .iter()
        .map(|m| Member {
            id: m.id.0,
            name: m.name.clone(),
            control: name(m.control),
            seat: name(m.seat),
            link: name(m.link),
        })
        .collect();
    p.avatars =
        v.me.iter()
            .chain(&v.others)
            .map(|a| Avatar {
                id: a.id.0,
                me: a.id == v.you,
                x: a.body.pos.x,
                y: a.body.pos.y,
                up: a.body.y,
                vy: a.body.vy,
                yaw: a.body.yaw,
                role: name(a.role),
                status: name(a.status),
                costume: name(a.costume),
            })
            .collect();
    p.world = v.world.map(|w| World {
        solids: w.solids.len(),
        props: w.props.len(),
        pads: w
            .pads
            .iter()
            .map(|d| [d.center.x, d.center.y, d.y])
            .collect(),
        houses: w.houses.iter().map(|h| [h.door.x, h.door.y]).collect(),
        setting: name(w.setting),
        map: v.config.map.name().to_owned(),
    });
    p.gifts = v
        .gifts
        .iter()
        .map(|g| {
            let mut out = Gift {
                id: g.id.0,
                state: String::new(),
                x: None,
                y: None,
                up: None,
                by: None,
                house: None,
            };
            match g.state {
                game::GiftState::Loose { at, picker } => {
                    out.state = "Loose".into();
                    (out.x, out.y, out.up) = (Some(at.x), Some(at.z), Some(at.y));
                    out.by = picker.map(|p| p.by.0);
                }
                game::GiftState::Carried { by } => {
                    out.state = "Carried".into();
                    out.by = Some(by.0);
                }
                game::GiftState::Unwrapping { house, .. } => {
                    out.state = "Unwrapping".into();
                    out.house = Some(house);
                }
            }
            out
        })
        .collect();
    p.carrying = v.carrying().map(|g| g.id.0);
    p.picking_up = v.picking_up();
    p.hiders_left = v.hiders_left;
    p.seconds_left = v.seconds_left;
    p.blind = v.blind();
    p.paused = v.paused;
    p.minimap = minimap::build(v, yaw).map(|m| m.blips);
    p
}

#[cfg(test)]
mod tests {
    use game::{Event, LobbyConfig, Replica, Room, Step};

    use super::*;

    /// Plays the wire between a real `Room` and one `Replica`.
    fn deliver(rep: &mut Option<Replica>, step: Step) {
        for (_, frame) in step.send {
            match rep {
                None => *rep = Some(Replica::new(frame.as_bytes()).unwrap()),
                Some(r) => {
                    let _: Option<Event> = r.receive(frame.as_bytes(), 0.0).unwrap();
                }
            }
        }
    }

    #[test]
    fn the_probe_reports_a_running_round_as_json() {
        let mut room = Room::new(5);
        let conn = game::ConnId(1);
        let mut rep = None;
        deliver(
            &mut rep,
            room.join(conn, Replica::hello("ann", None).as_bytes())
                .unwrap(),
        );
        let config = LobbyConfig {
            players: 2,
            ease: 25,
            ..LobbyConfig::default()
        };
        deliver(
            &mut rep,
            room.frame(conn, Replica::configure(config).as_bytes())
                .unwrap(),
        );
        deliver(
            &mut rep,
            room.frame(conn, Replica::start().as_bytes()).unwrap(),
        );
        for _ in 0..=game::rules::secs(game::rules::COUNTDOWN_SECS) {
            deliver(&mut rep, room.tick());
        }
        let rep = rep.unwrap();

        let view = rep.view(0.0);
        let json = serde_json::to_value(probe(Some(&view), Camera::Follow, 0.0, "ok")).unwrap();
        assert_eq!(json["screen"], "Game");
        assert_eq!(json["phase"], "Hiding");
        assert_eq!(json["you"], rep.you().0);
        assert_eq!(json["roster"][0]["name"], "ann");
        assert_eq!(json["world"]["solids"], room.world().unwrap().solids.len());
        let me = &json["avatars"][0];
        assert_eq!(me["me"], true);
        assert_eq!(json["role"], me["role"]);
        assert_eq!(json["status"], "Active");
        let santa = json["role"] == "Seeker";
        assert_eq!(
            json["brief"]
                .as_str()
                .map(|t| t.starts_with("You are Santa")),
            Some(santa),
            "everyone is briefed on their part while hiding"
        );
        assert_eq!(json["ease"], 25);
        let ranked = json["standings"].as_array().unwrap();
        let avatars = json["avatars"].as_array().unwrap();
        assert_eq!(ranked.len(), avatars.len(), "everyone you can see");
        assert!(ranked.iter().any(|s| s["id"] == me["id"]));
        assert!(ranked.iter().all(|s| s["rank"] == 1 && s["points"] == 0));
        assert_eq!(
            json["minimap"].is_array(),
            json["blind"] == false,
            "everyone in play but a blind seeker has a minimap"
        );

        let none = serde_json::to_value(probe(None, Camera::Follow, 0.0, "")).unwrap();
        assert_eq!(none["screen"], "Connecting");
    }
}
