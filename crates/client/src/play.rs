//! The running app: the session, the controls, the camera, the GPU, and the
//! signals the Leptos chrome reads.
//!
//! Frames are applied in the socket handler, which also pumps the 50 ms
//! input clock, so a background tab whose rAF is throttled still tracks the
//! room and keeps sending input. rAF only draws.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

use client::draw;
use client::gait::Gaits;
use client::input::{Controls, Ticker};
use client::minimap::{self, Minimap};
use client::music::Mood;
use client::sound::{self, Ears};
use client::ui::{self, Camera, Cover, Hud, Screen};
use game::{Event, LobbyConfig, Phase};
use leptos::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::audio::Audio;
use crate::collab::{Got, Session, Socket};

pub type Shared = Rc<RefCell<Play>>;

const TOAST_MS: f64 = 3000.0;
pub const MAX_DPR: f64 = 1.5;
/// How often the corner readout refreshes.
const PERF_EVERY_MS: f64 = 250.0;

pub fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lobby {
    pub is_host: bool,
    pub humans: u8,
    pub config: LobbyConfig,
    /// The part you asked to play, if any.
    pub plays: Option<game::Part>,
    /// "Starting in 3…" while the room counts down to the round.
    pub countdown: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub until_ms: f64,
}

/// Plain copies of app state for the chrome.
#[derive(Copy, Clone, Debug)]
pub struct Ui {
    pub screen: RwSignal<Screen>,
    pub gpu: RwSignal<String>,
    pub lobby: RwSignal<Option<Lobby>>,
    /// The room's last refusal, cleared by the next roster change.
    pub refused: RwSignal<Option<String>>,
    pub hud: RwSignal<Option<Hud>>,
    /// The final standings, while the results show.
    pub standings: RwSignal<Vec<ui::Row>>,
    /// The latest message, which replaces any before it.
    pub toast: RwSignal<Option<Toast>>,
    /// You left the round and wait in the lobby for the next one.
    pub bench: RwSignal<Option<ui::Bench>>,
    pub sound: RwSignal<bool>,
    pub music: RwSignal<bool>,
    pub minimap: RwSignal<Option<Minimap>>,
    /// The host paused the room.
    pub cover: RwSignal<Option<Cover>>,
    /// Frames a second and triangles a frame, for the corner readout.
    pub perf: RwSignal<String>,
    /// The goals card as the Goals button last left it this round; `None`
    /// follows `Hud::goals_up`.
    pub goals: RwSignal<Option<bool>>,
    /// The finger steering, on a touch screen.
    pub ring: RwSignal<Option<client::touch::Ring>>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            screen: RwSignal::new(Screen::Connecting),
            gpu: RwSignal::new("starting GPU".into()),
            lobby: RwSignal::new(None),
            refused: RwSignal::new(None),
            hud: RwSignal::new(None),
            standings: RwSignal::new(Vec::new()),
            toast: RwSignal::new(None),
            bench: RwSignal::new(None),
            sound: RwSignal::new(true),
            music: RwSignal::new(true),
            minimap: RwSignal::new(None),
            cover: RwSignal::new(None),
            perf: RwSignal::new(String::new()),
            goals: RwSignal::new(None),
            ring: RwSignal::new(None),
        }
    }
}

fn set<T: PartialEq + Send + Sync + 'static>(s: RwSignal<T>, v: T) {
    if s.with_untracked(|old| *old != v) {
        s.set(v);
    }
}

