use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use client::input::Dir;
use client::minimap;
use client::rooms;
use client::ui::{self, Camera, Count, Screen};
use game::rooms::Listing;
use game::{Difficulty, LobbyConfig};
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
/// A finger drag turns this many times as far as the same mouse travel.
const TOUCH_TURN: f64 = 1.6;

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

/// A finger on the canvas: the left thumb steers, other fingers look.
fn on_touch(sv: Sv, e: &PointerEvent, finger: Finger) {
    if e.pointer_type() != "touch" {
        return;
    }
    e.prevent_default();
    let (id, x, y) = (
        e.pointer_id(),
        f64::from(e.client_x()),
        f64::from(e.client_y()),
    );
    let (ui, knob) = sv.with_value(|sh| {
        let mut p = sh.borrow_mut();
        p.touched = true;
        match finger {
            Finger::Down => {
                let width = p
                    .canvas
                    .as_ref()
                    .map_or(0.0, |c| f64::from(c.client_width()));
                p.touches.down(id, x, y, width);
                if let Some(c) = &p.canvas {
                    let _ = c.set_pointer_capture(id);
                }
            }
            Finger::Move => {
                if let Some((dx, dy)) = p.touches.moved(id, x, y) {
                    look(&mut p, dx * TOUCH_TURN, dy * TOUCH_TURN);
                }
            }
            Finger::Up => p.touches.up(id),
        }
        let stick = p.touches.stick();
        p.controls.stick(stick);
        (p.ui, p.touches.knob())
    });
    if ui.stick.with_untracked(|k| *k != knob) {
        ui.stick.set(knob);
    }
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

/// Shared URLs open the guest form unless this tab can resume a seat.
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
    let entered = RwSignal::new(
        target
            .clone()
            .filter(|r| collab::has_resume(r))
            .map(|room| Entry {
                room,
                name: load_name(),
                create: false,
            }),
    );
    move || match entered.get() {
        None => view! { <Home target=target.clone() entered/> }.into_any(),
        Some(entry) => view! { <RoomView entry/> }.into_any(),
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

fn go_to(room: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_hash(room);
    }
}

/// Browsing a room does not open its game socket or reserve a seat.
#[component]
fn Home(target: Option<String>, entered: RwSignal<Option<Entry>>) -> impl IntoView {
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
    if let Some(room) = target {
        let title = rooms::title(&room);
        let name = RwSignal::new(load_name());
        let room = StoredValue::new(room);
        let summary = move || {
            listing
                .get()?
                .rooms
                .into_iter()
                .find(|r| r.name == room.get_value())
                .map(|r| r.summary)
        };
        let disabled = move || {
            name.get().trim().is_empty()
                || summary().is_none_or(|s| rooms::unavailable(&s).is_some())
        };
        return view! {
            <main class="app home">
                <form class="card lobby join-panel" data-testid="join-panel" on:submit=move |e| {
                    e.prevent_default();
                    if !disabled() {
                        let name = name.get_untracked().trim().to_owned();
                        save_name(&name);
                        entered.set(Some(Entry { room: room.get_value(), name, create: false }));
                    }
                }>
                    <p class="eyebrow">"Join a game"</p>
                    <h1>{title}</h1>
                    <p class="availability" aria-live="polite">{move || match summary() {
                        Some(s) => format!("{} · {}",rooms::occupancy(&s),rooms::unavailable(&s).unwrap_or("Open")),
                        None if listing.get().is_none() => status().into(),
                        None => "Room no longer available".into(),
                    }}</p>
                    <label class="row player-name">
                        <span class="label">"Name"</span>
                        <input data-testid="name" maxlength="24" required prop:value=move || name.get()
                            on:input=move |e| name.set(event_target_value(&e))/>
                    </label>
                    <button class="start" data-testid="join" disabled=disabled>"Join"</button>
                    <button class="quiet" type="button" on:click=move |_| collab::go_home()>"Back to rooms"</button>
                </form>
            </main>
        }.into_any();
    }
    let next = move || listing.get().and_then(|l| rooms::next_room(&l));
    let create = move |_| {
        let Some(room) = next() else { return };
        // Push the normal shareable URL without reloading or putting create intent in it.
        if web_sys::window()
            .and_then(|w| w.history().ok())
            .is_some_and(|h| {
                h.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&format!("#{room}")))
                    .is_ok()
            })
        {
            entered.set(Some(Entry {
                room,
                name: load_name(),
                create: true,
            }));
        } else {
            notice.set(Some("Could not open the room. Please try again.".into()));
        }
    };
    view! {
        <main class="app home">
            <section class="card lobby browser" data-testid="home">
                <p class="eyebrow">"Light and Christmas"</p>
                <h1>"Choose a room"</h1>
                <p class="availability" data-testid="room-count">{move || match listing.get() {
                    None => status().to_owned(),
                    Some(l) if l.full => "Room limit reached. Join an open game.".into(),
                    Some(l) if l.rooms.is_empty() => "No rooms yet. Create the first one!".into(),
                    Some(l) => format!("{} open · {} total", l.rooms.iter().filter(|r| rooms::unavailable(&r.summary).is_none()).count(),l.rooms.len())
                }}</p>
                <p class="refused" role="status" data-testid="home-refused">{move || notice.get()}</p>
                <div class="rooms" data-testid="rooms">
                    <button class="tile create" aria-label="Create room" data-testid="create" disabled=move || next().is_none() on:click=create>
                        <span aria-hidden="true">"+"</span>"New room"
                    </button>
                    {move || listing.get().map(|l| l.rooms.into_iter().map(|r| {
                        let state = rooms::unavailable(&r.summary);
                        let title = rooms::title(&r.name);
                        let slots = rooms::occupancy(&r.summary);
                        view! {
                            <button class="tile" disabled=state.is_some() on:click=move |_| go_to(&r.name)>
                                <small>{state.unwrap_or("Open")}</small>
                                <strong>{title}</strong>
                                <span>{slots}</span>
                                <span class="host">{r.summary.host.map(|h| format!("Host · {h}"))}</span>
                            </button>
                        }
                    }).collect_view())}
                </div>
            </section>
        </main>
    }.into_any()
}

