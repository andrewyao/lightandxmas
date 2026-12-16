use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use client::input::{Controls, Dir};
use client::minimap;
use client::rooms;
use client::touch::{Rocker, Stick};
use client::ui::{self, Brief, Camera, Cover, Screen};
use game::rooms::Listing;
use game::rules::MAX_EASE;
use game::{Difficulty, LobbyConfig, MapChoice};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, KeyboardEvent, MouseEvent, PointerEvent};

use crate::collab::{self, Session};
use crate::debug;
use crate::play::{self, Play, Shared, Ui};

type Sv = StoredValue<Shared, LocalStorage>;

const NAME_KEY: &str = "lightxmas.name";
/// Spectator orbit radians per pixel of drag.
const ORBIT_PER_PX: f32 = 0.006;

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn load_name() -> String {
    local_storage()
        .and_then(|s| s.get_item(NAME_KEY).ok().flatten())
        .unwrap_or_default()
}

fn save_name(name: &str) {
    if let Some(s) = local_storage() {
        let _ = s.set_item(NAME_KEY, name);
    }
}

fn typing_into(e: &KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA"))
}

fn pointer_locked() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.pointer_lock_element())
        .is_some()
}

fn on_key(sv: Sv, e: &KeyboardEvent, down: bool) {
    if down {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    }
    if typing_into(e) {
        return;
    }
    if e.code() == "KeyM" {
        if down && !e.repeat() {
            sv.with_value(|sh| {
                let audio = &mut sh.borrow_mut().audio;
                let on = !audio.music_on();
                audio.set_music(on);
            });
        }
        return;
    }
    if e.code() == "KeyP" {
        if down && !e.repeat() {
            sv.with_value(|sh| sh.borrow().toggle_pause());
        }
        return;
    }
    if sv.with_value(|sh| sh.borrow().paused()) {
        return;
    }
    if e.code() == "Tab" {
        e.prevent_default();
        if down {
            sv.with_value(|sh| sh.borrow_mut().cycle_camera());
        }
        return;
    }
    if let Some(d) = Dir::of_code(&e.code()) {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().controls.key(d, down));
    }
    if e.code() == "Space" && !on_button(e) {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().controls.jump(down));
    }
    if Controls::is_dive(&e.code()) {
        sv.with_value(|sh| sh.borrow_mut().controls.dive(down));
    }
}

/// Space on a focused button presses it; leave that alone.
fn on_button(e: &KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| el.tag_name() == "BUTTON")
}

/// Mouse travel turns you, or circles a spectator's camera. Pointer lock
/// reports travel without a button; otherwise a held button drags.
fn on_mouse(sv: Sv, e: &MouseEvent) {
    if !pointer_locked() && e.buttons() & 1 == 0 {
        return;
    }
    let (dx, dy) = (f64::from(e.movement_x()), f64::from(e.movement_y()));
    sv.with_value(|sh| look(&mut sh.borrow_mut(), dx, dy));
}

/// Pixels of drag turn you, or circle a spectator's camera.
fn look(p: &mut Play, dx: f64, dy: f64) {
    match p.camera {
        Camera::Follow if !p.controls.scripted() => p.controls.turn(dx, dy),
        Camera::Follow => {}
        Camera::Spectate(_) => p.orbit_yaw -= dx as f32 * ORBIT_PER_PX,
    }
}

#[derive(Copy, Clone)]
enum Finger {
    Down,
    Move,
    Up,
}

/// A finger on the canvas only says this is a touch screen, so a tap does
/// not lock the mouse; the pads steer.
fn on_touch(sv: Sv, e: &PointerEvent) {
    if e.pointer_type() == "touch" {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().touched = true);
    }
}

/// A touch pad: a one-axis `Rocker`, or the round walk `Stick`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Pad {
    Rocker(Rocker),
    Walk,
}

/// A finger on a pad: which finger, how hard it pushes, from 0 to 1, and
/// where the knob sits, `(right, up)` from -1 to 1.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Thumb {
    finger: i32,
    push: f32,
    knob: (f32, f32),
}

type Held = RwSignal<Option<Thumb>>;

/// A finger on a pad went down, slid, or lifted: pushes the pad by where it
/// is, or lets go. A second finger on the same pad is ignored.
fn on_pad(sv: Sv, kind: Pad, held: Held, e: &PointerEvent, finger: Finger) {
    e.prevent_default();
    let id = e.pointer_id();
    let before = held.get_untracked();
    if before.is_some_and(|t| t.finger != id)
        || (before.is_none() && !matches!(finger, Finger::Down))
    {
        return;
    }
    let Some(el) = e
        .current_target()
        .and_then(|t| t.dyn_into::<Element>().ok())
    else {
        return;
    };
    if matches!(finger, Finger::Down) {
        let _ = el.set_pointer_capture(id);
    }
    let r = el.get_bounding_client_rect();
    let (x, y) = (f64::from(e.client_x()), f64::from(e.client_y()));
    let pad = [r.left(), r.top(), r.width(), r.height()];
    let down = !matches!(finger, Finger::Up);
    sv.with_value(|sh| {
        let mut p = sh.borrow_mut();
        p.touched = true;
        let after = match kind {
            Pad::Rocker(rocker) => {
                let tilt = down.then(|| rocker.tilt(x, y, pad));
                p.controls.stick(rocker, tilt);
                tilt.map(|t| {
                    let k = rocker.knob(x, y, pad);
                    let knob = match rocker {
                        Rocker::Vertical => (0.0, k),
                        Rocker::Horizontal => (k, 0.0),
                    };
                    (t.abs(), knob)
                })
            }
            Pad::Walk => {
                let tilt = down.then(|| Stick::tilt(x, y, pad));
                p.controls.walk_stick(tilt);
                tilt.map(|t| (t.length(), Stick::knob(x, y, pad)))
            }
        };
        held.set(after.map(|(push, knob)| Thumb {
            finger: id,
            push,
            knob,
        }));
    });
}

