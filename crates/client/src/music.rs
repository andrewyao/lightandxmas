//! Background music whose mood follows the game: Christmas carols, a bar at
//! a time, each mood with its own carols and arrangement, each note a few
//! `sound::Tone`s for the shell to play.

use game::{Phase, ViewState};

use crate::carols::{self, Arrangement, DECK_THE_HALLS, JINGLE_CHORUS, JINGLE_VERSE, SILENT_NIGHT};
use crate::minimap::threatens;
pub use lightaudio::music::{BEATS_PER_BAR, Conductor, Due, Note, Voice, tones};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mood {
    Lobby,
    Hiding,
    Seeking,
    Tense,
    Results,
}

/// The seek turns tense with this many seconds left.
pub const TENSE_SECS: f32 = 20.0;
/// A seeker this close to a hider turns its music tense.
pub const RIVAL_NEAR: f32 = 10.0;

impl Mood {
    /// The mood for `view`.
    pub fn of(view: &ViewState<'_>) -> Mood {
        match view.phase {
            Phase::Lobby | Phase::Starting { .. } => Mood::Lobby,
            Phase::Results { .. } => Mood::Results,
            Phase::Hiding { .. } => Mood::Hiding,
            Phase::Seeking { .. } => {
                // Only while you play: a spectator's `at` is the one watched.
                let rival_near = view.me.is_some_and(|me| {
                    view.others
                        .iter()
                        .any(|o| threatens(&me, o) && o.body.pos.distance(me.body.pos) < RIVAL_NEAR)
                });
                if view.seconds_left <= TENSE_SECS || rival_near {
                    Mood::Tense
                } else {
                    Mood::Seeking
                }
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mood::Lobby => "lobby",
            Mood::Hiding => "hiding",
            Mood::Seeking => "seeking",
            Mood::Tense => "tense",
            Mood::Results => "results",
        }
    }

    fn arrangement(self) -> &'static Arrangement {
        match self {
            Mood::Lobby => &LOBBY,
            Mood::Hiding => &HIDING,
            Mood::Seeking => &SEEKING,
            Mood::Tense => &TENSE,
            Mood::Results => &RESULTS,
        }
    }

    pub fn bpm(self) -> f32 {
        self.arrangement().bpm
    }

    /// The recording this mood plays, and how fast: the chase turns tense
    /// by playing its own carol quicker, so it carries on from where it was.
    pub fn track(self) -> (Track, f64) {
        match self {
            Mood::Lobby => (Track::Lobby, 1.0),
            Mood::Hiding => (Track::Hiding, 1.0),
            Mood::Seeking => (Track::Seeking, 1.0),
            Mood::Tense => (Track::Seeking, TENSE_RATE),
            Mood::Results => (Track::Results, 1.0),
        }
    }
}

/// How much faster the chase's carol plays when it turns tense.
pub const TENSE_RATE: f64 = 1.15;
const _: () = assert!(TENSE_RATE > 1.05, "fast enough to hear");

/// A recorded carol, looped while its moods last.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Track {
    /// Jingle Bells, bouncy.
    Lobby,
    /// Jingle Bells, slow and hushed.
    Hiding,
    /// We Wish You a Merry Christmas, building as it goes.
    Seeking,
    /// Silent Night on the piano.
    Results,
}

impl Track {
    pub const ALL: [Track; 4] = [Track::Lobby, Track::Hiding, Track::Seeking, Track::Results];

    /// Where the page streams it from.
    pub fn url(self) -> &'static str {
        match self {
            Track::Lobby => art::MUSIC.lobby,
            Track::Hiding => art::MUSIC.hiding,
            Track::Seeking => art::MUSIC.seeking,
            Track::Results => art::MUSIC.results,
        }
    }
}

/// Whose recordings the music is, as the corner credits them.
pub const CREDIT: &str = "Music: Kevin MacLeod (incompetech.com), CC BY 3.0";
/// The licence the credit names.
pub const LICENCE_URL: &str = "https://creativecommons.org/licenses/by/3.0/";

