//! Films real rounds between bots, for the trailer. Frames are drawn at WxH
//! and saved at half that. A round replays the
//! same from its map and seed, so `scout` lists what happens in one and
//! `shoot` films any stretch of it through any lens.
//!
//! cargo run --release -p client --example trailer -- scout MAP SEED
//! cargo run --release -p client --example trailer -- shoot MAP SEED START SECS WxH OUT LENS
//! cargo run --release -p client --example trailer -- cast SECS WxH OUT
//!
//! `cast` films no round but every costume marching past the tree.
//!
//! MAP is house, sydney, union-square or rockefeller. OUT gets `OUT.mp4`,
//! filmed at `FPS` through ffmpeg, and `OUT.wav`, the round's sounds.
//! LENS is one of
//!   behind:ID,TURN,PITCH,DISTANCE       following a player
//!   orbit:X,Y,Z,YAW0,YAW1,PITCH,DIST0,DIST1   circling a point
//!   dolly:X,Y,Z,X,Y,Z,X,Y,Z,X,Y,Z       eye from, eye to, look from, look to

use std::error::Error;
use std::f32::consts::TAU;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};

use client::draw;
use client::gait::Gaits;
use client::presents;
use client::sound::{Cue, Tone, Wave};
use game::{
    AvatarView, Body, ConnId, Control, Costume, Difficulty, Event, Landmark, LobbyConfig,
    MapChoice, Part, Phase, PlayerId, Replica, Role, Room, Status, Step, Vec2, ViewState,
    WireError,
};
use glam::Vec3;
use lightrender::{FollowCamera, Offscreen, OrbitCamera, View};

type Res<T> = Result<T, Box<dyn Error>>;

const FPS: u32 = 60;
const TICK_MS: f64 = 1000.0 * game::rules::DT as f64;
const RATE: u32 = 48_000;
/// The living room the cast marches through.
const CAST_SEED: u64 = 25;
/// The sound runs on this long past the picture, so the cut clips no cue.
const TAIL_SECS: f64 = 1.5;
const CAMERA: ConnId = ConnId(1);
/// Filming starts this long after the camera does, so it has settled.
const WARM_MS: f64 = 1500.0;
/// How long a following camera takes to get two thirds of the way round.
const TURN_MS: f64 = 450.0;

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["scout", map, seed] => scout(Round::new(map_named(map)?, seed.parse()?)?),
        ["shoot", map, seed, start, secs, size, out, lens] => shoot(
            Round::new(map_named(map)?, seed.parse()?)?,
            &Lens::parse(lens)?,
            start.parse::<f64>()? * 1000.0,
            secs.parse::<f64>()?,
            size_of(size)?,
            out,
        ),
        ["cast", secs, size, out] => cast(secs.parse()?, size_of(size)?, out),
        _ => Err("see the top of trailer.rs for usage".into()),
    }
}

fn size_of(s: &str) -> Res<[u32; 2]> {
    let (w, h) = s.split_once('x').ok_or("size is WxH")?;
    Ok([w.parse()?, h.parse()?])
}

fn map_named(name: &str) -> Res<MapChoice> {
    if name == "house" {
        return Ok(MapChoice::Room);
    }
    let l = Landmark::ALL.into_iter().find(|l| l.slug() == name);
    Ok(MapChoice::Streets(l.ok_or(format!("no map {name}"))?))
}

/// A round of bots, watched by a host who sits it out.
struct Round {
    room: Room,
    replica: Replica,
    /// Milliseconds since the round began.
    at_ms: f64,
}

impl Round {
    fn new(map: MapChoice, seed: u64) -> Res<Round> {
        let mut room = Room::new(seed);
        let step = wire(room.join(CAMERA, Replica::hello("camera", None).as_bytes()))?;
        let mut frames = step.send.iter();
        let (_, welcome) = frames.next().ok_or("no welcome")?;
        let mut replica = wire(Replica::new(welcome.as_bytes()))?;
        let config = LobbyConfig {
            players: 14,
            seed: Some(seed),
            difficulty: Difficulty::Medium,
            map,
            ..LobbyConfig::default()
        };
        let host = Part::Hider(Costume::Stocking);
        for f in [
            Replica::pick(Some(host)),
            Replica::configure(config),
            Replica::start(),
        ] {
            deliver(&mut replica, &wire(room.frame(CAMERA, f.as_bytes()))?, 0.0)?;
        }
        while matches!(room.phase(), Phase::Lobby | Phase::Starting { .. }) {
            deliver(&mut replica, &room.tick(), 0.0)?;
        }
        let step = wire(room.frame(CAMERA, Replica::sit_out().as_bytes()))?;
        deliver(&mut replica, &step, 0.0)?;
        Ok(Round {
            room,
            replica,
            at_ms: 0.0,
        })
    }