/// The on-screen Jump button, pressed or let go.
fn jump_button(sv: Sv, e: &PointerEvent, down: bool) {
    e.prevent_default();
    sv.with_value(|sh| sh.borrow_mut().controls.jump(down));
}

#[derive(Clone)]
struct Entry {
    room: String,
    name: String,
    create: bool,
}

/// A new player names themselves first. A shared room URL then opens that
/// room straight away; otherwise the room list does.
#[component]
pub fn App() -> impl IntoView {
    let hash = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default();
    let hash_change = window_event_listener(ev::hashchange, move |_| {
        if let Some(w) = web_sys::window() {
            let _ = w.location().reload();
        }
    });
    on_cleanup(move || hash_change.remove());
    let target = rooms::room_from_hash(&hash);
    let saved = load_name();
    let named = !saved.trim().is_empty();
    let entered = RwSignal::new(
        target
            .clone()
            .filter(|r| named || collab::has_resume(r))
            .map(|room| Entry {
                room,
                name: saved.clone(),
                create: false,
            }),
    );
    let name = RwSignal::new(saved);
    let naming = RwSignal::new(!named);
    let target = StoredValue::new(target);
    let named = Callback::new(move |n: String| {
        save_name(&n);
        name.set(n.clone());
        naming.set(false);
        if let Some(room) = target.get_value() {
            entered.set(Some(Entry {
                room,
                name: n,
                create: false,
            }));
        }
    });
    move || match entered.get() {
        Some(entry) => view! { <RoomView entry/> }.into_any(),
        None if naming.get() => view! { <NameForm name done=named/> }.into_any(),
        None => view! { <Home name naming entered/> }.into_any(),
    }
}

#[component]
fn NameForm(name: RwSignal<String>, done: Callback<String>) -> impl IntoView {
    let draft = RwSignal::new(name.get_untracked());
    let blank = move || draft.get().trim().is_empty();
    view! {
        <main class="app home">
            <form class="card lobby join-panel" data-testid="name-panel" on:submit=move |e| {
                e.prevent_default();
                if !blank() {
                    done.run(draft.get_untracked().trim().to_owned());
                }
            }>
                <p class="eyebrow">"Light & Christmas · Multiplayer"</p>
                <h1>"What's your name?"</h1>
                <Pitch/>
                <label class="row player-name">
                    <span class="label">"Name"</span>
                    <input data-testid="name" maxlength="24" required autofocus prop:value=move || draft.get()
                        on:input=move |e| draft.set(event_target_value(&e))/>
                </label>
                <button class="start" data-testid="continue" disabled=blank>"Continue"</button>
            </form>
        </main>
    }
}

/// What the game is, for someone arriving: played online with others, and
/// never short of players, since bots take the seats nobody fills.
#[component]
fn Pitch() -> impl IntoView {
    view! {
        <p class="pitch" data-testid="pitch">
            "Christmas freeze tag, online. Santa flies around the living room "
            "freezing hiders; hiders thaw each other and try to outlast the clock. "
            "Share a room link to play with friends. Bots fill empty seats."
        </p>
    }
}

/// How often the home page asks for the room list.
const LIST_EVERY: Duration = Duration::from_secs(3);

