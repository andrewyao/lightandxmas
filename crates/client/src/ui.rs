//! What the chrome shows, as plain values derived from a `ViewState`: the
//! screen, the camera mode, the HUD, and the lobby rules.

use game::rules::{MAX_EASE, MAX_PLAYERS, MIN_PLAYERS, capacity};
use game::{
    CATCH_POINTS, Control, Difficulty, GIFT_POINTS, Link, LobbyConfig, MapChoice, Member, Phase,
    PlayerId, RESCUE_POINTS, Refusal, Role, Status, ViewState,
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

    /// Whether the round's messages show. In the lobby they would cover its
    /// buttons and tell of a round you are not watching.
    pub fn shows_toasts(self) -> bool {
        self != Screen::Lobby
    }
}

/// What the lobby tells a player who left the round, while the round goes on
/// and while its results show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bench {
    pub note: String,
    /// The label of the button back to what the others see.
    pub watch: &'static str,
}

pub fn bench(view: &ViewState<'_>) -> Bench {
    let seconds = view.seconds_left.ceil() as u32;
    // A host who waits, as when the last one left mid-round, need not.
    if view.host == Some(view.you) {
        return match view.phase {
            Phase::Results { .. } => Bench {
                note: format!(
                    "The round is over. The next one starts in {seconds} s. Press Start to begin now with these settings."
                ),
                watch: "See the results",
            },
            _ => Bench {
                note: "A round is running. Start ends it for everyone and begins a new one with these settings.".into(),
                watch: "Watch the round",
            },
        };
    }
    // The room seats its connected humans by id, up to its capacity. More
    // can be here: the host may lower the count while someone is away.
    let ahead = view
        .roster
        .iter()
        .filter(|m| m.control == Control::Human && m.link == Link::Online && m.id < view.you)
        .count();
    let seated = ahead < usize::from(capacity(view.config.players));
    match view.phase {
        Phase::Results { .. } => Bench {
            note: format!(
                "The round is over. The next one starts in {seconds} s, and {}.",
                if seated {
                    "you'll play in it"
                } else {
                    "it is full, so you'll watch"
                }
            ),
            watch: "See the results",
        },
        _ => Bench {
            note: format!(
                "A round is running. {}.",
                if seated {
                    "You'll play in the next one"
                } else {
                    "The next one is full, so you'll watch it"
                }
            ),
            watch: "Watch the round",
        },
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
    /// What the HUD says you are; `None` for a character still free, whose
    /// costume goes without saying.
    pub role: Option<String>,
    /// You are Santa.
    pub seeker: bool,
    /// The phase's name; `None` while Santa seeks, which goes without saying.
    pub phase: Option<&'static str>,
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
    /// The keyboard hint shows, early in the round.
    pub hint: bool,
    /// Your side's goals and keys; `None` while you only watch.
    pub guide: Option<Guide>,
    /// The goals card shows by itself: see `goals_up`.
    pub goals_up: bool,
}

/// How long your goals card stays up by itself once you can play, before
/// it folds into the Goals button.
pub const GOALS_SECS: f32 = 4.0;

/// How long into the round the keyboard hint stays up.
pub const HINT_SECS: f32 = 10.0;

/// One thing to do in a round, and what it scores, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub points: Option<u32>,
    pub text: &'static str,
}

/// One side's card in the lobby's countdown: what it is out to do, and
/// the keys that do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guide {
    pub title: &'static str,
    pub goals: Vec<Goal>,
    pub keys: Vec<(&'static str, &'static str)>,
    pub touch: &'static str,
}

/// How to play, while the round counts down: the card for the part you
/// asked for. Left to the draw, nobody knows their side yet, so the card
/// gives the keys every part shares.
pub fn guide(plays: Option<game::Part>) -> Guide {
    plays.map_or_else(drawn_guide, part_guide)
}

fn drawn_guide() -> Guide {
    Guide {
        title: "Your part is a surprise",
        goals: vec![Goal {
            points: None,
            text: "You'll be Santa or a character. Your goals show when the round starts.",
        }],
        keys: vec![
            ("Move", "W S  or  ↑ ↓"),
            ("Turn", "A D  or  ← →"),
            ("Jump, or climb if you fly", "Space"),
        ],
        touch: "Slide anywhere to move and turn.",
    }
}