    /// Runs on to `ms`, returning when each event on the way happened.
    fn run_to(&mut self, ms: f64) -> Res<Vec<(f64, Event)>> {
        let mut out = Vec::new();
        while self.at_ms + TICK_MS <= ms {
            self.at_ms += TICK_MS;
            let step = self.room.tick();
            let events = deliver(&mut self.replica, &step, self.at_ms)?;
            out.extend(events.into_iter().map(|e| (self.at_ms, e)));
        }
        Ok(out)
    }
}

/// `WireError` is no `std::error::Error`, so it is told by name.
fn wire<T>(r: Result<T, WireError>) -> Res<T> {
    r.map_err(|e| format!("{e:?}").into())
}

fn deliver(replica: &mut Replica, step: &Step, now_ms: f64) -> Res<Vec<Event>> {
    let mut out = Vec::new();
    for (_, frame) in &step.send {
        out.extend(wire(replica.receive(frame.as_bytes(), now_ms))?);
    }
    Ok(out)
}

fn scout(mut round: Round) -> Res<()> {
    let view = round.replica.view(0.0);
    for a in &view.others {
        println!("cast {} {:?} {:?}", a.id.0, a.role, a.costume);
    }
    if let Some(w) = view.world {
        for h in &w.houses {
            println!(
                "door {:.0},{:.0} facing {:.2}",
                h.door.x, h.door.y, h.facing
            );
        }
    }
    let mut ms = 0.0;
    while !matches!(round.room.phase(), Phase::Results { .. }) {
        ms += TICK_MS;
        for (at, e) in round.run_to(ms)? {
            let view = round.replica.view(at);
            let place = |id: PlayerId| {
                view.others.iter().find(|a| a.id == id).map_or_else(
                    || "gone".to_string(),
                    |a| {
                        let b = a.body;
                        format!("{:?}@{:.0},{:.0},{:.0}", a.costume, b.pos.x, b.y, b.pos.y)
                    },
                )
            };
            let t = at / 1000.0;
            match e {
                Event::Caught { hider, by } => {
                    println!("{t:6.2} caught {} by {} {}", hider.0, by.0, place(by));
                }
                Event::Thawed { hider, by } => {
                    println!("{t:6.2} thawed {} by {} {}", hider.0, by.0, place(by));
                }
                Event::Delivered { by, house, .. } => {
                    println!("{t:6.2} delivered by {} {} house {house}", by.0, place(by));
                }
                Event::Freed { hider, house } => {
                    println!("{t:6.2} freed {} {} house {house}", hider.0, place(hider));
                }
                _ => {}
            }
        }
    }
    println!("{:6.2} over", ms / 1000.0);
    Ok(())
}

enum Lens {
    Behind {
        id: PlayerId,
        turn: f32,
        pitch: f32,
        distance: f32,
    },
    Orbit {
        about: Vec3,
        yaw: [f32; 2],
        pitch: f32,
        distance: [f32; 2],
    },
    Dolly {
        eye: [Vec3; 2],
        look: [Vec3; 2],
    },
}

impl Lens {
    fn parse(s: &str) -> Res<Lens> {
        let (kind, rest) = s.split_once(':').ok_or("lens is KIND:NUMBERS")?;
        let n = rest
            .split(',')
            .map(str::parse)
            .collect::<Result<Vec<f32>, _>>()?;
        Ok(match (kind, &n[..]) {
            ("behind", &[id, turn, pitch, distance]) => Lens::Behind {
                id: PlayerId(id as u32),
                turn,
                pitch,
                distance,
            },
            ("orbit", &[x, y, z, y0, y1, pitch, d0, d1]) => Lens::Orbit {
                about: Vec3::new(x, y, z),
                yaw: [y0, y1],
                pitch,
                distance: [d0, d1],
            },
            ("dolly", &[a, b, c, d, e, f, g, h, i, j, k, l]) => Lens::Dolly {
                eye: [Vec3::new(a, b, c), Vec3::new(d, e, f)],
                look: [Vec3::new(g, h, i), Vec3::new(j, k, l)],
            },
            _ => return Err(format!("no lens {s}").into()),
        })
    }
}

/// A following camera's state across frames.
#[derive(Default)]
struct Rig {
    yaw: Option<f32>,
    last: Vec3,
    zoom: Option<draw::Zoom>,
}