async fn fetch_listing() -> Option<Listing> {
    let window = web_sys::window()?;
    let resp = JsFuture::from(window.fetch_with_str(&collab::rooms_url()))
        .await
        .ok()?
        .dyn_into::<web_sys::Response>()
        .ok()?;
    if !resp.ok() {
        return None;
    }
    let text = JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

/// The room list. Browsing does not open a game socket or reserve a seat;
/// picking a room, or a new one, enters it under the player's name.
#[component]
fn Home(
    name: RwSignal<String>,
    naming: RwSignal<bool>,
    entered: RwSignal<Option<Entry>>,
) -> impl IntoView {
    let listing = RwSignal::new(None::<Listing>);
    let notice = RwSignal::new(collab::take_notice());
    let pending = RwSignal::new(false);
    let refresh = move || {
        if pending.get_untracked() {
            return;
        }
        pending.set(true);
        spawn_local(async move {
            let got = fetch_listing().await;
            if pending.try_set(false).is_some() {
                return;
            }
            if listing.get_untracked() != got {
                listing.set(got);
            }
        });
    };
    refresh();
    if let Ok(poll) = set_interval_with_handle(refresh, LIST_EVERY) {
        on_cleanup(move || poll.clear());
    }
    let status = move || {
        if pending.get() {
            "Finding rooms…"
        } else {
            "Cannot reach the server. Retrying…"
        }
    };
    let next = move || listing.get().and_then(|l| rooms::next_room(&l));
    // Pushes the room's shareable URL without reloading, then enters it.
    let enter = move |room: String, create: bool| {
        if web_sys::window()
            .and_then(|w| w.history().ok())
            .is_some_and(|h| {
                h.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&format!("#{room}")))
                    .is_ok()
            })
        {
            entered.set(Some(Entry {
                room,
                name: name.get_untracked(),
                create,
            }));
        } else {
            notice.set(Some("Could not open the room. Please try again.".into()));
        }
    };
    view! {
        <main class="app home">
            <section class="card lobby browser" data-testid="home">
                <p class="eyebrow">"Light & Christmas · Multiplayer"</p>
                <h1>"Choose a room"</h1>
                <Pitch/>
                <p class="availability" data-testid="room-count">{move || match listing.get() {
                    None => status().to_owned(),
                    Some(l) if l.full => "Room limit reached. Join an open game.".into(),
                    Some(l) if l.rooms.is_empty() => "No rooms yet. Create the first one!".into(),
                    Some(l) => format!("{} open · {} total", l.rooms.iter().filter(|r| rooms::unavailable(&r.summary).is_none()).count(),l.rooms.len())
                }}</p>
                <p class="refused" role="status" data-testid="home-refused">{move || notice.get()}</p>
                <div class="rooms" data-testid="rooms">
                    <button class="tile create" aria-label="Create room" data-testid="create" disabled=move || next().is_none()
                        on:click=move |_| if let Some(room) = next() { enter(room, true) }>
                        <span aria-hidden="true">"+"</span>"New room"
                    </button>
                    {move || listing.get().map(|l| l.rooms.into_iter().map(|r| {
                        let state = rooms::unavailable(&r.summary);
                        let title = rooms::title(&r.name);
                        let slots = rooms::occupancy(&r.summary);
                        let room = r.name.clone();
                        view! {
                            <button class="tile" data-testid=format!("room-{}", r.name) disabled=state.is_some()
                                on:click=move |_| enter(room.clone(), false)>
                                <small>{state.unwrap_or("Open")}</small>
                                <strong>{title}</strong>
                                <span>{slots}</span>
                                <span class="host">{r.summary.host.map(|h| format!("Host · {h}"))}</span>
                            </button>
                        }
                    }).collect_view())}
                </div>
                <div class="room-footer">
                    <span class="note" data-testid="playing-as">{move || format!("Playing as {}", name.get())}</span>
                    <button class="quiet" data-testid="change-name" on:click=move |_| naming.set(true)>"Change name"</button>
                </div>
            </section>
        </main>
    }
}

/// One room: the canvas, the socket, and the room's chrome.
#[component]
fn RoomView(entry: Entry) -> impl IntoView {
    let Entry { room, name, create } = entry;
    let ui = Ui::new();
    let sh: Shared = Rc::new(RefCell::new(Play::new(
        ui,
        Session::new(room.clone(), name, create),
    )));
    let sv: Sv = StoredValue::new_local(sh);
    let canvas = NodeRef::<html::Canvas>::new();
    let started = StoredValue::new(false);

    Effect::new(move |_| {
        let Some(el) = canvas.get() else { return };
        if started.get_value() {
            return;
        }
        started.set_value(true);
        let sh = sv.get_value();
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(2.0));
        el.set_width((f64::from(el.client_width()) * dpr).max(1.0) as u32);
        el.set_height((f64::from(el.client_height()) * dpr).max(1.0) as u32);
        sh.borrow_mut().canvas = Some(el.clone());
        let gpu_sh = sh.clone();
        spawn_local(async move {
            gpu_sh.borrow_mut().gpu_status = "loading models".into();
            play::sync(&gpu_sh);
            let status = match art::ready().await {
                Err(e) => format!("models unavailable: {e}"),
                Ok(installed) => match lightrender::Gpu::from_canvas(el, installed).await {
                    Ok(gpu) => {
                        gpu_sh.borrow_mut().gpu = Some(gpu);
                        "ready".to_string()
                    }
                    Err(e) => format!("unavailable: {e}"),
                },
            };
            gpu_sh.borrow_mut().gpu_status = status;
            play::sync(&gpu_sh);
        });
        play::connect(&sh);
        debug::install(&sh);
        play::animate(sh);
    });

    let keys = window_event_listener(ev::keydown, move |e| on_key(sv, &e, true));
    let keys_up = window_event_listener(ev::keyup, move |e| on_key(sv, &e, false));
    // A mouse's press counts as a gesture that may start sound, but a touch
    // counts only as the finger lifts.
    let wake = window_event_listener(ev::pointerdown, move |_| {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    });
    let wake_up = window_event_listener(ev::pointerup, move |_| {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    });
    let blur = window_event_listener(ev::blur, move |_| {
        sv.with_value(|sh| sh.borrow_mut().controls.release_keys());
    });
    on_cleanup(move || {
        keys.remove();
        keys_up.remove();
        wake.remove();
        wake_up.remove();
        blur.remove();
    });

    let lock = move |_: MouseEvent| {
        let (follow, touched) = sv.with_value(|sh| {
            let p = sh.borrow();
            (p.camera == Camera::Follow, p.touched)
        });
        if follow
            && !touched
            && ui.screen.get_untracked() == Screen::Game
            && let Some(c) = canvas.get_untracked()
        {
            c.request_pointer_lock();
        }
    };

    // Leaving play for the lobby or the results, or a pause, frees a locked
    // mouse, so their buttons can be clicked.
    Effect::new(move |_| {
        if (ui.screen.get() != Screen::Game || ui.cover.with(Option::is_some))
            && let Some(d) = web_sys::window().and_then(|w| w.document())
        {
            d.exit_pointer_lock();
        }
    });

    let room_label = rooms::title(&room);
    view! {
        <main class="app">
            <canvas
                node_ref=canvas
                class="stage"
                data-testid="stage"
                on:click=lock
                on:mousemove=move |e: MouseEvent| on_mouse(sv, &e)
                on:pointerdown=move |e: PointerEvent| on_touch(sv, &e)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            ></canvas>
            {move || match ui.screen.get() {
                Screen::Connecting => {
                    view! {
                        <section class="card center" data-testid="connecting">
                            {format!("Connecting to {room_label}…")}
                        </section>
                    }
                        .into_any()
                }
                Screen::Lobby => view! { <LobbyPanel sv ui room=room.clone()/> }.into_any(),
                Screen::Game => view! { <HudPanel sv ui/> }.into_any(),
                Screen::Results => view! { <ResultsPanel sv ui/> }.into_any(),
            }}
            <ul class="toasts" data-testid="toasts">
                {move || {
                    ui.toasts
                        .get()
                        .into_iter()
                        .map(|t| view! { <li>{t.text}</li> })
                        .collect_view()
                }}
            </ul>
            <PauseCover sv ui/>
            <footer class="status" data-testid="gpu-status">
                <span class="gpu">{move || format!("GPU {}", ui.gpu.get())}</span>
                <div class="perf" data-testid="perf">{move || ui.perf.get()}</div>
                <a class="credit" href=client::music::LICENCE_URL target="_blank" rel="noopener">
                    {client::music::CREDIT}
                </a>
            </footer>
        </main>
    }
}