/// How many characters Santa has yet to freeze.
pub fn free_label(n: usize) -> String {
    let noun = if n == 1 { "character" } else { "characters" };
    format!("{n} {noun} free")
}

/// Where a goal line shows the house icon: the minimap's own
/// (`minimap::HOUSE_ICON`), in place of this mark.
pub const HOUSE_MARK: char = '🏠';

fn part_guide(part: game::Part) -> Guide {
    let game::Part::Hider(costume) = part else {
        return Guide {
            title: "Santa 🎅",
            goals: vec![
                Goal {
                    points: Some(CATCH_POINTS),
                    text: "Fly right up to a player, at their height, to freeze them.",
                },
                Goal {
                    points: None,
                    text: "Your sleigh flies forward by itself. You just steer.",
                },
            ],
            keys: vec![
                ("Steer", "A D  or  ← →"),
                ("Climb", "Hold Space, W or ↑"),
                ("Dive", "S or ↓"),
            ],
            touch: "Slide anywhere: ↑ to rise, ↓ to fall, ←→ to steer.",
        };
    };
    let angel = costume.build() == game::Build::Winged;
    let mut keys = vec![("Forward / back", "W S  or  ↑ ↓"), ("Turn", "A D  or  ← →")];
    if angel {
        keys.extend([("Climb", "Hold Space"), ("Dive", "C or Shift")]);
    } else {
        keys.push(("Jump", "Space"));
    }
    Guide {
        title: character(costume),
        goals: vec![
            Goal {
                points: Some(GIFT_POINTS),
                text: "Stand still by a glowing gift to pick it up, then take it to a glowing door 🏠.",
            },
            Goal {
                points: Some(RESCUE_POINTS),
                text: "Touch a frozen friend at the tree to thaw them.",
            },
        ],
        keys,
        touch: if angel {
            "Slide anywhere to move and turn. Tap the top half to rise, the bottom half to fall."
        } else {
            "Slide anywhere to move and turn. Tap anywhere to jump."
        },
    }
}

/// Whether your goals card shows by itself: while Santa's eyes are shut,
/// then the first `GOALS_SECS` you can move (Santa from the seek, runners
/// from the hide).
pub fn goals_up(view: &ViewState<'_>) -> bool {
    let Some(me) = view.me else {
        return false;
    };
    let hide = f32::from(view.config.hide_secs);
    let seek = f32::from(view.config.seek_secs);
    let elapsed = match (view.phase, me.role) {
        (Phase::Hiding { .. }, Role::Seeker) => return true,
        (Phase::Hiding { .. }, Role::Hider) => hide - view.seconds_left,
        (Phase::Seeking { .. }, Role::Seeker) => seek - view.seconds_left,
        (Phase::Seeking { .. }, Role::Hider) => hide + seek - view.seconds_left,
        (Phase::Lobby | Phase::Starting { .. } | Phase::Results { .. }, _) => return false,
    };
    elapsed < GOALS_SECS
}

/// Whether the keyboard hint still shows: the first `HINT_SECS` of the
/// round, counted from the start of the hide.
pub fn hint(view: &ViewState<'_>) -> bool {
    let hide = f32::from(view.config.hide_secs);
    let elapsed = match view.phase {
        Phase::Hiding { .. } => hide - view.seconds_left,
        Phase::Seeking { .. } => hide + f32::from(view.config.seek_secs) - view.seconds_left,
        Phase::Lobby | Phase::Starting { .. } | Phase::Results { .. } => return false,
    };
    elapsed < HINT_SECS
}

/// A hider costume's name.
pub fn character(c: game::Costume) -> &'static str {
    use game::Costume as C;
    match c {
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
    }
}

pub fn hud(view: &ViewState<'_>, camera: Camera) -> Hud {
    let role = match view.me {
        Some(m) if m.status == Status::Frozen => Some("Frozen under the tree".to_owned()),
        Some(m) if m.role == Role::Seeker => Some("Santa".to_owned()),
        Some(_) => None,
        None => Some("Spectating".to_owned()),
    };
    let wings = view
        .me
        .is_some_and(|m| m.role == Role::Hider && m.costume.build() == game::Build::Winged);
    let phase = match view.phase {
        Phase::Lobby | Phase::Starting { .. } => Some("Lobby"),
        Phase::Hiding { .. } => Some("Hide!"),
        Phase::Seeking { .. } => None,
        Phase::Results { .. } => Some("Results"),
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
        Some(format!("🎁 Bring the gift to {}!", house(view.config.map)))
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
        seeker: view.me.is_some_and(|m| m.role == Role::Seeker),
        hint: hint(view),
        guide: view.me.map(|m| {
            part_guide(match m.role {
                Role::Seeker => game::Part::Santa,
                Role::Hider => game::Part::Hider(m.costume),
            })
        }),
        goals_up: goals_up(view),
        phase,
        seconds: view.seconds_left.ceil() as u32,
        hiders_left: (!view.blind()).then_some(view.hiders_left),
        blind: view.blind(),
        watching,
        wings,
    }
}

