//! What the chrome shows, as plain values derived from a `ViewState`: the
//! screen, the camera mode, the HUD, and the lobby rules.

use game::rules::{BALANCE_STEP, MAX_BALANCE, MAX_BOTS, MAX_HUMANS};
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
            Some(Phase::Lobby) => Screen::Lobby,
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
}

pub fn hud(view: &ViewState<'_>, camera: Camera) -> Hud {
    let role = match view.me {
        Some(m) if m.status == Status::Frozen => "Frozen under the tree · a friend can thaw you",
        Some(m) if m.role == Role::Seeker => "Santa",
        Some(_) => "Hider",
        None => "Spectating",
    };
    let phase = match view.phase {
        Phase::Lobby => "Lobby",
        Phase::Hiding { .. } => "Hide!",
        Phase::Seeking { .. } => "Santa's coming",
        Phase::Results { .. } => "Results",
    };
    let watching = match camera {
        Camera::Spectate(id) => Some(name_of(view.roster, id)),
        Camera::Follow => None,
    };
    Hud {
        role: role.into(),
        phase,
        seconds: view.seconds_left.ceil() as u32,
        hiders_left: (!view.blind()).then_some(view.hiders_left),
        blind: view.blind(),
        watching,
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
        Difficulty::Extreme => "Extreme",
    }
}

/// How bots play at `skill`, for the lobby.
pub fn skill_note(skill: Difficulty) -> &'static str {
    match skill {
        Difficulty::Easy => "Bots see less and react late.",
        Difficulty::Medium => "Bots search at random and forget whoever slips out of sight.",
        Difficulty::Hard => {
            "Bots chase where you were headed, search where you'd hide, and hide out of sight."
        }
        Difficulty::Extreme => "Hard, and bots on a side share what each of them saw.",
    }
}

/// The toast when `name` is caught.
pub fn caught(name: &str) -> String {
    format!("{name} is frozen under the tree")
}

/// The toast when `by` thaws `name`.
pub fn thawed(name: &str, by: &str) -> String {
    format!("{by} thawed {name}!")
}