#[component]
fn PlayersStepper(config: Signal<LobbyConfig>, send: Callback<LobbyConfig>) -> impl IntoView {
    let step = move |up: bool| ui::players_stepped(config.get(), up);
    view! {
        <div class="stepper">
            <button
                aria-label="Decrease Players" data-testid="players-minus"
                disabled=move || step(false).is_none()
                on:click=move |_| {
                    if let Some(c) = step(false) {
                        send.run(c);
                    }
                }
            >
                "−"
            </button>
            <output data-testid="players">{move || config.get().players}</output>
            <button
                aria-label="Increase Players" data-testid="players-plus"
                disabled=move || step(true).is_none()
                on:click=move |_| {
                    if let Some(c) = step(true) {
                        send.run(c);
                    }
                }
            >
                "+"
            </button>
        </div>
    }
}

/// A slider from "Easy for Santa" (0) to "Easy for Hiders" (`MAX_EASE`).
#[component]
fn EaseSlider(
    #[prop(into)] value: Signal<u8>,
    #[prop(into)] testid: String,
    #[prop(into)] label: String,
    on_input: Callback<f64>,
) -> impl IntoView {
    view! {
        <input
            type="range"
            class="ease-track"
            min="0"
            max=MAX_EASE.to_string()
            step="1"
            aria-label=label
            data-testid=testid
            prop:value=move || value.get().to_string()
            on:input=move |e| {
                if let Ok(v) = event_target_value(&e).parse::<f64>() {
                    on_input.run(v);
                }
            }
        />
    }
}