#[derive(Debug)]
pub struct Play {
    pub ui: Ui,
    pub session: Session,
    pub controls: Controls,
    /// The last pointer was a finger, so a tap is not a request to lock the
    /// mouse.
    pub touched: bool,
    ticker: Ticker,
    pub camera: Camera,
    /// The spectator camera's turn away from behind its target.
    pub orbit_yaw: f32,
    /// Last frame's camera distance; None restarts it at its full reach.
    zoom: Option<draw::Zoom>,
    gaits: Gaits,
    /// The map behind the lobby, built when it first shows and again when
    /// the host picks another.
    backdrop: Option<(game::MapChoice, game::World)>,
    /// Turn the controls to face the avatar's spawn once it appears.
    align: bool,
    pub gpu: Option<lightrender::Gpu>,
    pub gpu_status: String,
    pub canvas: Option<HtmlCanvasElement>,
    size: [u32; 2],
    toast: Option<Toast>,
    pub audio: Audio,
    ears: Ears,
    /// Left the running round: shown the lobby until the next round starts.
    pub benched: bool,
    perf: Perf,
}

/// The draws of the last second, for the corner readout.
#[derive(Debug)]
struct Perf {
    frames: VecDeque<f64>,
    triangles: u64,
    shown_at: f64,
}

impl Perf {
    fn drew(&mut self, gpu: &lightrender::Gpu, now: f64) {
        self.triangles = gpu.triangles();
        self.frames.push_back(now);
        while self.frames.front().is_some_and(|t| now - t > 1000.0) {
            self.frames.pop_front();
        }
    }
}

impl Play {
    pub fn new(ui: Ui, session: Session) -> Play {
        Play {
            ui,
            session,
            controls: Controls::default(),
            touched: false,
            ticker: Ticker::default(),
            camera: Camera::Follow,
            orbit_yaw: 0.0,
            zoom: None,
            gaits: Gaits::default(),
            backdrop: None,
            align: true,
            gpu: None,
            gpu_status: "starting".into(),
            canvas: None,
            size: [0, 0],
            toast: None,
            audio: Audio::new(),
            ears: Ears::default(),
            benched: false,
            perf: Perf {
                frames: VecDeque::new(),
                triangles: 0,
                shown_at: f64::NEG_INFINITY,
            },
        }
    }