pub fn refusal(why: Refusal) -> String {
    match why {
        Refusal::NotHost => "Only the host can change the game.".into(),
        Refusal::NotInLobby => "A round is already running.".into(),
        Refusal::BadConfig => "Those settings are out of range.".into(),
        Refusal::HumansMissing { have, want } => {
            format!("Waiting for players: {have} of {want} humans are here.")
        }
        Refusal::NotInRound => "You are not in a round.".into(),
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Count {
    Humans,
    Bots,
    Santas,
}

/// `config` with one more or one fewer of `count`, or `None` when the
/// rules forbid it: 1 to `MAX_HUMANS` humans, 0 to `MAX_BOTS` bots, at
/// least 2 players in all, and from 1 Santa to one fewer than the players.
/// Fewer players take Santas with them, so someone still hides.
pub fn stepped(config: LobbyConfig, count: Count, up: bool) -> Option<LobbyConfig> {
    let (value, max) = match count {
        Count::Humans => (config.humans, MAX_HUMANS),
        Count::Bots => (config.bots, MAX_BOTS),
        Count::Santas => (config.santas, u8::MAX),
    };
    let value = if up {
        value.checked_add(1).filter(|v| *v <= max)?
    } else {
        value.checked_sub(1)?
    };
    let next = match count {
        Count::Humans => LobbyConfig {
            humans: value,
            ..config
        },
        Count::Bots => LobbyConfig {
            bots: value,
            ..config
        },
        Count::Santas => LobbyConfig {
            santas: value,
            ..config
        },
    };
    let players = next.humans + next.bots;
    let next = match count {
        Count::Santas => next,
        Count::Humans | Count::Bots => LobbyConfig {
            santas: next.santas.min(players.saturating_sub(1)),
            ..next
        },
    };
    (next.humans >= 1 && players >= 2 && (1..players).contains(&next.santas)).then_some(next)
}

/// `config` with the balance slider at `value`, snapped to its steps and
/// clamped to its range.
pub fn balanced(config: LobbyConfig, value: f64) -> LobbyConfig {
    let step = f64::from(BALANCE_STEP);
    let max = f64::from(MAX_BALANCE);
    let snapped = ((value / step).round() * step).clamp(-max, max);
    LobbyConfig {
        balance: snapped as i8,
        ..config
    }
}

/// Which side the balance favours, and by how much of its full swing.
pub fn balance_label(balance: i8) -> String {
    match balance {
        0 => "Even".into(),
        b if b > 0 => format!("Santa +{b}%"),
        b => format!("Hiders +{}%", b.unsigned_abs()),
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

/// Why Start would be refused, judged from what this client knows.
pub fn start_blocked(config: LobbyConfig, roster: &[Member]) -> Option<Refusal> {
    let have = humans_here(roster);
    if have < config.humans {
        Some(Refusal::HumansMissing {
            have,
            want: config.humans,
        })
    } else {
        None
    }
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
        }
    }

    const SEEKING: Phase = Phase::Seeking { until: Tick(100) };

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
    fn each_bot_skill_has_its_own_name_and_note() {
        let names: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_name).collect();
        let notes: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_note).collect();
        assert_eq!(names.len(), Difficulty::ALL.len());
        assert_eq!(notes.len(), Difficulty::ALL.len());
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
    }

    #[test]
    fn steppers_keep_one_human_and_two_players() {
        let c = |humans, bots| LobbyConfig {
            humans,
            bots,
            ..LobbyConfig::default()
        };
        assert_eq!(stepped(c(1, 1), Count::Humans, false), None);
        assert_eq!(stepped(c(1, 1), Count::Bots, false), None);
        assert_eq!(stepped(c(2, 0), Count::Humans, false), None);
        assert_eq!(stepped(c(2, 1), Count::Humans, false), Some(c(1, 1)));
        assert_eq!(stepped(c(1, 1), Count::Bots, true), Some(c(1, 2)));
        assert_eq!(stepped(c(MAX_HUMANS, 0), Count::Humans, true), None);
        assert_eq!(stepped(c(1, MAX_BOTS), Count::Bots, true), None);
        assert_eq!(stepped(c(2, 0), Count::Bots, false), None);
    }

    #[test]
    fn the_santas_stepper_runs_from_one_to_one_fewer_than_the_players() {
        let c = |humans, bots, santas| LobbyConfig {
            humans,
            bots,
            santas,
            ..LobbyConfig::default()
        };
        assert_eq!(stepped(c(1, 3, 1), Count::Santas, false), None);
        assert_eq!(stepped(c(1, 3, 1), Count::Santas, true), Some(c(1, 3, 2)));
        assert_eq!(stepped(c(1, 3, 2), Count::Santas, true), Some(c(1, 3, 3)));
        assert_eq!(stepped(c(1, 3, 3), Count::Santas, true), None);
        assert_eq!(stepped(c(1, 3, 3), Count::Santas, false), Some(c(1, 3, 2)));
    }

    #[test]
    fn fewer_players_take_santas_with_them_so_someone_still_hides() {
        let c = |humans, bots, santas| LobbyConfig {
            humans,
            bots,
            santas,
            ..LobbyConfig::default()
        };
        assert_eq!(stepped(c(1, 3, 3), Count::Bots, false), Some(c(1, 2, 2)));
        assert_eq!(stepped(c(3, 1, 3), Count::Humans, false), Some(c(2, 1, 2)));
        assert_eq!(stepped(c(2, 3, 2), Count::Bots, false), Some(c(2, 2, 2)));
        assert_eq!(stepped(c(1, 3, 3), Count::Bots, true), Some(c(1, 4, 3)));
        assert_eq!(stepped(c(1, 1, 1), Count::Bots, false), None);
    }

    #[test]
    fn the_balance_slider_snaps_to_fives_and_names_the_favoured_side() {
        let c = LobbyConfig::default();
        assert_eq!(balanced(c, 32.0).balance, 30);
        assert_eq!(balanced(c, -33.0).balance, -35);
        assert_eq!(balanced(c, 400.0).balance, 100);
        assert_eq!(balanced(c, -1e9).balance, -100);
        assert_eq!(balanced(c, f64::NAN).balance, 0, "a junk value is even");
        assert_eq!(balance_label(0), "Even");
        assert_eq!(balance_label(30), "Santa +30%");
        assert_eq!(balance_label(-100), "Hiders +100%");
    }

    #[test]
    fn start_waits_for_every_human_seat() {
        let roster = [
            member(1, Control::Human, Link::Online),
            member(2, Control::Human, Link::Away),
            member(3, Control::Bot, Link::Online),
        ];
        let config = LobbyConfig {
            humans: 2,
            bots: 2,
            ..LobbyConfig::default()
        };
        assert_eq!(
            start_blocked(config, &roster),
            Some(Refusal::HumansMissing { have: 1, want: 2 })
        );
        let one = LobbyConfig {
            humans: 1,
            ..config
        };
        assert_eq!(start_blocked(one, &roster), None);
        assert!(refusal(Refusal::HumansMissing { have: 1, want: 2 }).contains("1 of 2"));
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