/// Waiting for a round: Deck the Halls, unhurried.
const LOBBY: Arrangement = Arrangement {
    bpm: 108.0,
    carols: &[&DECK_THE_HALLS],
    minor: false,
    bells: false,
    sparse: false,
};
/// Scurrying off to hide: the verse of Jingle Bells, softly.
const HIDING: Arrangement = Arrangement {
    bpm: 104.0,
    carols: &[&JINGLE_VERSE],
    minor: false,
    bells: false,
    sparse: true,
};
/// Santa's out: Jingle Bells with sleigh bells, chorus then verse.
const SEEKING: Arrangement = Arrangement {
    bpm: 120.0,
    carols: &[&JINGLE_CHORUS, &JINGLE_VERSE],
    minor: false,
    bells: true,
    sparse: false,
};
/// Santa's close, or time is short: the chorus in a minor key, fast.
const TENSE: Arrangement = Arrangement {
    bpm: 152.0,
    carols: &[&JINGLE_CHORUS],
    minor: true,
    bells: true,
    sparse: false,
};
/// The round is over: Silent Night, a beat to each dotted quarter.
const RESULTS: Arrangement = Arrangement {
    bpm: 54.0,
    carols: &[&SILENT_NIGHT],
    minor: false,
    bells: false,
    sparse: false,
};

/// Bar `index` of `mood`'s carols, counted from the first bar of the mood.
pub fn bar(mood: Mood, index: u32) -> Vec<Note> {
    carols::bar(mood.arrangement(), index)
}

#[cfg(test)]
mod tests {
    use game::{Role, Tick};

    use super::*;
    use crate::sound::tests::{SEEKING as SEEK, avatar, view};

    const ALL: [Mood; 5] = [
        Mood::Lobby,
        Mood::Hiding,
        Mood::Seeking,
        Mood::Tense,
        Mood::Results,
    ];

    #[test]
    fn a_bar_is_the_same_every_time_it_is_asked_for() {
        for mood in ALL {
            for i in 0..16 {
                assert_eq!(bar(mood, i), bar(mood, i));
            }
        }
        let melody = |i| {
            bar(Mood::Seeking, i)
                .into_iter()
                .filter(|n| n.voice == Voice::Pluck)
                .collect::<Vec<_>>()
        };
        assert!(
            (0..8).any(|i| melody(i) != melody(i + 1)),
            "the melody moves"
        );
    }

    #[test]
    fn every_note_starts_in_its_bar_in_a_playable_range() {
        for mood in ALL {
            for i in 0..64 {
                for n in bar(mood, i) {
                    assert!((0.0..BEATS_PER_BAR).contains(&n.at_beat));
                    assert!(n.at_beat + n.beats <= BEATS_PER_BAR + 1e-4);
                    assert!(n.voice == Voice::Tick || (28..=96).contains(&n.midi));
                    assert!(n.gain > 0.0 && n.gain <= 0.1, "quiet under the effects");
                }
            }
        }
    }

    fn per_bar(mood: Mood, voice: Voice) -> f32 {
        let n: usize = (0..64)
            .map(|i| bar(mood, i).iter().filter(|n| n.voice == voice).count())
            .sum();
        n as f32 / 64.0
    }

    #[test]
    fn sleigh_bells_ring_only_while_santa_is_out_and_tension_is_faster() {
        assert!(Mood::Tense.bpm() > Mood::Seeking.bpm());
        assert!(Mood::Seeking.bpm() > Mood::Lobby.bpm());
        assert!(Mood::Results.bpm() < Mood::Lobby.bpm());
        for out in [Mood::Seeking, Mood::Tense] {
            assert_eq!(per_bar(out, Voice::Tick), 8.0);
        }
        for calm in [Mood::Lobby, Mood::Hiding, Mood::Results] {
            assert_eq!(per_bar(calm, Voice::Tick), 0.0);
        }
        assert_eq!(per_bar(Mood::Hiding, Voice::Bass), 0.0, "the hide is soft");
    }