impl Rig {
    /// The view at `now_ms`, `part` of the way through the shot.
    fn view(
        &mut self,
        lens: &Lens,
        view: &ViewState<'_>,
        now_ms: f64,
        part: f32,
        aspect: f32,
    ) -> View {
        let part = part.clamp(0.0, 1.0);
        let mix = |[a, b]: [f32; 2]| a + (b - a) * part;
        match *lens {
            Lens::Behind {
                id,
                turn,
                pitch,
                distance,
            } => {
                let body = view.others.iter().find(|a| a.id == id).map(|a| a.body);
                if let Some(b) = body {
                    self.last = draw::feet(b);
                    let k = 1.0 - (-1000.0 / f64::from(FPS) / TURN_MS).exp() as f32;
                    let yaw = self.yaw.unwrap_or(b.yaw);
                    let off = (b.yaw - yaw + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0;
                    self.yaw = Some(yaw + off * k);
                }
                let cam = FollowCamera {
                    pitch,
                    distance,
                    ..FollowCamera::new(self.last, self.yaw.unwrap_or(0.0) + turn)
                };
                let free = view
                    .world
                    .map_or(distance, |w| draw::free_distance(w, &cam));
                let zoom = draw::Zoom::next(self.zoom, free, now_ms);
                self.zoom = Some(zoom);
                cam.view_at(zoom.distance, aspect)
            }
            Lens::Orbit {
                about,
                yaw,
                pitch,
                distance,
            } => {
                let mut cam = OrbitCamera::new(about);
                cam.yaw = mix(yaw);
                cam.pitch = pitch;
                cam.distance = mix(distance);
                cam.view(aspect)
            }
            Lens::Dolly { eye, look } => View::look(
                eye[0].lerp(eye[1], part),
                look[0].lerp(look[1], part),
                aspect,
            ),
        }
    }
}

fn shoot(
    mut round: Round,
    lens: &Lens,
    start: f64,
    secs: f64,
    size: [u32; 2],
    out: &str,
) -> Res<()> {
    let mut off = Offscreen::new(art::installed(), size)?;
    let mut film = Film::new(out, size)?;

    let mut sound = vec![0.0f32; ((secs + TAIL_SECS) * f64::from(RATE)) as usize];
    let mut gaits = Gaits::default();
    let mut rig = Rig::default();
    let warm = WARM_MS.min(start);
    round.run_to(start - warm)?;
    let frame_ms = 1000.0 / f64::from(FPS);
    let lead = (warm / frame_ms).round() as u32;
    let frames = (secs * f64::from(FPS)).round() as u32;
    for i in 0..lead + frames {
        let now = start - warm + f64::from(i) * frame_ms;
        for (at, e) in round.run_to(now)? {
            if at >= start
                && let Some(cue) = heard(&e)
            {
                for t in cue.patch() {
                    synth(t, ((at - start) / 1000.0) as f32, &mut sound);
                }
            }
        }
        let view = round.replica.view(now);
        let Some(world) = view.world else {
            return Err("the round is over".into());
        };
        let avatars = draw::avatars(&view);
        gaits.update_world(&avatars, now, world);
        let part = (i as f32 - lead as f32) / frames as f32;
        let camera = rig.view(lens, &view, now, part, off.aspect());
        if i < lead {
            continue;
        }
        let mut scene = draw::scene(world, &avatars, None, &gaits);
        presents::dress(
            world,
            view.gifts,
            view.tick,
            &avatars,
            now,
            &mut scene.instances,
            &mut scene.wedges,
        );
        film.frame(&off.render(&camera, &scene.draw()))?;
    }
    film.finish()?;
    write_wav(&format!("{out}.wav"), &sound)?;
    println!("{out}");
    Ok(())
}

/// Every costume in a row, marching at the camera as it slides past them.
fn cast(secs: f32, size: [u32; 2], out: &str) -> Res<()> {
    /// The row's distance from the tree, and how fast it marches.
    const ROW: f32 = 19.0;
    const MARCH: f32 = 1.3;
    const GAP: f32 = 1.35;
    let mut world = game::World::generate(CAST_SEED);
    // Nothing stands in the way but the room itself and the tree.
    world.props.retain(|p| {
        let small = p.size.x.max(p.size.z) < 20.0;
        !(small && p.center.x.abs() < 13.0 && (13.0..32.0).contains(&p.center.z))
    });
    world.pads.clear();
    let n = Costume::WARDROBE.len();
    let row = |t: f32| -> Vec<AvatarView> {
        (0..n)
            .map(|i| {
                let costume = Costume::WARDROBE[i];
                let aloft = f32::from(u8::from(costume == Costume::Angel));
                AvatarView {
                    id: PlayerId(i as u32),
                    body: Body {
                        pos: Vec2::new((i as f32 - (n as f32 - 1.0) / 2.0) * GAP, ROW + MARCH * t),
                        y: aloft * (0.35 + 0.08 * (t * 3.0).sin()),
                        ..Body::default()
                    },
                    role: Role::Hider,
                    status: Status::Active,
                    control: Control::Human,
                    costume,
                }
            })
            .collect()
    };
    let mut off = Offscreen::new(art::installed(), size)?;
    let mut film = Film::new(out, size)?;
    let mut gaits = Gaits::default();
    let lead = FPS;
    for i in 0..lead + (secs * FPS as f32).round() as u32 {
        let t = i as f32 / FPS as f32;
        let avatars = row(t);
        gaits.update(&avatars, f64::from(t) * 1000.0);
        if i < lead {
            continue;
        }
        let part = (t - 1.0) / secs;
        let x = (part - 0.5) * GAP * (n as f32 - 2.0);
        let z = ROW + MARCH * t;
        let view = View::look(
            Vec3::new(x + 0.7, 0.95, z + 2.9),
            Vec3::new(x, 0.72, z),
            off.aspect(),
        );
        let scene = draw::scene(&world, &avatars, None, &gaits);
        film.frame(&off.render(&view, &scene.draw()))?;
    }
    film.finish()
}

/// A film under way: frames piped into ffmpeg.
struct Film {
    ffmpeg: Child,
    pipe: ChildStdin,
}

impl Film {
    fn new(out: &str, size: [u32; 2]) -> Res<Film> {
        let mut ffmpeg = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{}x{}", size[0], size[1])])
            .args(["-r", &FPS.to_string(), "-i", "-"])
            // Drawn at twice the size and averaged down, for smooth edges.
            .args(["-vf", "scale=iw/2:ih/2:flags=area"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "12"])
            .args(["-pix_fmt", "yuv420p", &format!("{out}.mp4")])
            .stdin(Stdio::piped())
            .spawn()?;
        let pipe = ffmpeg.stdin.take().ok_or("ffmpeg takes no input")?;
        Ok(Film { ffmpeg, pipe })
    }