/// One room: the canvas, the socket, and the room's chrome.
#[component]
fn RoomView(entry: Entry) -> impl IntoView {
    let Entry { room, name, create } = entry;
    let ui = Ui::new(name.clone());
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

    // Leaving play for the lobby or the results frees a locked mouse, so
    // their buttons can be clicked.
    Effect::new(move |_| {
        if ui.screen.get() != Screen::Game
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
                on:pointerdown=move |e: PointerEvent| on_touch(sv, &e, Finger::Down)
                on:pointermove=move |e: PointerEvent| on_touch(sv, &e, Finger::Move)
                on:pointerup=move |e: PointerEvent| on_touch(sv, &e, Finger::Up)
                on:pointercancel=move |e: PointerEvent| on_touch(sv, &e, Finger::Up)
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
            <footer class="status" data-testid="gpu-status">
                {move || format!("GPU {}", ui.gpu.get())}
                <div class="perf" data-testid="perf">{move || ui.perf.get()}</div>
                <a class="credit" href=client::music::LICENCE_URL target="_blank" rel="noopener">
                    {client::music::CREDIT}
                </a>
            </footer>
        </main>
    }
}

#[component]
fn Stepper(
    label: &'static str,
    testid: &'static str,
    count: Count,
    config: Signal<LobbyConfig>,
    send: Callback<LobbyConfig>,
) -> impl IntoView {
    let value = move || match count {
        Count::Humans => config.get().humans,
        Count::Bots => config.get().bots,
    };
    let step = move |up: bool| ui::stepped(config.get(), count, up);
    view! {
        <div class="stepper">
            <span class="label">{label}</span>
            <button
                aria-label=format!("Decrease {label}") data-testid=format!("{testid}-minus")
                disabled=move || step(false).is_none()
                on:click=move |_| {
                    if let Some(c) = step(false) {
                        send.run(c);
                    }
                }
            >
                "−"
            </button>
            <output data-testid=testid>{value}</output>
            <button
                aria-label=format!("Increase {label}") data-testid=format!("{testid}-plus")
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
    let blocked = move || ui.lobby.get().and_then(|l| l.blocked);
    let number = |e: &ev::Event| event_target_value(e).trim().parse::<u64>().ok();
    let share = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();

    let host_controls = move || {
        view! {
            <div class="controls" data-testid="host-controls">
                <Stepper label="Humans" testid="humans" count=Count::Humans config send/>
                <Stepper label="Bots" testid="bots" count=Count::Bots config send/>
                <label class="row balance">
                    <span class="label">"Hiders ← Balance → Santa"</span>
                    <input
                        type="range"
                        min="-100"
                        max="100"
                        step="5"
                        data-testid="balance"
                        prop:value=move || config.get().balance.to_string()
                        on:input=move |e| {
                            if let Ok(v) = event_target_value(&e).parse::<f64>() {
                                send.run(ui::balanced(config.get(), v));
                            }
                        }
                    />
                    <output data-testid="balance-value">
                        {move || ui::balance_label(config.get().balance)}
                    </output>
                </label>
                <div class="row difficulty">
                    <span class="label">"Bot intelligence"</span>
                    {Difficulty::ALL
                        .into_iter()
                        .map(|k| {
                            view! {
                                <button
                                    aria-pressed=move || (config.get().bot_skill == k).to_string() class:on=move || config.get().bot_skill == k
                                    data-testid=format!("skill-{}", ui::skill_name(k).to_lowercase())
                                    title=ui::skill_note(k)
                                    on:click=move |_| {
                                        send.run(LobbyConfig { bot_skill: k, ..config.get() })
                                    }
                                >
                                    {ui::skill_name(k)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="note" data-testid="skill-note">
                    {move || ui::skill_note(config.get().bot_skill)}
                </p>
                <details><summary>"Advanced"</summary>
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
                    disabled=move || blocked().is_some()
                    title=move || blocked().unwrap_or_default()
                    on:click=move |_| sv.with_value(|sh| sh.borrow().start())
                >
                    "Start"
                </button>
                <p class="note">{move || blocked().unwrap_or_default()}</p>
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
        <section class="card lobby" data-testid="lobby">
            <p class="eyebrow">{move || if is_host() { "Host a game" } else { "Game lobby" }}</p>
            <h1>{rooms::title(&room)}</h1>
            <Show when=move || is_host() && !ui.benched.get()>
                <label class="row player-name">
                    <span class="label">"Name"</span>
                    <input
                        data-testid="name"
                        maxlength="24" placeholder="Your name"
                        prop:value=move || ui.name.get()
                        on:change=move |e| {
                            let name = event_target_value(&e).trim().to_owned();
                            save_name(&name);
                            ui.name.set(name.clone());
                            play::rename(&sv.get_value(), name);
                        }
                    />
                </label>
                {host_controls}
            </Show>
            <h2>"Players · "{move || ui.lobby.get().map(|l| format!("{} / {} humans", l.humans, config.get().humans))}</h2>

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
            {move || {
                if ui.benched.get() {
                    benched().into_any()
                } else if is_host() {
                    start().into_any()
                } else {
                    view! { <p class="availability">"Waiting for the host to start…"</p> }.into_any()
                }
            }}
            <p class="refused" data-testid="refused">{move || ui.refused.get()}</p>
            <div class="room-footer">
                <span class="share">{share}</span>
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
    view! {
        <div class="corner">
            <button
                data-testid="leave-round"
                title="Leave this round and wait in the room's lobby"
                on:click=move |_| sv.with_value(|sh| sh.borrow_mut().sit_out())
            >
                "Leave round"
            </button>
            <ToLobby sv ui label="Lobby"/>
        </div>
        <div class="speakers">
            <button
                data-testid="sound"
                title="Sound effects"
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.sound_on();
                        audio.set_sound(on);
                    })
                }
            >
                {move || if ui.sound.get() { "Sound on" } else { "Sound off" }}
            </button>
            <button
                data-testid="music"
                title="Music (M)"
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.music_on();
                        audio.set_music(on);
                    })
                }
            >
                {move || if ui.music.get() { "Music on" } else { "Music off" }}
            </button>
        </div>
        <MinimapPanel ui/>
        {move || {
            hud()
                .map(|h| {
                    let seeker = h.role == "Santa";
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
                            .watching
                            .clone()
                            .map(|name| {
                                view! {
                                    <div class="watching" data-testid="watching">
                                        {format!("Watching {name} · Tab to switch")}
                                    </div>
                                }
                            })}
                        {h
                            .blind
                            .then(|| {
                                view! {
                                    <div class="blind" data-testid="blind">
                                        <p>{format!("Eyes shut, Santa… {}", h.seconds)}</p>
                                        <p class="note">"Everyone is hiding round the house. Not yet, Santa!"</p>
                                    </div>
                                }
                            })}
                        <p class="hint mouse-only">
                            {if seeker {
                                "Your sleigh flies by itself! · A/D or ←/→ to steer · Space, W, or ↑ to fly up · S or ↓ to swoop down · tag them all! · M for music"
                            } else {
                                "W/S or ↑/↓ to move · A/D or ←/→ to turn · Space to jump · bounce on a pad by the tree to thaw a frozen friend · click to look with the mouse · M for music"
                            }}
                        </p>
                        <p class="hint touch-only">
                            {if seeker {
                                "Left thumb to drive · drag on the right to look · hold Jump to fly"
                            } else {
                                "Left thumb to move · drag on the right to look · Jump to jump"
                            }}
                        </p>
                        <TouchControls sv ui/>
                    }
                })
        }}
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

/// The stick under the left thumb while it is held, and a Jump button.
/// Shown only on touch screens.
#[component]
fn TouchControls(sv: Sv, ui: Ui) -> impl IntoView {
    let px = |v: f64| format!("{v}px");
    view! {
        {move || {
            ui.stick
                .get()
                .map(|(origin, knob)| {
                    view! {
                        <div
                            class="stick touch-only"
                            data-testid="stick"
                            style:left=px(origin[0])
                            style:top=px(origin[1])
                        >
                            <div
                                class="knob"
                                style:left=px(knob[0] - origin[0])
                                style:top=px(knob[1] - origin[1])
                            ></div>
                        </div>
                    }
                })
        }}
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
}

#[component]
fn ResultsPanel(sv: Sv, ui: Ui) -> impl IntoView {
    view! {
        <section class="card center results" data-testid="results">
            <h1 data-testid="winner">{move || ui.winner.get().unwrap_or_default()}</h1>
            <p>
                {move || {
                    ui.hud
                        .get()
                        .map(|h| format!("Next round in {} s", h.seconds))
                        .unwrap_or_default()
                }}
            </p>
            <ul class="roster">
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