#[component]
fn LobbyPanel(sv: Sv, ui: Ui, room: String) -> impl IntoView {
    let server = Signal::derive(move || ui.lobby.get().map(|l| l.config).unwrap_or_default());
    // The host's latest edit, shown until the room echoes it back. Without it,
    // a second edit made before the first echo starts from the stale config
    // and silently undoes the first.
    let draft = RwSignal::new(None::<LobbyConfig>);
    Effect::new(move |_| {
        if draft.get_untracked() == Some(server.get()) {
            draft.set(None);
        }
    });
    let config = Signal::derive(move || draft.get().unwrap_or_else(|| server.get()));
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    let send = Callback::new(move |c: LobbyConfig| {
        draft.set(Some(c));
        sv.with_value(|sh| sh.borrow().configure(c));
    });
    let countdown = move || ui.lobby.get().and_then(|l| l.countdown);
    let number = |e: &ev::Event| event_target_value(e).trim().parse::<u64>().ok();
    let share = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();
    let copied = RwSignal::new(None);

    let players = move || {
        view! {
            <div class="players-head" data-testid="roster-heading">
                <span class="label">
                    "Players"
                    <Show when=move || {
                        ui.lobby.get().is_some_and(|l| l.humans < config.get().players)
                    }>
                        <small class="hint-text">" (Bots fill the rest)"</small>
                    </Show>
                </span>
                {move || {
                    if is_host() && !ui.benched.get() {
                        view! { <PlayersStepper config send/> }.into_any()
                    } else {
                        view! { <output class="count">{move || config.get().players}</output> }
                            .into_any()
                    }
                }}
            </div>
            <ul class="roster" data-testid="roster">
                {move || {
                    ui.lobby
                        .get()
                        .map(|l| l.roster)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|line| view! { <li>{line}</li> })
                        .collect_view()
                }}
            </ul>
        }
    };
    let host_controls = move || {
        view! {
            <div class="host" data-testid="host-controls">
            <section class="block">
                <span class="label">"Difficulty"</span>
                <div class="row difficulty">
                    {Difficulty::ALL
                        .into_iter()
                        .map(|k| {
                            view! {
                                <button
                                    aria-pressed=move || (config.get().difficulty == k).to_string() class:on=move || config.get().difficulty == k
                                    data-testid=format!("skill-{}", ui::skill_name(k).to_lowercase())
                                    on:click=move |_| {
                                        send.run(LobbyConfig { difficulty: k, ..config.get() })
                                    }
                                >
                                    {ui::skill_name(k)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="note" data-testid="skill-note">
                    {move || ui::skill_note(config.get())}
                </p>
            </section>
            <section class="block">
                <span class="label">"Map"</span>
                <div class="row map">
                    {MapChoice::ALL
                        .into_iter()
                        .map(|m| {
                            view! {
                                <button
                                    aria-pressed=move || (config.get().map == m).to_string() class:on=move || config.get().map == m
                                    data-testid=format!("map-{}", ui::map_key(m))
                                    on:click=move |_| send.run(LobbyConfig { map: m, ..config.get() })
                                >
                                    {m.name()}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="note" data-testid="map-note">
                    {move || ui::map_note(config.get().map)}
                </p>
            </section>
            <section class="block ease">
                <div class="ends" aria-hidden="true">
                    <span class="santa">"Easy for Santa"</span>
                    <span class="hiders">"Easy for Hiders"</span>
                </div>
                <EaseSlider
                    value=Signal::derive(move || config.get().ease)
                    testid="ease"
                    label="Easy for Santa to easy for hiders"
                    on_input=Callback::new(move |v| send.run(ui::eased(config.get(), v)))
                />
            </section>
            <details class="advanced"><summary>"Advanced"</summary>
                <label class="row">
                    <span class="label">"You play"</span>
                    <select
                        data-testid="host-plays"
                        title="Your part in the next round only, to try it out"
                        prop:value=move || ui::part_key(config.get().host_plays)
                        on:change=move |e| {
                            let host_plays = ui::part_of(&event_target_value(&e));
                            send.run(LobbyConfig { host_plays, ..config.get() });
                        }
                    >
                        {ui::part_choices()
                            .into_iter()
                            .map(|(key, label)| view! { <option value=key>{label}</option> })
                            .collect_view()}
                    </select>
                </label>
                <div class="fields">
                    <label class="row">
                        <span class="label">"Seed"</span>
                        <input
                            data-testid="seed"
                            placeholder="random"
                            prop:value=move || config.get().seed.map(|s| s.to_string()).unwrap_or_default()
                            on:change=move |e| send.run(LobbyConfig { seed: number(&e), ..config.get() })
                        />
                    </label>
                    <label class="row">
                        <span class="label">"Hide (s)"</span>
                        <input
                            type="number"
                            min="1"
                            max="255"
                            data-testid="hide-secs"
                            prop:value=move || config.get().hide_secs.to_string()
                            on:change=move |e| {
                                if let Some(v) = number(&e) {
                                    let hide_secs = v.clamp(1, 255) as u8;
                                    send.run(LobbyConfig { hide_secs, ..config.get() });
                                }
                            }
                        />
                    </label>
                    <label class="row">
                        <span class="label">"Seek (s)"</span>
                        <input
                            type="number"
                            min="1"
                            max="3600"
                            data-testid="seek-secs"
                            prop:value=move || config.get().seek_secs.to_string()
                            on:change=move |e| {
                                if let Some(v) = number(&e) {
                                    let seek_secs = v.clamp(1, 3600) as u16;
                                    send.run(LobbyConfig { seek_secs, ..config.get() });
                                }
                            }
                        />
                    </label>
                </div>
            </details>
            </div>
        }
    };
    let start = move || {
        view! {
            <div class="launch">
                <button
                    class="start"
                    data-testid="start"
                    disabled=move || countdown().is_some()
                    on:click=move |_| {
                        crate::usage::track("game_started");
                        sv.with_value(|sh| sh.borrow().start());
                    }
                >
                    "Start"
                </button>
            </div>
        }
    };
    let benched = move || {
        view! {
            <p class="note" data-testid="benched">
                "A round is running. You'll play in the next one."
            </p>
            <div class="row">
                <button
                    data-testid="watch"
                    on:click=move |_| sv.with_value(|sh| sh.borrow_mut().watch())
                >
                    "Watch the round"
                </button>
            </div>
        }
    };

    view! {
        <section class="card lobby room" data-testid="lobby">
            <p class="eyebrow">{move || if is_host() { "Host a game" } else { "Game lobby" }}</p>
            <h1>{rooms::title(&room)}</h1>
            <fieldset class="controls" disabled=move || countdown().is_some()>
                <section class="block">{players}</section>
                <Show when=move || is_host() && !ui.benched.get()>
                    {host_controls}
                </Show>
            </fieldset>
            <p class="countdown" data-testid="countdown">{countdown}</p>
            {move || {
                if ui.benched.get() {
                    benched().into_any()
                } else if is_host() {
                    start().into_any()
                } else {
                    view! {
                        <Show when=move || countdown().is_none()>
                            <p class="availability">"Waiting for the host to start…"</p>
                        </Show>
                    }
                    .into_any()
                }
            }}
            <p class="refused" data-testid="refused">{move || ui.refused.get()}</p>
            <div class="invite" data-testid="invite">
                <button class="copy-invite" data-testid="copy-invite"
                    on:click={
                        let link = share.clone();
                        move |_| copy_link(&link, copied)
                    }
                >
                    {move || match copied.get() {
                        None => "Copy invite link",
                        Some(true) => "Link copied! Send it to friends",
                        Some(false) => "Copy the address bar to invite friends",
                    }}
                </button>
                <span class="share">{share}</span>
            </div>
            <div class="room-footer">
                <button class="quiet"
                    data-testid="leave-room"
                    title="Leave this room for the room list"
                    on:click=move |_| play::leave_room(&sv.get_value())
                >
                    "Leave room"
                </button>
            </div>
        </section>
    }
}

/// Puts the room's link on the clipboard and says whether it worked, for
/// two seconds. Pages served over plain http on a LAN have no clipboard,
/// so the button sends friends to the address bar instead of claiming a copy.
fn copy_link(link: &str, copied: RwSignal<Option<bool>>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let navigator = window.navigator();
    let has_clipboard =
        js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|c| !c.is_undefined());
    if !has_clipboard {
        copied.set(Some(false));
        return;
    }
    let written = navigator.clipboard().write_text(link);
    spawn_local(async move {
        copied.set(Some(JsFuture::from(written).await.is_ok()));
        set_timeout(
            move || {
                copied.try_set(None);
            },
            Duration::from_secs(2),
        );
    });
}

fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The host's way out of a round, back to the lobby's settings.
#[component]
fn ToLobby(sv: Sv, ui: Ui, label: &'static str) -> impl IntoView {
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    view! {
        <Show when=is_host>
            <button
                class="to-lobby"
                data-testid="to-lobby"
                title="End the round for everyone and change settings"
                on:click=move |_| sv.with_value(|sh| sh.borrow().to_lobby())
            >
                {label}
            </button>
        </Show>
    }
}

#[component]
fn HudPanel(sv: Sv, ui: Ui) -> impl IntoView {
    let hud = move || ui.hud.get();
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    let paused = move || ui.cover.with(Option::is_some);
    view! {
        <header class="topbar">
            <span class="brand">"Light and Christmas"</span>
            <button
                class="icon"
                class:off=move || !ui.sound.get()
                data-testid="sound"
                title=move || if ui.sound.get() { "Sound on" } else { "Sound off" }
                aria-label=move || if ui.sound.get() { "Sound on" } else { "Sound off" }
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.sound_on();
                        audio.set_sound(on);
                    })
                }
            >
                {move || if ui.sound.get() { "🔊" } else { "🔇" }}
            </button>
            <button
                class="icon"
                class:off=move || !ui.music.get()
                data-testid="music"
                title=move || if ui.music.get() { "Music on (M)" } else { "Music off (M)" }
                aria-label=move || if ui.music.get() { "Music on" } else { "Music off" }
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.music_on();
                        audio.set_music(on);
                    })
                }
            >
                "♪"
            </button>
            <Show when=move || ui.hud.with(|h| h.as_ref().is_some_and(|h| h.brief.is_some()))>
                <button
                    class="goals-toggle"
                    class:off=move || !ui.goals.get()
                    data-testid="goals-toggle"
                    aria-pressed=move || ui.goals.get().to_string()
                    title=move || if ui.goals.get() { "Hide the goals" } else { "Show the goals" }
                    on:mousedown=|e: MouseEvent| e.prevent_default()
                    on:click=move |_| ui.goals.update(|g| *g = !*g)
                >
                    "Goals"
                </button>
            </Show>
            <Show when=is_host>
                <button
                    class="icon"
                    data-testid="pause"
                    title=move || if paused() { "Resume (P)" } else { "Pause for everyone (P)" }
                    aria-label=move || if paused() { "Resume" } else { "Pause" }
                    on:mousedown=|e: MouseEvent| e.prevent_default()
                    on:click=move |_| sv.with_value(|sh| sh.borrow().toggle_pause())
                >
                    {move || if paused() { "▶" } else { "⏸" }}
                </button>
            </Show>
            <button
                data-testid="leave-round"
                title=move || {
                    if is_host() {
                        "End the round for everyone and change settings"
                    } else {
                        "Leave this round and wait in the room's lobby"
                    }
                }
                on:click=move |_| {
                    sv.with_value(|sh| {
                        if is_host() { sh.borrow().to_lobby() } else { sh.borrow_mut().sit_out() }
                    })
                }
            >
                "Leave"
            </button>
        </header>
        <MinimapPanel ui/>
        // Santa waits out the hide with his eyes shut, and nothing to steer.
        <Show when=move || ui.hud.with(|h| h.as_ref().is_some_and(|h| !h.blind))>
            <TouchControls sv steers=Memo::new(move |_| {
                ui.hud.with(|h| match h.as_ref() {
                    Some(h) if h.seeker => Steers::Santa,
                    Some(h) if h.wings => Steers::Angel,
                    _ => Steers::Walker,
                })
            }).into()/>
        </Show>
        {move || {
            hud()
                .map(|h| {
                    let seeker = h.seeker;
                    view! {
                        <div class="hud" data-testid="hud">
                            <span class="role" class:seeker=seeker data-testid="role">
                                {h.role.clone()}
                            </span>
                            <span data-testid="phase">{h.phase}</span>
                            <span class="clock" data-testid="clock">{clock(h.seconds)}</span>
                            {h
                                .hiders_left
                                .map(|n| {
                                    view! {
                                        <span data-testid="hiders-left">
                                            {format!("{n} still free")}
                                        </span>
                                    }
                                })}
                        </div>
                        {h
                            .gift
                            .clone()
                            .map(|text| {
                                view! {
                                    <div class="gift" data-testid="gift">
                                        {text}
                                    </div>
                                }
                            })}
                        {h
                            .watching
                            .clone()
                            .map(|name| {
                                view! {
                                    <div class="watching" data-testid="watching">
                                        {format!("Watching {name} · Tab to switch")}
                                    </div>
                                }
                            })}
                        {if h.blind {
                            view! {
                                <div class="blind" data-testid="blind">
                                    <p>{format!("Eyes shut, Santa… {}", h.seconds)}</p>
                                    <p class="note">"Everyone is hiding round the house. Not yet, Santa!"</p>
                                    {h.brief.clone().map(|b| view! { <BriefCard brief=b/> })}
                                </div>
                            }
                                .into_any()
                        } else {
                            h.brief
                                .clone()
                                .filter(|_| ui.goals.get())
                                .map(|b| view! { <BriefCard brief=b/> })
                                .into_any()
                        }}
                        <Show when=move || h.hint>
                        <p class="hint mouse-only">
                            {if seeker {
                                "Your sleigh flies by itself! · A/D or ←/→ to steer · Space, W, or ↑ to fly up · S or ↓ to swoop down · tag them all! · M for music"
                            } else if h.wings {
                                "W/S or ↑/↓ to move · A/D or ←/→ to turn · hold Space to fly up · C or Shift to swoop down · bounce on a pad by the tree to thaw a frozen friend · carry glowing gifts to a house's glowing door · M for music"
                            } else {
                                "W/S or ↑/↓ to move · A/D or ←/→ to turn · Space to jump · bounce on a pad by the tree to thaw a frozen friend · stand by a glowing gift, then carry it to a house's glowing door · click to look with the mouse · M for music"
                            }}
                            {move || is_host().then_some(" · P to pause")}
                        </p>
                        </Show>
                    }
                })
        }}
    }
}

#[component]
fn BriefCard(brief: Brief) -> impl IntoView {
    view! {
        <div class="brief" data-testid="brief">
            <h1>{brief.title}</h1>
            <ul>{brief.lines.into_iter().map(|l| view! { <li>{l}</li> }).collect_view()}</ul>
        </div>
    }
}

/// Over everything while the host has the room paused, taking every click
/// and touch so nothing underneath moves anyone.
#[component]
fn PauseCover(sv: Sv, ui: Ui) -> impl IntoView {
    let swallow = |e: PointerEvent| {
        e.prevent_default();
        e.stop_propagation();
    };
    move || {
        ui.cover.get().map(|c| {
            let body = match c {
                Cover::Host => view! {
                    <h1>"Paused"</h1>
                    <button
                        class="start resume"
                        data-testid="resume"
                        on:click=move |_| sv.with_value(|sh| sh.borrow().toggle_pause())
                    >
                        "▶ Resume"
                    </button>
                }
                .into_any(),
                Cover::Guest(line) => view! {
                    <h1>"⏸"</h1>
                    <p data-testid="paused-by">{line}</p>
                }
                .into_any(),
            };
            view! {
                <div
                    class="pause-cover"
                    data-testid="pause-cover"
                    on:pointerdown=swallow
                    on:pointermove=swallow
                    on:contextmenu=move |e: MouseEvent| e.prevent_default()
                >
                    {body}
                </div>
            }
        })
    }
}

/// The minimap while you are in play. The `<svg>` outlives each redraw so
/// its pulses keep time.
#[component]
fn MinimapPanel(ui: Ui) -> impl IntoView {
    let part = move |f: fn(&minimap::Minimap) -> String| {
        move || ui.minimap.with(|m| m.as_ref().map(f).unwrap_or_default())
    };
    // Most of the map, so it is replaced only when the set changes; walking
    // and turning only move its frame.
    let walls = Memo::new(move |_| {
        ui.minimap.with(|m| {
            m.as_ref()
                .map(|m| minimap::walls(&m.walls))
                .unwrap_or_default()
        })
    });
    view! {
        <Show when=move || ui.minimap.with(Option::is_some)>
            <svg class="minimap" data-testid="minimap" viewBox=minimap::VIEW_BOX>
                <g inner_html=minimap::BACKDROP></g>
                <g clip-path="url(#minimap-clip)">
                    <g inner_html=part(minimap::ground)></g>
                    <g transform=part(minimap::frame) inner_html=move || walls.get()></g>
                    <g inner_html=part(minimap::people)></g>
                </g>
                <g inner_html=part(minimap::rim)></g>
            </svg>
        </Show>
    }
}

/// Who the touch controls steer, so each gets its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Steers {
    /// A climb stick on the left and a turn stick on the right; the sleigh
    /// flies on by itself.
    Santa,
    /// The walk stick on the left and a Jump button on the right.
    Walker,
    /// The walk stick on the left and a climb stick on the right.
    Angel,
}

