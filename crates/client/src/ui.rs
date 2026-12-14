//! What the chrome shows, as plain values derived from a `ViewState`: the
//! screen, the camera mode, the HUD, and the lobby rules.

use game::rules::{Knob, MAX_EASE, MAX_PLAYERS, MIN_PLAYERS, players_per_santa, santas};
use game::{
    Control, Difficulty, Link, LobbyConfig, Member, Phase, PlayerId, Refusal, Role, Status,
    ViewState,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Connecting,
    Lobby,
    Game,
    Results,
}

impl Screen {
    /// `None` is a socket that has not been welcomed yet.
    pub fn of(view: Option<&ViewState<'_>>) -> Screen {
        match view.map(|v| v.phase) {
            None => Screen::Connecting,
            Some(Phase::Lobby | Phase::Starting { .. }) => Screen::Lobby,
            Some(Phase::Hiding { .. } | Phase::Seeking { .. }) => Screen::Game,
            Some(Phase::Results { .. }) => Screen::Results,
        }
    }

    /// What a player who left the running round sees: the room's lobby,
    /// until the next round seats them again.
    pub fn benched(self, benched: bool) -> Screen {
        match self {
            Screen::Game | Screen::Results if benched => Screen::Lobby,
            s => s,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Camera {
    /// Behind your own avatar.
    Follow,
    /// Circling someone else, because you are not playing.
    Spectate(PlayerId),
}

/// Players in the round other than you, by id.
fn watchable(view: &ViewState<'_>) -> Vec<PlayerId> {
    let mut ids: Vec<PlayerId> = view.others.iter().map(|a| a.id).collect();
    ids.sort();
    ids
}

impl Camera {
    /// Follow while you are in the round, frozen included. Otherwise keep
    /// watching the current target while it is still in, else the first
    /// player who is.
    pub fn resolve(self, view: &ViewState<'_>) -> Camera {
        if view.me.is_some() {
            return Camera::Follow;
        }
        let ids = watchable(view);
        match self {
            Camera::Spectate(t) if ids.contains(&t) => self,
            _ => ids.first().map_or(self, |&t| Camera::Spectate(t)),
        }
    }

    /// Tab: the next player after the current target.
    pub fn cycle(self, view: &ViewState<'_>) -> Camera {
        let Camera::Spectate(t) = self.resolve(view) else {
            return Camera::Follow;
        };
        let ids = watchable(view);
        let next = ids.iter().find(|&&id| id > t).or(ids.first());
        next.map_or(self, |&id| Camera::Spectate(id))
    }
}

pub fn name_of(roster: &[Member], id: PlayerId) -> String {
    roster
        .iter()
        .find(|m| m.id == id)
        .map_or_else(|| format!("Player {}", id.0), |m| m.name.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hud {
    pub role: String,
    pub phase: &'static str,
    /// Whole seconds left in the phase, rounded up.
    pub seconds: u32,
    /// `None` while blind: the seeker's snapshots carry no hiders then.
    pub hiders_left: Option<usize>,
    /// The seeker's screen is black while hiders hide.
    pub blind: bool,
    /// Whom a spectator is watching.
    pub watching: Option<String>,
    /// You are a hider with wings.
    pub wings: bool,
    /// What your gift errand needs next, if you are on one.
    pub gift: Option<String>,
}

/// A hider costume's name and what it is good at, for the HUD.
pub fn character(c: game::Costume) -> (&'static str, &'static str) {
    use game::Costume as C;
    let name = match c {
        C::Gingerbread => "Gingerbread man",
        C::CandyCane => "Candy cane",
        C::Ornament => "Ornament",
        C::TeddyBear => "Teddy bear",
        C::Stocking => "Stocking",
        C::Elf => "Elf",
        C::MarchingBand => "Drummer",
        C::Snowman => "Snowman",
        C::PolarBear => "Polar bear",
        C::Angel => "Angel",
    };
    let talent = match c.build() {
        game::Build::Plain => "steady on your feet",
        game::Build::Speedy => "runs fast, jumps low",
        game::Build::Bouncy => "walks slowly, jumps high",
        game::Build::Winged => "flies",
    };
    (name, talent)
}

pub fn hud(view: &ViewState<'_>, camera: Camera) -> Hud {
    let role = match view.me {
        Some(m) if m.status == Status::Frozen => {
            "Frozen under the tree · a friend can thaw you".to_owned()
        }
        Some(m) if m.role == Role::Seeker => "Santa".to_owned(),
        Some(m) => {
            let (name, talent) = character(m.costume);
            format!("{name} · {talent}")
        }
        None => "Spectating".to_owned(),
    };
    let wings = view
        .me
        .is_some_and(|m| m.role == Role::Hider && m.costume.build() == game::Build::Winged);
    let phase = match view.phase {
        Phase::Lobby | Phase::Starting { .. } => "Lobby",
        Phase::Hiding { .. } => "Hide!",
        Phase::Seeking { .. } => "Santa's coming",
        Phase::Results { .. } => "Results",
    };
    let watching = match camera {
        Camera::Spectate(id) => Some(name_of(view.roster, id)),
        Camera::Follow => None,
    };
    let hiding = view
        .me
        .is_some_and(|m| m.role == Role::Hider && m.status == Status::Active);
    let gift = if !hiding {
        None
    } else if view.carrying().is_some() {
        Some("🎁 Bring the gift to a Gingerbread House!".to_owned())
    } else {
        view.picking_up().map(|part| {
            let bar: String = (0..10)
                .map(|k| {
                    if (k as f32) < part * 10.0 {
                        '■'
                    } else {
                        '□'
                    }
                })
                .collect();
            format!("Hold still to pick up the gift {bar}")
        })
    };
    Hud {
        gift,
        role,
        phase,
        seconds: view.seconds_left.ceil() as u32,
        hiders_left: (!view.blind()).then_some(view.hiders_left),
        blind: view.blind(),
        watching,
        wings,
    }
}

/// The results' headline.
pub fn winner(role: Role) -> &'static str {
    match role {
        Role::Seeker => "Santa wins! Everyone's under the tree",
        Role::Hider => "The hiders win! Merry Christmas",
    }
}

pub fn skill_name(skill: Difficulty) -> &'static str {
    match skill {
        Difficulty::Easy => "Easy",
        Difficulty::Medium => "Medium",
        Difficulty::Hard => "Hard",
    }
}

/// What `config.difficulty` means, in one line: how bots play, and the
/// Santas it draws from `config.players`.
pub fn skill_note(config: LobbyConfig) -> String {
    let bots = match config.difficulty {
        Difficulty::Easy => "Bots play gently",
        Difficulty::Medium => "Bots play smart",
        Difficulty::Hard => "Bots play their best",
    };
    let n = santas(config.players, config.difficulty);
    let s = if n == 1 { "" } else { "s" };
    format!(
        "{bots} · {n} Santa{s}, 1 per {} players",
        players_per_santa(config.difficulty)
    )
}

/// "Starting in 3…" while the room counts down to the round.
pub fn countdown(view: &ViewState<'_>) -> Option<String> {
    let Phase::Starting { .. } = view.phase else {
        return None;
    };
    Some(match view.seconds_left.ceil() as u32 {
        0 => "Starting…".into(),
        n => format!("Starting in {n}…"),
    })
}

/// What the pause cover shows: the host a Resume button, everyone else who
/// stopped the game. `None` while the room runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    Host,
    Guest(String),
}

pub fn cover(view: &ViewState<'_>) -> Option<Cover> {
    if !view.paused {
        return None;
    }
    Some(match view.host {
        Some(h) if h == view.you => Cover::Host,
        Some(h) => Cover::Guest(format!("{} paused the game", name_of(view.roster, h))),
        None => Cover::Guest("The game is paused".into()),
    })
}

/// The toast when `name` is caught.
pub fn caught(name: &str) -> String {
    format!("{name} is frozen under the tree")
}

/// The toast when `by` thaws `name`.
pub fn thawed(name: &str, by: &str) -> String {
    format!("{by} thawed {name}!")
}

/// The toast when `by` brings a gift to a Gingerbread House.
pub fn delivered(by: &str) -> String {
    format!("{by} brought a gift to a Gingerbread House! A friend comes out soon…")
}

/// The toast when a new friend comes out of a Gingerbread House.
pub fn freed(name: &str) -> String {
    format!("{name} came out of the Gingerbread House to hide!")
}

pub fn refusal(why: Refusal) -> String {
    match why {
        Refusal::NotHost => "Only the host can change the game.".into(),
        Refusal::NotInLobby => "A round is starting or already running.".into(),
        Refusal::BadConfig => "Those settings are out of range.".into(),
        Refusal::NotInRound => "You are not in a round.".into(),
    }
}

/// `config` with one more or one fewer player, or `None` outside
/// `MIN_PLAYERS..=MAX_PLAYERS`.
pub fn players_stepped(config: LobbyConfig, up: bool) -> Option<LobbyConfig> {
    let players = if up {
        config.players.checked_add(1)?
    } else {
        config.players.checked_sub(1)?
    };
    (MIN_PLAYERS..=MAX_PLAYERS)
        .contains(&players)
        .then_some(LobbyConfig { players, ..config })
}

/// A slider's `value` as an ease, rounded and held to its range. A junk
/// value is even.
pub fn ease_of(value: f64) -> u8 {
    if value.is_finite() {
        value.round().clamp(0.0, f64::from(MAX_EASE)) as u8
    } else {
        MAX_EASE / 2
    }
}

/// `config` with the ease slider at `value`.
pub fn eased(config: LobbyConfig, value: f64) -> LobbyConfig {
    LobbyConfig {
        ease: ease_of(value),
        ..config
    }
}

pub fn knob_name(knob: Knob) -> &'static str {
    match knob {
        Knob::HiderSpeed => "Hider speed",
        Knob::HiderJump => "Jump height",
        Knob::GiftWeight => "Gift weight",
        Knob::Unwrap => "Unwrap time",
        Knob::Houses => "Gingerbread Houses",
        Knob::Reach => "Santa's reach",
    }
}

/// Where `knob`'s slider sits: its pin, or else the ease it follows.
pub fn knob_ease(config: LobbyConfig, knob: Knob) -> u8 {
    config.pins.get(knob).unwrap_or(config.ease)
}

/// The number `knob` plays at in `config`'s round. An unpinned knob strays
/// a little at random at Start, so its number is marked "≈".
pub fn knob_value(config: LobbyConfig, knob: Knob) -> String {
    let v = knob.at(
        knob_ease(config, knob),
        santas(config.players, config.difficulty),
    );
    let text = match knob {
        Knob::HiderSpeed => format!("{v:.1} u/s"),
        Knob::HiderJump => format!("×{v:.2}"),
        Knob::GiftWeight => match ((1.0 - v) * 100.0).round() as u8 {
            0 => "full speed".into(),
            slow => format!("−{slow}% speed"),
        },
        // `Tuning::at` plays whole seconds.
        Knob::Unwrap => format!("{} s", v.round()),
        Knob::Houses if v == 1.0 => "1 house".into(),
        Knob::Houses => format!("{v} houses"),
        Knob::Reach => format!("{v:.1} u"),
    };
    match config.pins.get(knob) {
        Some(_) => text,
        None => format!("≈ {text}"),
    }
}

/// `config` with `knob` pinned at the slider's `value`.
pub fn pinned(config: LobbyConfig, knob: Knob, value: f64) -> LobbyConfig {
    LobbyConfig {
        pins: config.pins.with(knob, Some(ease_of(value))),
        ..config
    }
}

/// `config` with `knob` following the ease again.
pub fn unpinned(config: LobbyConfig, knob: Knob) -> LobbyConfig {
    LobbyConfig {
        pins: config.pins.with(knob, None),
        ..config
    }
}

/// Humans connected now.
pub fn humans_here(roster: &[Member]) -> u8 {
    let n = roster
        .iter()
        .filter(|m| m.control == Control::Human && m.link == Link::Online)
        .count();
    n.min(u8::MAX as usize) as u8
}

/// A roster line: the name and what is special about the member.
pub fn roster_line(m: &Member, you: PlayerId, host: Option<PlayerId>) -> String {
    let mut tags = Vec::new();
    if m.id == you {
        tags.push("you");
    }
    if Some(m.id) == host {
        tags.push("host");
    }
    if m.control == Control::Bot {
        tags.push("bot");
    }
    if m.link == Link::Away {
        tags.push("away");
    }
    if m.seat == game::Seat::Spectating {
        tags.push("spectating");
    }
    if tags.is_empty() {
        m.name.clone()
    } else {
        format!("{} ({})", m.name, tags.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use game::{AvatarView, Body, Seat, Tick, Vec2};

    use super::*;

    fn member(id: u32, control: Control, link: Link) -> Member {
        Member {
            id: PlayerId(id),
            name: format!("p{id}"),
            control,
            seat: Seat::Playing,
            link,
        }
    }

    fn avatar(id: u32, role: Role, status: Status) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(id as f32, 0.0),
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            costume: game::Costume::of(PlayerId(id)),
        }
    }

    fn view<'a>(
        roster: &'a [Member],
        phase: Phase,
        me: Option<AvatarView>,
        others: Vec<AvatarView>,
    ) -> ViewState<'a> {
        ViewState {
            you: PlayerId(1),
            host: Some(PlayerId(1)),
            config: LobbyConfig::default(),
            roster,
            phase,
            world: None,
            me,
            others,
            hiders_left: 2,
            seconds_left: 2.2,
            tuning: game::rules::Tuning::default(),
            paused: false,
            gifts: &[],
            tick: game::Tick(0),
        }
    }

    const SEEKING: Phase = Phase::Seeking { until: Tick(100) };

    #[test]
    fn the_pause_cover_offers_the_host_resume_and_names_the_host_to_everyone_else() {
        let roster = [
            Member {
                name: "Ada".into(),
                ..member(1, Control::Human, Link::Online)
            },
            member(2, Control::Human, Link::Online),
        ];
        let mut v = view(&roster, SEEKING, None, Vec::new());
        assert_eq!(cover(&v), None, "running");
        v.paused = true;
        assert_eq!(cover(&v), Some(Cover::Host));
        v.you = PlayerId(2);
        assert_eq!(cover(&v), Some(Cover::Guest("Ada paused the game".into())));
    }

    #[test]
    fn the_screen_follows_the_phase() {
        let roster = [];
        assert_eq!(Screen::of(None), Screen::Connecting);
        let at = |phase| Screen::of(Some(&view(&roster, phase, None, Vec::new())));
        assert_eq!(at(Phase::Lobby), Screen::Lobby);
        assert_eq!(at(Phase::Hiding { until: Tick(9) }), Screen::Game);
        assert_eq!(at(SEEKING), Screen::Game);
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
        };
        assert_eq!(at(results), Screen::Results);
    }

    #[test]
    fn a_benched_player_sees_the_lobby_until_the_round_is_over() {
        assert_eq!(Screen::Game.benched(true), Screen::Lobby);
        assert_eq!(Screen::Results.benched(true), Screen::Lobby);
        assert_eq!(Screen::Game.benched(false), Screen::Game);
        assert_eq!(Screen::Connecting.benched(true), Screen::Connecting);
    }

    #[test]
    fn a_frozen_player_keeps_its_own_camera_and_reads_why() {
        let roster = [];
        let me = avatar(1, Role::Hider, Status::Frozen);
        let v = view(&roster, SEEKING, Some(me), Vec::new());
        assert_eq!(Camera::Spectate(PlayerId(2)).resolve(&v), Camera::Follow);
        assert_eq!(
            hud(&v, Camera::Follow).role,
            "Frozen under the tree · a friend can thaw you"
        );
    }

    #[test]
    fn each_bot_skill_has_its_own_name_and_a_one_line_note_with_its_santas() {
        let names: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_name).collect();
        assert_eq!(names.len(), Difficulty::ALL.len());
        let c = |players, difficulty| LobbyConfig {
            players,
            difficulty,
            ..LobbyConfig::default()
        };
        assert_eq!(
            skill_note(c(10, Difficulty::Easy)),
            "Bots play gently · 3 Santas, 1 per 3 players"
        );
        assert_eq!(
            skill_note(c(4, Difficulty::Medium)),
            "Bots play smart · 1 Santa, 1 per 4 players"
        );
        assert_eq!(
            skill_note(c(10, Difficulty::Hard)),
            "Bots play their best · 2 Santas, 1 per 5 players"
        );
    }

    #[test]
    fn an_unpinned_knob_follows_the_ease_roughly_and_a_pinned_one_holds_exactly() {
        let c = LobbyConfig {
            players: 6,
            difficulty: Difficulty::Easy,
            ease: 0,
            ..LobbyConfig::default()
        };
        let names: std::collections::BTreeSet<_> = Knob::ALL.into_iter().map(knob_name).collect();
        assert_eq!(names.len(), Knob::ALL.len());
        let values = |c| Knob::ALL.map(|k| knob_value(c, k));
        assert_eq!(
            values(c),
            [
                "≈ 3.2 u/s",
                "≈ ×0.75",
                "≈ −50% speed",
                "≈ 12 s",
                "≈ 1 house",
                "≈ 2.5 u"
            ]
        );
        let easy = LobbyConfig {
            ease: MAX_EASE,
            ..c
        };
        assert_eq!(
            values(easy),
            [
                "≈ 4.8 u/s",
                "≈ ×1.25",
                "≈ full speed",
                "≈ 3 s",
                "≈ 3 houses",
                "≈ 1.5 u"
            ]
        );

        let held = pinned(c, Knob::Houses, 100.4);
        assert_eq!(knob_ease(held, Knob::Houses), MAX_EASE);
        assert_eq!(knob_value(held, Knob::Houses), "3 houses");
        assert_eq!(knob_ease(held, Knob::Reach), 0, "the others still follow");
        let moved = eased(held, 50.0);
        assert_eq!(
            knob_value(moved, Knob::Houses),
            "3 houses",
            "a pin ignores the ease"
        );
        assert_eq!(knob_ease(moved, Knob::Reach), 50);
        assert_eq!(knob_value(moved, Knob::Unwrap), "≈ 8 s");
        let freed = unpinned(moved, Knob::Houses);
        assert_eq!(knob_ease(freed, Knob::Houses), 50);
        assert_eq!(knob_value(freed, Knob::Houses), "≈ 2 houses");
    }

    #[test]
    fn the_lobby_counts_down_only_while_starting() {
        let roster = [];
        let mut v = view(
            &roster,
            Phase::Starting { until: Tick(9) },
            None,
            Vec::new(),
        );
        v.seconds_left = 4.2;
        assert_eq!(countdown(&v).as_deref(), Some("Starting in 5…"));
        v.seconds_left = 0.0;
        assert_eq!(countdown(&v).as_deref(), Some("Starting…"));
        assert_eq!(Screen::of(Some(&v)), Screen::Lobby);
        let lobby = view(&roster, Phase::Lobby, None, Vec::new());
        assert_eq!(countdown(&lobby), None);
        assert_eq!(countdown(&view(&roster, SEEKING, None, Vec::new())), None);
    }

    #[test]
    fn the_toasts_name_who_froze_and_who_won() {
        assert_eq!(caught("Ann"), "Ann is frozen under the tree");
        assert_eq!(thawed("Ann", "Bo"), "Bo thawed Ann!");
        assert_eq!(
            winner(Role::Seeker),
            "Santa wins! Everyone's under the tree"
        );
        assert_eq!(winner(Role::Hider), "The hiders win! Merry Christmas");
    }

    #[test]
    fn a_player_follows_and_a_spectator_watches_the_first_player() {
        let roster = [];
        let others = vec![
            avatar(4, Role::Hider, Status::Frozen),
            avatar(3, Role::Hider, Status::Active),
            avatar(2, Role::Seeker, Status::Active),
        ];
        let me = avatar(1, Role::Hider, Status::Active);
        let v = view(&roster, SEEKING, Some(me), others.clone());
        assert_eq!(Camera::Spectate(PlayerId(3)).resolve(&v), Camera::Follow);

        let late = view(&roster, SEEKING, None, others.clone());
        assert_eq!(Camera::Follow.resolve(&late), Camera::Spectate(PlayerId(2)));
        assert_eq!(
            Camera::Spectate(PlayerId(4)).resolve(&late),
            Camera::Spectate(PlayerId(4)),
            "a frozen teammate is still worth watching"
        );
        assert_eq!(
            Camera::Spectate(PlayerId(9)).resolve(&late),
            Camera::Spectate(PlayerId(2)),
            "drops a target who left"
        );
    }

    #[test]
    fn tab_cycles_through_players_and_wraps() {
        let roster = [];
        let others = vec![
            avatar(2, Role::Seeker, Status::Active),
            avatar(5, Role::Hider, Status::Active),
        ];
        let v = view(&roster, SEEKING, None, others);
        let a = Camera::Follow.cycle(&v);
        assert_eq!(a, Camera::Spectate(PlayerId(5)));
        assert_eq!(a.cycle(&v), Camera::Spectate(PlayerId(2)));
        let playing = view(
            &roster,
            SEEKING,
            Some(avatar(1, Role::Hider, Status::Active)),
            Vec::new(),
        );
        assert_eq!(
            a.cycle(&playing),
            Camera::Follow,
            "no tabbing while playing"
        );
    }

    #[test]
    fn the_hud_names_role_phase_and_rounds_seconds_up() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let seeker = avatar(1, Role::Seeker, Status::Active);
        let hiding = Phase::Hiding { until: Tick(9) };
        let h = hud(
            &view(&roster, hiding, Some(seeker), Vec::new()),
            Camera::Follow,
        );
        assert_eq!(
            (h.role.as_str(), h.phase, h.seconds, h.hiders_left, h.blind),
            ("Santa", "Hide!", 3, None, true)
        );
        let h = hud(
            &view(&roster, SEEKING, None, Vec::new()),
            Camera::Spectate(PlayerId(2)),
        );
        assert_eq!(h.role, "Spectating");
        assert_eq!(h.watching.as_deref(), Some("p2"));
        assert!(!h.blind);
        assert!(!h.wings);
    }

    #[test]
    fn the_hud_shows_a_pickup_filling_and_then_where_to_take_the_gift() {
        use game::{Gift, GiftId, GiftState, Picker};
        let roster = [];
        let me = avatar(1, Role::Hider, Status::Active);
        let picking = [Gift {
            id: GiftId(0),
            state: GiftState::Loose {
                at: game::Vec3::new(0.0, 0.0, 0.0),
                picker: Some(Picker {
                    by: PlayerId(1),
                    since: Tick(0),
                    done: Tick(40),
                }),
            },
        }];
        let v = ViewState {
            gifts: &picking,
            tick: Tick(20),
            ..view(&roster, SEEKING, Some(me), Vec::new())
        };
        assert_eq!(
            hud(&v, Camera::Follow).gift.as_deref(),
            Some("Hold still to pick up the gift ■■■■■□□□□□")
        );
        let carried = [Gift {
            id: GiftId(0),
            state: GiftState::Carried { by: PlayerId(1) },
        }];
        let v = ViewState {
            gifts: &carried,
            ..view(&roster, SEEKING, Some(me), Vec::new())
        };
        let h = hud(&v, Camera::Follow);
        assert!(h.gift.is_some_and(|g| g.contains("Gingerbread House")));
        let v = view(&roster, SEEKING, Some(me), Vec::new());
        assert_eq!(hud(&v, Camera::Follow).gift, None);
    }

    #[test]
    fn the_hud_names_a_hiders_character_and_whether_it_flies() {
        let roster = [];
        let mut me = avatar(1, Role::Hider, Status::Active);
        me.costume = game::Costume::Angel;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert_eq!((h.role.as_str(), h.wings), ("Angel · flies", true));
        me.costume = game::Costume::Snowman;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert_eq!(
            (h.role.as_str(), h.wings),
            ("Snowman · runs fast, jumps low", false)
        );
        me.role = Role::Seeker;
        me.costume = game::Costume::Angel;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert!(!h.wings, "Santa flies his sleigh, not wings");
    }

    #[test]
    fn the_players_stepper_runs_from_two_to_the_most_players() {
        let c = |players| LobbyConfig {
            players,
            ..LobbyConfig::default()
        };
        assert_eq!(players_stepped(c(2), false), None);
        assert_eq!(players_stepped(c(2), true), Some(c(3)));
        assert_eq!(players_stepped(c(10), false), Some(c(9)));
        assert_eq!(players_stepped(c(MAX_PLAYERS), true), None);
        assert_eq!(
            players_stepped(c(MAX_PLAYERS), false),
            Some(c(MAX_PLAYERS - 1))
        );
    }

    #[test]
    fn the_ease_slider_rounds_and_holds_to_its_range() {
        let c = LobbyConfig::default();
        assert_eq!(eased(c, 32.4).ease, 32);
        assert_eq!(eased(c, 400.0).ease, MAX_EASE);
        assert_eq!(eased(c, -1e9).ease, 0);
        assert_eq!(
            eased(c, f64::NAN).ease,
            MAX_EASE / 2,
            "a junk value is even"
        );
    }

    #[test]
    fn roster_lines_tag_you_the_host_and_bots() {
        let m = member(1, Control::Human, Link::Online);
        assert_eq!(
            roster_line(&m, PlayerId(1), Some(PlayerId(1))),
            "p1 (you, host)"
        );
        let b = member(3, Control::Bot, Link::Online);
        assert_eq!(roster_line(&b, PlayerId(1), Some(PlayerId(1))), "p3 (bot)");
        let plain = member(2, Control::Human, Link::Online);
        assert_eq!(roster_line(&plain, PlayerId(1), None), "p2");
    }
}
