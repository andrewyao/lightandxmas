//! What the chrome shows, as plain values derived from a `ViewState`: the
//! screen, the camera mode, the HUD, and the lobby rules.

use game::rules::{
    MAX_EASE, MAX_PLAYERS, MIN_PLAYERS, fastest_share, players_per_santa, santas,
};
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
    /// You are Santa.
    pub seeker: bool,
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
    /// What each side is out to do, all round.
    pub brief: Option<Brief>,
    /// The keyboard hint shows, early in the round.
    pub hint: bool,
}

/// How long into the round the keyboard hint stays up.
pub const HINT_SECS: f32 = 10.0;

/// The goals card: your part, and what Santa and the runners each do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brief {
    pub title: String,
    pub lines: Vec<String>,
}

/// The goals card through the hide and the seek: your part first, then
/// the other side's. `None` with no avatar or between rounds.
pub fn brief(view: &ViewState<'_>) -> Option<Brief> {
    let playing = matches!(view.phase, Phase::Hiding { .. } | Phase::Seeking { .. });
    let me = view.me.filter(|_| playing)?;
    let santa = format!("🎅 Santa: fly into runners to freeze them · +{CATCH_POINTS} a catch");
    let gifts = format!(
        "🎁 Carry glowing gifts to {} · +{GIFT_POINTS} each",
        house(view.config.map)
    );
    let rescue = format!("❄ Rescue friends frozen on the tree · +{RESCUE_POINTS} each");
    Some(match me.role {
        Role::Seeker => Brief {
            title: "You are Santa 🎅".into(),
            lines: vec![
                format!("Freeze every runner: fly into them · +{CATCH_POINTS} a catch"),
                "🏃 Runners carry gifts home and rescue frozen friends".into(),
            ],
        },
        Role::Hider => {
            let (name, talent) = character(me.costume);
            Brief {
                title: format!("You are the {name} · a runner ({talent})"),
                lines: vec![gifts, rescue, "🏃 Keep away from Santa!".into(), santa],
            }
        }
    })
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
        Some(m) => character(m.costume).0.to_owned(),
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
        brief: brief(view),
        hint: hint(view),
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
                    Role::Hider => character(a.costume).0,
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
    let share = (fastest_share(config.difficulty) * 100.0).round();
    format!(
        "{bots} · {n} Santa{s}, 1 per {} players · runners up to {share}% of Santa's speed",
        players_per_santa(config.difficulty)
    )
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

/// What a map is, in one line, with the credit street maps owe.
pub fn map_note(map: MapChoice) -> String {
    match map {
        MapChoice::Room => "A toy-sized living room on Christmas Eve".to_owned(),
        MapChoice::Streets(l) => format!(
            "The real streets round {}, the tree in the middle · map data © OpenStreetMap contributors",
            l.name()
        ),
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

/// The toast when `by` brings a gift to a house on `map`.
pub fn delivered(by: &str, map: MapChoice) -> String {
    format!(
        "{by} brought a gift to {}! A friend comes out soon…",
        house(map)
    )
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

/// Every choice for the host's part next round, as `(key, label)`.
pub fn part_choices() -> Vec<(String, String)> {
    let mut all = vec![
        (part_key(None), "Drawn at random".to_string()),
        (part_key(Some(game::Part::Santa)), "Santa".to_string()),
    ];
    all.extend(game::Costume::WARDROBE.map(|c| {
        let (name, talent) = character(c);
        (
            part_key(Some(game::Part::Hider(c))),
            format!("{name} ({talent})"),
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
    use game::{AvatarState, AvatarView, Body, Score, Seat, Tick, Vec2};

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
            "Bots play gently · 3 Santas, 1 per 3 players · runners up to 95% of Santa's speed"
        );
        assert_eq!(
            skill_note(c(4, Difficulty::Medium)),
            "Bots play smart · 1 Santa, 1 per 4 players · runners up to 85% of Santa's speed"
        );
        assert_eq!(
            skill_note(c(10, Difficulty::Hard)),
            "Bots play their best · 2 Santas, 1 per 5 players · runners up to 75% of Santa's speed"
        );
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
        assert_eq!(choices[2].1, "Gingerbread man (steady on your feet)");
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
            scored(2, Role::Seeker, game::Costume::Elf, tally(2, 0, 0)),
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
                h.role.as_str(),
                h.seeker,
                h.phase,
                h.seconds,
                h.hiders_left,
                h.blind
            ),
            ("Santa", true, "Hide!", 3, None, true)
        );
        let h = hud(
            &view(&roster, SEEKING, None, Vec::new()),
            Camera::Spectate(PlayerId(2)),
        );
        assert_eq!(h.role, "Spectating");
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
            (h.role.as_str(), h.wings, h.seeker),
            ("Angel", true, false)
        );
        me.costume = game::Costume::Snowman;
        let h = hud(
            &view(&roster, SEEKING, Some(me), Vec::new()),
            Camera::Follow,
        );
        assert_eq!(
            (h.role.as_str(), h.wings),
            ("Snowman", false)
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
    fn the_brief_tells_santa_to_catch_and_a_runner_to_fetch_and_rescue() {
        let roster = [];
        let hiding = Phase::Hiding { until: Tick(9) };
        let santa = avatar(1, Role::Seeker, Status::Active);
        let b = brief(&view(&roster, hiding, Some(santa), Vec::new())).expect("a brief");
        assert_eq!(b.title, "You are Santa 🎅");
        assert_eq!(
            b.lines,
            [
                "Freeze every runner: fly into them · +3 a catch",
                "🏃 Runners carry gifts home and rescue frozen friends",
            ]
        );

        let mut me = avatar(1, Role::Hider, Status::Active);
        me.costume = game::Costume::Snowman;
        let b = brief(&view(&roster, hiding, Some(me), Vec::new())).expect("a brief");
        assert_eq!(b.title, "You are the Snowman · a runner (runs fast, jumps low)");
        assert_eq!(
            b.lines,
            [
                "🎁 Carry glowing gifts to a Gingerbread House · +3 each",
                "❄ Rescue friends frozen on the tree · +2 each",
                "🏃 Keep away from Santa!",
                "🎅 Santa: fly into runners to freeze them · +3 a catch",
            ]
        );
        assert_eq!(brief(&view(&roster, hiding, None, Vec::new())), None);
    }

    #[test]
    fn the_goals_stay_up_all_round_and_the_hint_only_its_first_seconds() {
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
            (brief(&v).is_some(), hint(&v))
        };
        let (hide, seek) = (f32::from(config.hide_secs), f32::from(config.seek_secs));
        let hiding = Phase::Hiding { until: Tick(9) };
        assert_eq!(at(hiding, hide), (true, true), "the round begins");
        assert_eq!(at(hiding, hide - HINT_SECS + 0.1), (true, true));
        assert_eq!(at(hiding, hide - HINT_SECS), (true, false), "hint gone");
        assert_eq!(at(SEEKING, seek), (true, false));
        assert_eq!(at(SEEKING, 1.0), (true, false), "goals late in the seek");
        let results = view(
            &roster,
            Phase::Results { until: Tick(9) },
            Some(me),
            Vec::new(),
        );
        assert_eq!(brief(&results), None);
        let lobby = view(&roster, Phase::Lobby, Some(me), Vec::new());
        assert_eq!(hud(&lobby, Camera::Follow).brief, None);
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

    #[test]
    fn every_map_has_its_own_key_and_street_maps_credit_openstreetmap() {
        let keys: std::collections::BTreeSet<_> = MapChoice::ALL.into_iter().map(map_key).collect();
        assert_eq!(keys.len(), MapChoice::ALL.len());
        for map in MapChoice::ALL {
            let credited = map_note(map).contains("© OpenStreetMap contributors");
            assert_eq!(credited, map != MapChoice::Room, "{map:?}");
        }
        let street = MapChoice::Streets(game::Landmark::UnionSquare);
        assert!(delivered("Ann", MapChoice::Room).contains("Gingerbread House"));
        assert!(!delivered("Ann", street).contains("Gingerbread"));
        assert!(!freed("Ann", street).contains("Gingerbread"));
    }
}