/// The touch screen's controls for whoever you play (`Steers`). Shown only
/// on touch screens. Each stick pushes harder the farther its knob is from
/// the middle, and the knob's glow shows how hard.
#[component]
fn TouchControls(sv: Sv, steers: Signal<Steers>) -> impl IntoView {
    let left: Held = RwSignal::new(None);
    let right: Held = RwSignal::new(None);
    // Pads gone mid-press, as a round ends, let go of their keys.
    on_cleanup(move || {
        sv.try_with_value(|sh| sh.borrow_mut().controls.release_keys());
    });
    let pad = move |side: &'static str, held: Held, kind: Pad| {
        let (class, testid, ends) = match kind {
            Pad::Rocker(Rocker::Vertical) => ("lift", "pad-lift", ["▲", "▼"]),
            Pad::Rocker(Rocker::Horizontal) => ("turn", "pad-turn", ["◀", "▶"]),
            Pad::Walk => ("walk", "pad-walk", ["", ""]),
        };
        // The knob rides under the thumb, glows as hard as it pushes, and
        // springs back to the middle when let go.
        let knob = move || {
            let t = held.get();
            let (push, (dx, dy)) = t.map_or((0.0, (0.0, 0.0)), |t| (t.push, t.knob));
            format!("--dx: {dx:.3}; --dy: {:.3}; --push: {push:.2}", -dy)
        };
        view! {
            <div
                class=format!("pad {side} {class} touch-only")
                class:held=move || held.with(Option::is_some)
                data-testid=testid
                on:pointerdown=move |e: PointerEvent| on_pad(sv, kind, held, &e, Finger::Down)
                on:pointermove=move |e: PointerEvent| on_pad(sv, kind, held, &e, Finger::Move)
                on:pointerup=move |e: PointerEvent| on_pad(sv, kind, held, &e, Finger::Up)
                on:pointercancel=move |e: PointerEvent| on_pad(sv, kind, held, &e, Finger::Up)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            >
                <i class="slot"></i>
                <b class="end">{ends[0]}</b>
                <b class="end">{ends[1]}</b>
                <i class="knob" style=knob></i>
            </div>
        }
    };
    let jump = move || {
        view! {
            <button
                class="jump touch-only"
                data-testid="jump"
                on:pointerdown=move |e: PointerEvent| jump_button(sv, &e, true)
                on:pointerup=move |e: PointerEvent| jump_button(sv, &e, false)
                on:pointercancel=move |e: PointerEvent| jump_button(sv, &e, false)
                on:pointerleave=move |e: PointerEvent| jump_button(sv, &e, false)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            >
                "Jump"
            </button>
        }
    };
    move || {
        // A new part drops whatever the old pads held.
        left.set(None);
        right.set(None);
        sv.with_value(|sh| sh.borrow_mut().controls.release_keys());
        match steers.get() {
            Steers::Santa => view! {
                {pad("left", left, Pad::Rocker(Rocker::Vertical))}
                {pad("right", right, Pad::Rocker(Rocker::Horizontal))}
            }
            .into_any(),
            Steers::Walker => view! {
                {pad("left", left, Pad::Walk)}
                {jump()}
            }
            .into_any(),
            Steers::Angel => view! {
                {pad("left", left, Pad::Walk)}
                {pad("right", right, Pad::Rocker(Rocker::Vertical))}
            }
            .into_any(),
        }
    }
}