    fn frame(&mut self, rgba: &[u8]) -> Res<()> {
        Ok(self.pipe.write_all(rgba)?)
    }

    fn finish(self) -> Res<()> {
        let Film { mut ffmpeg, pipe } = self;
        drop(pipe);
        if ffmpeg.wait()?.success() {
            Ok(())
        } else {
            Err("ffmpeg failed".into())
        }
    }
}

/// What the camera hears of `e`, as if it stood beside it.
fn heard(e: &Event) -> Option<Cue> {
    let near = 1.0;
    match e {
        Event::Caught { .. } => Some(Cue::Capture { near }),
        Event::Thawed { .. } => Some(Cue::Thaw { near }),
        Event::Delivered { .. } => Some(Cue::Delivered { near }),
        Event::Freed { .. } => Some(Cue::Freed { near }),
        _ => None,
    }
}

/// Mixes `t` into `out` as the browser's mixer plays it, `at` seconds in.
fn synth(t: &Tone, at: f32, out: &mut [f32]) {
    let rate = RATE as f32;
    let first = ((at + t.at_s) * rate) as usize;
    let attack = t.attack_s.clamp(0.001, t.dur_s * 0.9);
    let glide = t.to_hz.max(1.0) / t.from_hz.max(1.0);
    let smooth = t
        .lowpass_hz
        .map_or(1.0, |hz| 1.0 - (-TAU * hz / rate).exp());
    let (mut phase, mut low, mut noise) = (0.0f32, 0.0f32, 0x9e37_79b9u32);
    for (i, s) in out
        .iter_mut()
        .skip(first)
        .take((t.dur_s * rate) as usize)
        .enumerate()
    {
        let x = i as f32 / rate;
        phase = (phase + t.from_hz.max(1.0) * glide.powf(x / t.dur_s) / rate).fract();
        let raw = match t.wave {
            Wave::Sine => (phase * TAU).sin(),
            Wave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            Wave::Square => (0.5 - phase).signum(),
            Wave::Saw => 2.0 * phase - 1.0,
            Wave::Noise => {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            }
        };
        low += (raw - low) * smooth;
        let env = if x < attack {
            x / attack
        } else {
            (1e-4 / t.gain).powf((x - attack) / (t.dur_s - attack))
        };
        *s += low * env * t.gain;
    }
}

/// Mono 16-bit PCM.
fn write_wav(path: &str, samples: &[f32]) -> Res<()> {
    let bytes = u32::try_from(samples.len() * 2)?;
    let mut w = Vec::with_capacity(44 + samples.len() * 2);
    w.extend(b"RIFF");
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    for s in samples {
        w.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    Ok(std::fs::write(path, w)?)
}