/// One line of the final standings table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub rank: u8,
    /// The player's name, "(you)" marked.
    pub name: String,
    pub you: bool,
    /// "Santa", or the hider's character.
    pub part: &'static str,
    pub catches: u16,
    pub gifts: u16,
    pub rescues: u16,
    pub points: u32,
}

/// The round's standings as table rows, best first.
pub fn standings(view: &ViewState<'_>) -> Vec<Row> {
    view.standings
        .iter()
        .map(|s| {
            let a = s.avatar;
            let you = a.id == view.you;
            let name = name_of(view.roster, a.id);
            Row {
                rank: s.rank,
                name: if you { format!("{name} (you)") } else { name },
                you,
                part: match a.role {
                    Role::Seeker => "Santa",
                    Role::Hider => character(a.costume),
                },
                catches: a.score.catches,
                gifts: a.score.gifts,
                rescues: a.score.rescues,
                points: a.score.points(),
            }
        })
        .collect()
}

pub fn skill_name(skill: Difficulty) -> &'static str {
    match skill {
        Difficulty::Easy => "Easy",
        Difficulty::Medium => "Medium",
        Difficulty::Hard => "Hard",
    }
}

/// "Starting in 3…" while the room counts down to the round, or "Off to
/// Union Square in 3…" when it loads the streets round a landmark.
pub fn countdown(view: &ViewState<'_>) -> Option<String> {
    let Phase::Starting { .. } = view.phase else {
        return None;
    };
    let lead = match view.config.map {
        MapChoice::Room => "Starting".to_owned(),
        MapChoice::Streets(l) => format!("Off to {}", l.name()),
    };
    Some(match view.seconds_left.ceil() as u32 {
        0 => format!("{lead}…"),
        n => format!("{lead} in {n}…"),
    })
}

/// A map's key in test ids: `room`, or its landmark's slug.
pub fn map_key(map: MapChoice) -> &'static str {
    match map {
        MapChoice::Room => "room",
        MapChoice::Streets(l) => l.slug(),
    }
}

/// The credit a street map owes OpenStreetMap; the living room owes none.
pub fn map_credit(map: MapChoice) -> Option<&'static str> {
    match map {
        MapChoice::Room => None,
        MapChoice::Streets(_) => Some("© OpenStreetMap contributors"),
    }
}

/// The map after `map`, or before it, wrapping round the ends.
pub fn map_stepped(map: MapChoice, forward: bool) -> MapChoice {
    let all = MapChoice::ALL;
    let i = all.iter().position(|&m| m == map).unwrap_or(0);
    let j = if forward { i + 1 } else { i + all.len() - 1 };
    all.get(j % all.len()).copied().unwrap_or(map)
}

/// A map's button icon: SVG strokes in a 32-unit box.
pub fn map_icon(map: MapChoice) -> &'static str {
    match map {
        // An armchair by the fire.
        MapChoice::Room => {
            r#"<path d="M8 15v-5a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v5"/><path d="M4 15a2 2 0 0 1 4 0v3h16v-3a2 2 0 0 1 4 0v7H4z"/><path d="M7 22v3M25 22v3"/>"#
        }
        // The Opera House's sails over the harbour.
        MapChoice::Streets(game::Landmark::Sydney) => {
            r#"<path d="M3 22h26"/><path d="M5 22c0-6 3-10 8-12-1 4-1 8 0 12"/><path d="M12 22c0-5 3-9 8-11-1 4-1 7 0 11"/><path d="M19 22c1-4 3-7 8-8-1 3-1 5 0 8"/><path d="M3 26.5c2-1.5 4-1.5 6 0s4 1.5 6 0 4-1.5 6 0 4 1.5 6 0"/>"#
        }
        // A San Francisco cable car.
        MapChoice::Streets(game::Landmark::UnionSquare) => {
            r#"<path d="M16 3v5M10 11V8h12v3"/><rect x="5" y="11" width="22" height="11" rx="2"/><path d="M8.5 14h4v4h-4zM14 14h4v4h-4zM19.5 14h4v4h-4z"/><path d="M3 27h26"/><circle cx="11" cy="24.5" r="2"/><circle cx="21" cy="24.5" r="2"/>"#
        }
        // A setback skyscraper.
        MapChoice::Streets(game::Landmark::Rockefeller) => {
            r#"<path d="M4 28h24"/><path d="M12 28V5h8v23"/><path d="M12 13H8v15M20 13h4v15"/><path d="M15 9h2M15 13h2M15 17h2M15 21h2"/>"#
        }
    }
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