#[component]
fn ResultsPanel(sv: Sv, ui: Ui) -> impl IntoView {
    view! {
        <section class="card center results" data-testid="results">
            <h1>"Final standings"</h1>
            <p>
                {move || {
                    ui.hud
                        .get()
                        .map(|h| format!("Next round in {} s", h.seconds))
                        .unwrap_or_default()
                }}
            </p>
            <table class="standings" data-testid="standings">
                <thead>
                    <tr>
                        <th>"#"</th>
                        <th class="who">"Player"</th>
                        <th class="who">"As"</th>
                        <th title="Catches, 3 points each">"Catches"</th>
                        <th title="Gifts delivered, 3 points each">"Gifts"</th>
                        <th title="Rescues, 2 points each">"Rescues"</th>
                        <th>"Points"</th>
                    </tr>
                </thead>
                <tbody>
                    {move || {
                        ui.standings
                            .get()
                            .into_iter()
                            .map(|r| {
                                view! {
                                    <tr class:you=r.you>
                                        <td>{r.rank}</td>
                                        <td class="who">{r.name}</td>
                                        <td class="who">{r.part}</td>
                                        <td>{r.catches}</td>
                                        <td>{r.gifts}</td>
                                        <td>{r.rescues}</td>
                                        <td class="points">{r.points}</td>
                                    </tr>
                                }
                            })
                            .collect_view()
                    }}
                </tbody>
            </table>
            <div class="row">
                <ToLobby sv ui label="Back to lobby"/>
                <button
                    data-testid="leave-room"
                    on:click=move |_| play::leave_room(&sv.get_value())
                >
                    "Leave room"
                </button>
            </div>
        </section>
    }
}