    #[test]
    fn the_seek_plays_jingle_bells_from_its_first_bar() {
        let tune: Vec<u8> = bar(Mood::Seeking, 0)
            .iter()
            .filter(|n| n.voice == Voice::Pluck && n.midi < 80)
            .map(|n| n.midi)
            .collect();
        assert_eq!(tune, [71, 71, 71], "jin-gle bells");
        let minor: Vec<u8> = bar(Mood::Tense, 0)
            .iter()
            .filter(|n| n.voice == Voice::Pluck && n.midi < 80)
            .map(|n| n.midi)
            .collect();
        assert_eq!(minor, [70, 70, 70], "and darker when Santa is near");
    }

    #[test]
    fn the_mood_follows_the_phase_the_clock_and_rivals() {
        let me = avatar(1, Role::Hider, 0.0);
        let far = vec![avatar(2, Role::Seeker, 30.0)];
        let mood = |v: &ViewState<'_>| Mood::of(v);
        assert_eq!(mood(&view(Phase::Lobby, None, Vec::new())), Mood::Lobby);
        let hiding = Phase::Hiding { until: Tick(9) };
        assert_eq!(mood(&view(hiding, Some(me), far.clone())), Mood::Hiding);
        let calm = view(SEEK, Some(me), far.clone());
        assert_eq!(mood(&calm), Mood::Seeking);
        let mut late = view(SEEK, Some(me), far);
        late.seconds_left = 10.0;
        assert_eq!(mood(&late), Mood::Tense);
        let close = view(SEEK, Some(me), vec![avatar(2, Role::Seeker, 4.0)]);
        assert_eq!(mood(&close), Mood::Tense);
        let ally = avatar(3, Role::Hider, 4.0);
        let calm_ally = view(SEEK, Some(me), vec![ally]);
        assert_eq!(mood(&calm_ally), Mood::Seeking, "a teammate is no threat");
        let seeker = avatar(1, Role::Seeker, 0.0);
        let near_hider = view(SEEK, Some(seeker), vec![ally]);
        assert_eq!(mood(&near_hider), Mood::Seeking, "a hider is no threat");
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
        };
        assert_eq!(mood(&view(results, Some(me), Vec::new())), Mood::Results);
    }

    #[test]
    fn a_pad_rings_into_the_next_bar() {
        let beat_s = 60.0 / Mood::Seeking.bpm();
        let pad = bar(Mood::Seeking, 0)
            .into_iter()
            .find(|n| n.voice == Voice::Pad)
            .map(|n| tones(&n, beat_s));
        let bar_s = BEATS_PER_BAR * beat_s;
        assert!(pad.is_some_and(|t| t.iter().all(|t| t.at_s + t.dur_s > bar_s)));
    }

    /// Every mood plays a recording; the tense chase keeps the chase's carol,
    /// only quicker, and each recording is a versioned mp3 the page ships.
    #[test]
    fn every_mood_plays_a_shipped_recording_and_tension_speeds_the_chase() {
        let moods = [
            Mood::Lobby,
            Mood::Hiding,
            Mood::Seeking,
            Mood::Tense,
            Mood::Results,
        ];
        for m in moods {
            let (track, rate) = m.track();
            assert!(Track::ALL.contains(&track), "{m:?}");
            assert!(rate >= 1.0, "{m:?} at {rate}");
        }
        assert_eq!(Mood::Tense.track(), (Track::Seeking, TENSE_RATE));
        let heard: std::collections::BTreeSet<Track> = moods.iter().map(|m| m.track().0).collect();
        assert_eq!(heard.len(), Track::ALL.len(), "no recording goes unplayed");
        for t in Track::ALL {
            let url = t.url();
            assert!(
                url.starts_with("assets/music/") && url.contains(".mp3?v="),
                "{t:?}: {url}"
            );
            let file = url
                .trim_start_matches("assets/")
                .split('?')
                .next()
                .unwrap_or_default();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../art/assets")
                .join(file);
            assert!(path.is_file(), "{t:?}: {}", path.display());
        }
    }
}