    /// Applies one frame. False means the socket broke the protocol.
    fn on_frame(&mut self, bytes: &[u8]) -> bool {
        let now = now_ms();
        let event = match self.session.receive(bytes, now) {
            Err(_) => return false,
            Ok(Got::Welcome) => {
                self.align = true;
                None
            }
            Ok(Got::Unavailable { creating }) => {
                crate::collab::leave_notice(client::rooms::refused(creating));
                crate::collab::go_home();
                return true;
            }
            Ok(Got::Full) => {
                crate::collab::leave_notice(&format!(
                    "The server is running its limit of {} rooms, so #{} could not start. Join one below.",
                    game::rooms::MAX_ROOMS,
                    self.session.room
                ));
                crate::collab::go_home();
                return true;
            }
            Ok(Got::Event(e)) => e,
        };
        if let Some(e) = &event {
            self.hear(e, now);
        }
        match event {
            Some(Event::RoundStart) => {
                self.benched = false;
                self.align = true;
                self.camera = Camera::Follow;
                self.zoom = None;
            }
            Some(Event::Caught { hider, .. }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toast = Some(Toast {
                    text: ui::caught(&ui::name_of(&roster, hider)),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Thawed { hider, by }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toast = Some(Toast {
                    text: if hider == by {
                        ui::thawed_out(&ui::name_of(&roster, hider))
                    } else {
                        ui::thawed(&ui::name_of(&roster, hider), &ui::name_of(&roster, by))
                    },
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Delivered { by, .. }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toast = Some(Toast {
                    text: ui::delivered(&ui::name_of(&roster, by)),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Freed { hider, .. }) => {
                let map = self.map(now);
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toast = Some(Toast {
                    text: ui::freed(&ui::name_of(&roster, hider), map),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Refused(why)) => self.ui.refused.set(Some(ui::refusal(why))),
            // Keys held into a pause would carry you off on resume.
            Some(Event::Paused(true)) => self.controls.release_keys(),
            Some(Event::Roster) => self.ui.refused.set(None),
            Some(Event::RoundEnd | Event::Replaced | Event::Paused(false)) | None => {}
        }
        self.pump(now);
        true
    }

    fn hear(&mut self, e: &Event, now: f64) {
        let Some(r) = self.session.replica() else {
            return;
        };
        let view = r.view(now);
        let at = sound::listener(&view, self.camera.resolve(&view));
        if let Some(cue) = sound::event(&view, at, e) {
            self.audio.play(cue);
        }
    }

    /// Plays what your own avatar did since the last frame, and keeps the
    /// music in step with the game.
    fn listen(&mut self, now: f64) {
        let Some(r) = self.session.replica() else {
            self.audio.music(None);
            return;
        };
        let view = r.view(now);
        for cue in self.ears.hear(&view) {
            self.audio.play(cue);
        }
        self.audio.music(Some(Mood::of(&view)));
    }

    /// Sends every input tick that is due: one per 50 ms, zero moves too.
    fn pump(&mut self, now: f64) {
        for _ in 0..self.ticker.due(now) {
            let Some(r) = self.session.replica_mut() else {
                continue;
            };
            let me = r.view(now).me;
            if self.align
                && let Some(me) = me
            {
                self.controls.set_yaw(me.body.yaw);
                self.align = false;
            }
            self.controls
                .set_santa(me.is_some_and(|me| me.role == game::Role::Seeker));
            self.controls.set_wings(me.is_some_and(|me| {
                me.role == game::Role::Hider && me.costume.build() == game::Build::Winged
            }));
            let (mv, yaw) = self.controls.intent();
            let jump = self.controls.take_jump();
            let climb = self.controls.climb();
            if let Some(f) = r.input(mv, yaw, jump, climb) {
                self.session.send(&f);
            }
        }
    }

    /// Draws one animation frame.
    fn frame(&mut self, now: f64) {
        self.controls.spin(now);
        self.pump(now);
        self.listen(now);
        self.fit_canvas();
        let map = self.map(now);
        let Some(gpu) = &mut self.gpu else { return };
        let aspect = gpu.aspect();
        let view = self.session.replica().map(|r| r.view(now));
        let Some((view, world)) = view.and_then(|v| v.world.map(|w| (v, w))) else {
            if self
                .backdrop
                .as_ref()
                .is_none_or(|(shown, _)| *shown != map)
            {
                self.backdrop = Some((map, draw::backdrop_world(map)));
            }
            let Some((_, world)) = &self.backdrop else {
                return;
            };
            let (cam, scene) = draw::backdrop(world, now, &mut self.gaits);
            gpu.draw(&cam.view(aspect), &scene.draw());
            self.perf.drew(gpu, now);
            return;
        };
        if view.blind() {
            return;
        }
        let avatars = draw::avatars(&view);
        self.gaits.update_world(&avatars, now, world);
        let mode = self.camera.resolve(&view);
        let cam = match mode {
            Camera::Follow => view.me.map(|me| lightrender::FollowCamera {
                look: self.controls.look(),
                ..draw::follow(world.setting, me.body, self.controls.intent().1)
            }),
            Camera::Spectate(id) => avatars
                .iter()
                .find(|a| a.id == id)
                .map(|a| draw::orbit(world.setting, a.body, a.body.yaw + self.orbit_yaw)),
        };
        let cam = cam
            .unwrap_or_else(|| draw::orbit(world.setting, game::Body::default(), self.orbit_yaw));
        let zoom = draw::Zoom::next(self.zoom, draw::free_distance(world, &cam), now);
        self.zoom = Some(zoom);
        let own = view.me.filter(|_| mode == Camera::Follow).map(|me| me.id);
        let (camera, mut scene) = draw::shot(world, &avatars, &cam, zoom, own, aspect, &self.gaits);
        client::presents::dress(
            world,
            view.gifts,
            view.tick,
            &avatars,
            now,
            &mut scene.instances,
            &mut scene.wedges,
        );
        gpu.draw(&camera, &scene.draw());
        self.perf.drew(gpu, now);
    }

    fn fit_canvas(&mut self) {
        let Some(c) = &self.canvas else { return };
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(MAX_DPR));
        let w = (f64::from(c.client_width()) * dpr).round().max(1.0) as u32;
        let h = (f64::from(c.client_height()) * dpr).round().max(1.0) as u32;
        if [w, h] != self.size {
            c.set_width(w);
            c.set_height(h);
            self.size = [w, h];
            if let Some(g) = &mut self.gpu {
                g.resize(w, h);
            }
        }
    }

    /// Tab: watch the next player.
    /// The lobby's map, or the room before the first frame.
    fn map(&self, now: f64) -> game::MapChoice {
        self.session
            .replica()
            .map(|r| r.view(now).config.map)
            .unwrap_or_default()
    }

    pub fn cycle_camera(&mut self) {
        if let Some(r) = self.session.replica() {
            self.camera = self.camera.cycle(&r.view(now_ms()));
            self.zoom = None;
        }
    }

    pub fn configure(&self, config: LobbyConfig) {
        self.session.send(&game::Replica::configure(config));
    }

    pub fn pick(&self, plays: Option<game::Part>) {
        self.session.send(&game::Replica::pick(plays));
    }

    /// Starts the round. A host waiting out another one ends that first, as
    /// the room takes `edits` and Start only in the lobby.
    pub fn start(&self, edits: Option<LobbyConfig>) {
        let waiting = self
            .session
            .replica()
            .is_some_and(|r| r.view(now_ms()).phase != Phase::Lobby);
        if waiting {
            self.to_lobby();
        }
        if let Some(config) = edits {
            self.configure(config);
        }
        self.session.send(&game::Replica::start());
    }

    pub fn to_lobby(&self) {
        self.session.send(&game::Replica::to_lobby());
    }

    pub fn paused(&self) -> bool {
        self.session
            .replica()
            .is_some_and(|r| r.view(now_ms()).paused)
    }

    /// The host stops or restarts the room once a round is counting down
    /// or running; for anyone else, or in the lobby, nothing happens.
    pub fn toggle_pause(&self) {
        let Some(r) = self.session.replica() else {
            return;
        };
        let view = r.view(now_ms());
        if view.host == Some(view.you) && view.phase != Phase::Lobby {
            self.session.send(&game::Replica::pause(!view.paused));
        }
    }

    /// Leaves the running round for the room's lobby. A spectator with no
    /// avatar only changes what it sees.
    pub fn sit_out(&mut self) {
        let playing = self
            .session
            .replica()
            .is_some_and(|r| r.view(now_ms()).me.is_some());
        if playing {
            self.session.send(&game::Replica::sit_out());
        }
        self.benched = true;
    }

    /// Back from the benched lobby to watching the round.
    pub fn watch(&mut self) {
        self.benched = false;
    }
}

/// Leaves the room for the home page. The room closes the socket in reply,
/// and `lost` goes home then; the timer covers a room that never answers.
pub fn leave_room(sh: &Shared) {
    let welcomed = {
        let mut p = sh.borrow_mut();
        let welcomed = p.session.replica().is_some();
        p.session.leave();
        welcomed
    };
    if welcomed {
        set_timeout(crate::collab::go_home, Duration::from_secs(1));
    } else {
        crate::collab::go_home();
    }
}

/// `fps` frames a second, drawing `triangles` each, as the corner shows it.
fn perf_line(fps: usize, triangles: u64) -> String {
    let tris = match triangles {
        0..1_000 => triangles.to_string(),
        1_000..1_000_000 => format!("{:.1}k", triangles as f64 / 1e3),
        _ => format!("{:.2}M", triangles as f64 / 1e6),
    };
    format!("{fps} fps · {tris} triangles")
}

/// Copies app state into the chrome's signals. Call with no borrow held.
pub fn sync(sh: &Shared) {
    let now = now_ms();
    let mut p = sh.borrow_mut();
    let perf = (now - p.perf.shown_at >= PERF_EVERY_MS).then(|| {
        p.perf.shown_at = now;
        perf_line(p.perf.frames.len(), p.perf.triangles)
    });
    p.toast = p.toast.take().filter(|t| t.until_ms > now);
    let ui = p.ui;
    let toast = p.toast.clone();
    let gpu = p.gpu_status.clone();
    let camera = p.camera;
    let (sound, music) = (p.audio.sound_on(), p.audio.music_on());
    let yaw = p.controls.intent().1;
    let between_rounds = p
        .session
        .replica()
        .is_some_and(|r| matches!(r.view(now).phase, Phase::Lobby | Phase::Starting { .. }));
    if between_rounds {
        p.benched = false;
    }
    let benched = p.benched;
    let (screen, lobby, bench, hud, standings, camera, map, cover) = match p.session.replica() {
        None => (
            Screen::Connecting,
            None,
            None,
            None,
            Vec::new(),
            camera,
            None,
            None,
        ),
        Some(r) => {
            let view = r.view(now);
            let camera = camera.resolve(&view);
            let lobby = Lobby {
                humans: ui::humans_here(view.roster),
                is_host: view.host == Some(view.you),
                config: view.config,
                plays: view
                    .roster
                    .iter()
                    .find(|m| m.id == view.you)
                    .and_then(|m| m.plays),
                countdown: ui::countdown(&view),
            };
            let standings = match view.phase {
                Phase::Results { .. } => ui::standings(&view),
                _ => Vec::new(),
            };
            (
                Screen::of(Some(&view)).benched(benched),
                Some(lobby),
                benched.then(|| ui::bench(&view)),
                Some(ui::hud(&view, camera)),
                standings,
                camera,
                minimap::build(&view, yaw),
                ui::cover(&view),
            )
        }
    };
    p.camera = camera;
    drop(p);
    set(ui.screen, screen);
    set(ui.lobby, lobby);
    set(ui.hud, hud);
    set(ui.standings, standings);
    set(ui.minimap, map);
    set(ui.cover, cover);
    set(ui.toast, toast.filter(|_| screen.shows_toasts()));
    set(ui.gpu, gpu);
    set(ui.sound, sound);
    set(ui.music, music);
    set(ui.bench, bench);
    if between_rounds {
        set(ui.goals, None);
    }
    if let Some(perf) = perf {
        set(ui.perf, perf);
    }
}

/// Opens a socket to the room and keeps reopening it with backoff.
pub fn connect(sh: &Shared) {
    let url = crate::collab::url(&sh.borrow().session.room);
    let w: Weak<RefCell<Play>> = Rc::downgrade(sh);
    let (w1, w2, w3) = (w.clone(), w.clone(), w);
    let socket = Socket::open(
        &url,
        Rc::new(move || {
            if let Some(sh) = w1.upgrade() {
                sh.borrow().session.opened();
            }
        }),
        Rc::new(move |bytes: Vec<u8>| {
            if let Some(sh) = w2.upgrade() {
                let ok = sh.borrow_mut().on_frame(&bytes);
                if !ok {
                    lost(&sh);
                }
                sync(&sh);
            }
        }),
        Rc::new(move || {
            if let Some(sh) = w3.upgrade() {
                lost(&sh);
            }
        }),
    );
    match socket {
        Some(s) => sh.borrow_mut().session.attach(s),
        None => lost(sh),
    }
}

fn lost(sh: &Shared) {
    if sh.borrow().session.leaving {
        crate::collab::go_home();
        return;
    }
    let wait = sh.borrow_mut().session.closed();
    sync(sh);
    let sh = sh.clone();
    set_timeout(move || connect(&sh), Duration::from_millis(u64::from(wait)));
}

/// Draws every animation frame for the life of the page.
pub fn animate(sh: Shared) {
    fn tick(sh: Shared) {
        request_animation_frame(move || {
            sh.borrow_mut().frame(now_ms());
            sync(&sh);
            tick(sh);
        });
    }
    tick(sh);
}