/// The toast when `name` has hung frozen long enough to thaw on its own.
pub fn thawed_out(name: &str) -> String {
    format!("{name} thawed out!")
}

/// Where gifts go on `map`, with its article: a Gingerbread House in the
/// room, a lit door on a building in the streets.
pub fn house(map: MapChoice) -> &'static str {
    match map {
        MapChoice::Room => "a Gingerbread House",
        MapChoice::Streets(_) => "a house with a glowing door",
    }
}

/// The toast when `by` brings a gift to a house.
pub fn delivered(by: &str) -> String {
    format!("{by} delivered a gift")
}

/// The toast when a new friend comes out of a house on `map`.
pub fn freed(name: &str, map: MapChoice) -> String {
    let from = match map {
        MapChoice::Room => "the Gingerbread House",
        MapChoice::Streets(_) => "a house",
    };
    format!("{name} came out of {from} to hide!")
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

/// The `<select>` key for `part`: "" for a drawn part.
pub fn part_key(part: Option<game::Part>) -> String {
    match part {
        None => String::new(),
        Some(game::Part::Santa) => "santa".into(),
        Some(game::Part::Hider(c)) => game::Costume::WARDROBE
            .iter()
            .position(|&w| w == c)
            .map_or_else(String::new, |i| format!("hider-{i}")),
    }
}

/// The part a `<select>` key stands for. Anything else draws it.
pub fn part_of(key: &str) -> Option<game::Part> {
    if key == "santa" {
        return Some(game::Part::Santa);
    }
    let i: usize = key.strip_prefix("hider-")?.parse().ok()?;
    game::Costume::WARDROBE
        .get(i)
        .map(|&c| game::Part::Hider(c))
}

/// Every part a player may ask for, as `(key, label)`.
pub fn part_choices() -> Vec<(String, String)> {
    let mut all = vec![
        (part_key(None), "Drawn at random".to_string()),
        (part_key(Some(game::Part::Santa)), "Santa".to_string()),
    ];
    all.extend(game::Costume::WARDROBE.map(|c| {
        (
            part_key(Some(game::Part::Hider(c))),
            character(c).to_owned(),
        )
    }));
    all
}

/// Humans connected now.
pub fn humans_here(roster: &[Member]) -> u8 {
    let n = roster
        .iter()
        .filter(|m| m.control == Control::Human && m.link == Link::Online)
        .count();
    n.min(u8::MAX as usize) as u8
}

/// The lobby's player count: humans joined out of the seats the round has.
pub fn players_label(joined: u8, seats: u8) -> String {
    format!("Players ({joined}/{seats})")
}

#[cfg(test)]
mod tests {
    use game::{AvatarState, AvatarView, Body, Score, Seat, Tick, Vec2};

    use super::*;

    fn member(id: u32, control: Control, link: Link) -> Member {
        Member {
            id: PlayerId(id),
            name: format!("p{id}"),
            control,
            seat: Seat::Playing,
            link,
            plays: None,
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
            standings: Vec::new(),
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
        let results = Phase::Results { until: Tick(9) };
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
    fn a_rounds_messages_stay_out_of_the_lobby() {
        assert!(!Screen::Game.benched(true).shows_toasts());
        assert!(!Screen::Lobby.shows_toasts());
        assert!(Screen::Game.shows_toasts());
        assert!(Screen::Results.shows_toasts());
    }

    #[test]
    fn a_player_who_left_the_round_reads_whether_it_is_over_and_if_they_play_next() {
        let roster: Vec<Member> = (0..3)
            .map(|id| member(id, Control::Human, Link::Online))
            .collect();
        let mut v = view(&roster, SEEKING, None, Vec::new());
        v.you = PlayerId(2);
        v.config.players = 3;
        let read = |v: &ViewState<'_>| {
            let b = bench(v);
            (b.note, b.watch)
        };
        let running = |s: &str| (format!("A round is running. {s}."), "Watch the round");
        let over = |s: &str| {
            let note = format!("The round is over. The next one starts in 3 s, and {s}.");
            (note, "See the results")
        };
        let results = Phase::Results { until: Tick(9) };

        assert_eq!(read(&v), running("You'll play in the next one"));
        v.phase = results;
        assert_eq!(read(&v), over("you'll play in it"));

        v.config.players = 2;
        assert_eq!(read(&v), over("it is full, so you'll watch"));
        v.phase = SEEKING;
        assert_eq!(
            read(&v),
            running("The next one is full, so you'll watch it")
        );

        let one_away = [
            member(0, Control::Human, Link::Away),
            member(1, Control::Human, Link::Online),
            member(2, Control::Human, Link::Online),
        ];
        v.roster = &one_away;
        assert_eq!(read(&v), running("You'll play in the next one"));
    }

    #[test]
    fn a_waiting_player_who_becomes_host_reads_what_start_does() {
        let roster = [member(2, Control::Human, Link::Online)];
        let mut v = view(&roster, SEEKING, None, Vec::new());
        v.you = PlayerId(2);
        assert!(!bench(&v).note.contains("Start"), "a guest has no Start");

        v.host = Some(v.you);
        assert_eq!(
            bench(&v).note,
            "A round is running. Start ends it for everyone and begins a new one with these settings."
        );
        v.phase = Phase::Results { until: Tick(9) };
        assert_eq!(
            bench(&v).note,
            "The round is over. The next one starts in 3 s. Press Start to begin now with these settings."
        );
    }

    #[test]
    fn a_frozen_player_keeps_its_own_camera_and_reads_why() {
        let roster = [];
        let me = avatar(1, Role::Hider, Status::Frozen);
        let v = view(&roster, SEEKING, Some(me), Vec::new());
        assert_eq!(Camera::Spectate(PlayerId(2)).resolve(&v), Camera::Follow);
        assert_eq!(
            hud(&v, Camera::Follow).role.as_deref(),
            Some("Frozen under the tree")
        );
    }

    #[test]
    fn each_bot_skill_has_its_own_name() {
        let names: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_name).collect();
        assert_eq!(names.len(), Difficulty::ALL.len());
    }

    #[test]
    fn every_part_choice_reads_back_as_the_part_it_names() {
        let choices = part_choices();
        assert_eq!(choices.len(), 2 + game::Costume::WARDROBE.len());
        let parts: Vec<_> = choices.iter().map(|(k, _)| part_of(k)).collect();
        assert_eq!(parts[0], None);
        assert_eq!(parts[1], Some(game::Part::Santa));
        for ((k, _), p) in choices.iter().zip(&parts) {
            assert_eq!(&part_key(*p), k);
        }
        assert_eq!(choices[2].1, "Gingerbread man");
        assert!(choices.iter().any(|(_, l)| l == "Angel"));
        assert_eq!(part_of("hider-99"), None);
        assert_eq!(part_of("junk"), None);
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
        v.config.map = MapChoice::Streets(game::Landmark::UnionSquare);
        v.seconds_left = 2.5;
        assert_eq!(countdown(&v).as_deref(), Some("Off to Union Square in 3…"));
        assert_eq!(Screen::of(Some(&v)), Screen::Lobby);
        let lobby = view(&roster, Phase::Lobby, None, Vec::new());
        assert_eq!(countdown(&lobby), None);
        assert_eq!(countdown(&view(&roster, SEEKING, None, Vec::new())), None);
    }

    #[test]
    fn the_toasts_name_who_froze_and_who_thawed() {
        assert_eq!(caught("Ann"), "Ann is frozen under the tree");
        assert_eq!(thawed("Ann", "Bo"), "Bo thawed Ann!");
        assert_eq!(thawed_out("Ann"), "Ann thawed out!");
    }

    fn scored(id: u32, role: Role, costume: game::Costume, score: Score) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body::default(),
            role,
            status: Status::Active,
            costume,
            score,
        }
    }

    #[test]
    fn the_standings_rank_by_points_name_you_and_share_a_tied_rank() {
        let roster = [
            Member {
                name: "Ada".into(),
                ..member(1, Control::Human, Link::Online)
            },
            member(2, Control::Bot, Link::Online),
            member(3, Control::Bot, Link::Online),
        ];
        let tally = |catches, gifts, rescues| Score {
            catches,
            gifts,
            rescues,
        };
        let all = [
            scored(1, Role::Hider, game::Costume::Snowman, tally(0, 1, 0)),
            scored(2, Role::Seeker, game::Costume::Elf, tally(3, 0, 0)),
            scored(3, Role::Hider, game::Costume::Angel, tally(0, 0, 3)),
        ];
        let v = ViewState {
            standings: game::standings(&all),
            ..view(&roster, Phase::Results { until: Tick(9) }, None, Vec::new())
        };
        let rows = standings(&v);
        let brief: Vec<_> = rows
            .iter()
            .map(|r| (r.rank, r.name.as_str(), r.part, r.points))
            .collect();
        assert_eq!(
            brief,
            [
                (1, "p2", "Santa", 6),
                (1, "p3", "Angel", 6),
                (3, "Ada (you)", "Snowman", 3),
            ]
        );
        assert!(rows[2].you && !rows[0].you);
        assert_eq!((rows[1].catches, rows[1].gifts, rows[1].rescues), (0, 0, 3));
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
            (
                h.role.as_deref(),
                h.seeker,
                h.phase,
                h.seconds,
                h.hiders_left,
                h.blind
            ),
            (Some("Santa"), true, Some("Hide!"), 3, None, true)
        );
        let h = hud(
            &view(&roster, SEEKING, None, Vec::new()),
            Camera::Spectate(PlayerId(2)),
        );
        assert_eq!(h.role.as_deref(), Some("Spectating"));
        assert_eq!(h.phase, None, "Santa's seeking goes unsaid");
        assert!(!h.seeker);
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
        assert_eq!(
            (h.role, h.wings, h.seeker),
            (None, true, false),
            "the costume goes unsaid"
        );
        me.costume = game::Costume::Snowman;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert_eq!((h.role, h.wings), (None, false));
        me.role = Role::Seeker;
        me.costume = game::Costume::Angel;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert!(!h.wings, "Santa flies his sleigh, not wings");
    }

    #[test]
    fn the_guide_gives_each_side_its_goals_with_their_points_and_its_keys() {
        let santa = part_guide(game::Part::Santa);
        let scores = |g: &Guide| g.goals.iter().map(|g| g.points).collect::<Vec<_>>();
        assert_eq!(scores(&santa), [Some(2), None]);
        assert!(santa.keys.contains(&("Dive", "S or ↓")));
        for costume in game::Costume::WARDROBE {
            let g = part_guide(game::Part::Hider(costume));
            assert_eq!(g.title, character(costume));
            assert_eq!(scores(&g), [Some(3), Some(2)]);
            let angel = costume == game::Costume::Angel;
            assert_eq!(g.keys.contains(&("Dive", "C or Shift")), angel);
            assert_eq!(g.keys.contains(&("Jump", "Space")), !angel);
            assert_eq!(g.touch.contains("top half to rise"), angel);
            assert_eq!(g.touch.contains("Tap anywhere to jump"), !angel);
        }
    }

    #[test]
    fn the_guide_shows_only_the_card_for_the_part_you_asked_for() {
        let title = |plays| guide(plays).title;
        assert_eq!(title(Some(game::Part::Santa)), "Santa 🎅");
        assert_eq!(
            title(Some(game::Part::Hider(game::Costume::Elf))),
            character(game::Costume::Elf)
        );
    }

    #[test]
    fn a_part_left_to_the_draw_still_gets_the_keys() {
        let g = guide(None);
        let keys: Vec<_> = g.keys.iter().map(|(_, k)| *k).collect();
        assert_eq!(keys, ["W S  or  ↑ ↓", "A D  or  ← →", "Space"]);
    }

    #[test]
    fn the_free_count_names_the_characters() {
        assert_eq!(free_label(0), "0 characters free");
        assert_eq!(free_label(1), "1 character free");
        assert_eq!(free_label(4), "4 characters free");
    }

    #[test]
    fn in_the_round_you_see_only_your_own_sides_card() {
        let roster = [];
        let card = |role| {
            let me = avatar(1, role, Status::Active);
            hud(
                &view(&roster, SEEKING, Some(me), Vec::new()),
                Camera::Follow,
            )
            .guide
            .map(|g| g.title)
        };
        assert_eq!(card(Role::Seeker), Some("Santa 🎅"));
        assert_eq!(
            card(Role::Hider),
            Some(character(avatar(1, Role::Hider, Status::Active).costume))
        );
        let watching = hud(&view(&roster, SEEKING, None, Vec::new()), Camera::Follow);
        assert_eq!(watching.guide, None);
        assert!(!watching.goals_up);
    }

    #[test]
    fn the_goals_stay_up_for_your_first_seconds_of_play() {
        let roster = [];
        let config = LobbyConfig {
            hide_secs: 30,
            ..LobbyConfig::default()
        };
        let (hide, seek) = (f32::from(config.hide_secs), f32::from(config.seek_secs));
        let at = |role, phase, seconds_left| {
            let me = avatar(1, role, Status::Active);
            goals_up(&ViewState {
                seconds_left,
                config,
                ..view(&roster, phase, Some(me), Vec::new())
            })
        };
        let hiding = Phase::Hiding { until: Tick(9) };
        assert!(at(Role::Hider, hiding, hide), "the hide begins");
        assert!(at(Role::Hider, hiding, hide - GOALS_SECS + 0.1));
        assert!(!at(Role::Hider, hiding, hide - GOALS_SECS), "folded away");
        assert!(!at(Role::Hider, SEEKING, seek));
        assert!(
            at(Role::Seeker, hiding, 1.0),
            "up all the while eyes are shut"
        );
        assert!(at(Role::Seeker, SEEKING, seek), "the seek begins");
        assert!(at(Role::Seeker, SEEKING, seek - GOALS_SECS + 0.1));
        assert!(!at(Role::Seeker, SEEKING, seek - GOALS_SECS), "folded away");
        assert!(!at(Role::Seeker, Phase::Lobby, 0.0));
    }

    #[test]
    fn the_hint_shows_only_the_rounds_first_seconds() {
        let roster = [];
        let me = avatar(1, Role::Hider, Status::Active);
        let config = LobbyConfig {
            hide_secs: 30,
            ..LobbyConfig::default()
        };
        let at = |phase, seconds_left| {
            let v = ViewState {
                seconds_left,
                config,
                ..view(&roster, phase, Some(me), Vec::new())
            };
            hint(&v)
        };
        let (hide, seek) = (f32::from(config.hide_secs), f32::from(config.seek_secs));
        let hiding = Phase::Hiding { until: Tick(9) };
        assert!(at(hiding, hide), "the round begins");
        assert!(at(hiding, hide - HINT_SECS + 0.1));
        assert!(!at(hiding, hide - HINT_SECS), "hint gone");
        assert!(!at(SEEKING, seek));
        let results = view(
            &roster,
            Phase::Results { until: Tick(9) },
            Some(me),
            Vec::new(),
        );
        assert!(!hint(&results));
        let lobby = view(&roster, Phase::Lobby, Some(me), Vec::new());
        assert!(!hud(&lobby, Camera::Follow).hint);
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
    fn map_arrows_visit_every_map_and_wrap() {
        let mut m = MapChoice::ALL[0];
        let mut seen = std::collections::BTreeSet::new();
        for _ in MapChoice::ALL {
            seen.insert(map_key(m));
            let next = map_stepped(m, true);
            assert_eq!(map_stepped(next, false), m);
            m = next;
        }
        assert_eq!(seen.len(), MapChoice::ALL.len());
        assert_eq!(m, MapChoice::ALL[0]);
    }

    #[test]
    fn the_player_count_reads_joined_out_of_seats() {
        assert_eq!(players_label(2, 4), "Players (2/4)");
    }

    #[test]
    fn every_map_has_its_own_key_and_street_maps_credit_openstreetmap() {
        let keys: std::collections::BTreeSet<_> = MapChoice::ALL.into_iter().map(map_key).collect();
        assert_eq!(keys.len(), MapChoice::ALL.len());
        for map in MapChoice::ALL {
            let credited = map_credit(map).is_some_and(|c| c.contains("OpenStreetMap"));
            assert_eq!(credited, map != MapChoice::Room, "{map:?}");
        }
        let street = MapChoice::Streets(game::Landmark::UnionSquare);
        assert_eq!(delivered("Ann"), "Ann delivered a gift");
        assert!(!freed("Ann", street).contains("Gingerbread"));
    }
}
