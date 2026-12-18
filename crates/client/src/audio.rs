//! The game's speakers: `client::sound` cues through lightaudio's mixer,
//! and the music as recorded carols, each mood's `client::music::Track`
//! streamed and crossfaded, or the mixer's carol bars until it can play.
//! Sound and music are switched apart.

use std::collections::VecDeque;

use client::music::{self, Mood, Track};
use client::sound::Cue;
use lightaudio::web::Mixer;
use web_sys::HtmlAudioElement;

/// A recording's loudness at full, against the synthesized carols' bus.
const RECORD_LEVEL: f64 = 0.35;
/// How much a recording's loudness moves each frame: half a second's fade.
const FADE_STEP: f64 = RECORD_LEVEL / 30.0;
/// `HAVE_FUTURE_DATA`: enough is loaded to play on from here.
const CAN_PLAY: u16 = 3;

const HEARD: usize = 32;

/// Names the sound and music switches' keys in `localStorage`.
pub const APP: &str = "lightxmas";

#[derive(Debug)]
pub struct Audio {
    mixer: Mixer,
    mood: Option<Mood>,
    /// The mixer's bar on which the current mood began, so each mood's
    /// carol starts from its first bar.
    from: Option<u32>,
    heard: VecDeque<&'static str>,
    /// Each track's player, in `Track::ALL` order, if the page made one.
    records: Vec<Record>,
}

/// A track's player and the loudness it is faded to. The level is kept
/// here, not read back from the element: iOS ignores an audio element's
/// volume, so there it would stay at 1 and never fade out to a pause.
#[derive(Debug)]
struct Record {
    track: Track,
    el: HtmlAudioElement,
    level: f64,
}

impl Audio {
    pub fn new() -> Audio {
        let records = Track::ALL
            .into_iter()
            .filter_map(|t| {
                let el = HtmlAudioElement::new_with_src(t.url()).ok()?;
                el.set_loop(true);
                el.set_preload("auto");
                el.set_volume(0.0);
                Some(Record {
                    track: t,
                    el,
                    level: 0.0,
                })
            })
            .collect();
        Audio {
            mixer: Mixer::new(APP),
            mood: None,
            from: None,
            heard: VecDeque::with_capacity(HEARD),
            records,
        }
    }

    /// Starts or resumes the context. Call from a user gesture.
    pub fn wake(&mut self) {
        self.mixer.wake();
    }

    pub fn sound_on(&self) -> bool {
        self.mixer.sound_on()
    }

    pub fn music_on(&self) -> bool {
        self.mixer.music_on()
    }

    pub fn set_sound(&mut self, on: bool) {
        self.mixer.set_sound(on);
    }

    pub fn set_music(&mut self, on: bool) {
        self.mixer.set_music(on);
    }

    /// Plays `cue` now. It is recorded for `heard` even while silent.
    pub fn play(&mut self, cue: Cue) {
        if self.heard.len() == HEARD {
            self.heard.pop_front();
        }
        self.heard.push_back(cue.name());
        self.mixer.play(cue.patch(), cue.level());
    }

    /// Keeps the music playing in `mood`; call every frame. No mood is
    /// silence. A mood's recording fades in from its start, unless the last
    /// mood played the same one; until it can play, the mixer plays the
    /// mood's carol in bars, each new mood from its first bar.
    pub fn music(&mut self, mood: Option<Mood>) {
        let track = mood.map(Mood::track);
        if track.map(|t| t.0) != self.mood.map(|m| m.track().0) {
            self.restart(track.map(|t| t.0));
        }
        if mood != self.mood {
            self.from = None;
        }
        self.mood = mood;
        let recorded = self.records(track);
        let from = &mut self.from;
        match mood {
            Some(m) if !recorded => self.mixer.music(m.bpm(), |bar| {
                let first = *from.get_or_insert(bar);
                music::bar(m, bar.wrapping_sub(first))
            }),
            _ => self.mixer.rest(),
        }
    }

    /// Winds `track`'s recording back to its start, to fade in afresh.
    fn restart(&self, track: Option<Track>) {
        for r in &self.records {
            if Some(r.track) == track && r.level == 0.0 {
                r.el.set_current_time(0.0);
            }
        }
    }

    /// Fades `track`'s recording in at its rate and every other out,
    /// pausing what is silent. Whether `track` is the music now: it can
    /// play, and music is on.
    fn records(&mut self, track: Option<(Track, f64)>) -> bool {
        let on = self.mixer.music_on();
        let mut playing = false;
        for Record {
            track: t,
            el,
            level,
        } in &mut self.records
        {
            let wanted = track.filter(|&(w, _)| w == *t && on);
            let ready = el.ready_state() >= CAN_PLAY;
            let target = if wanted.is_some() && ready {
                RECORD_LEVEL
            } else {
                0.0
            };
            let v = *level;
            let next = if target > v {
                (v + FADE_STEP).min(target)
            } else {
                (v - FADE_STEP).max(target)
            };
            *level = next;
            el.set_volume(next);
            if let Some((_, rate)) = wanted {
                if (el.playback_rate() - rate).abs() > 1e-3 {
                    el.set_playback_rate(rate);
                }
                if ready && el.paused() {
                    // Refused until the page has been clicked; asked again
                    // next frame.
                    let _ = el.play();
                }
                playing = ready && !el.paused();
            } else if next == 0.0 && !el.paused() {
                let _ = el.pause();
            }
        }
        playing
    }

    /// The names of the last cues played, oldest first.
    pub fn heard(&self) -> Vec<&'static str> {
        self.heard.iter().copied().collect()
    }

    pub fn mood(&self) -> Option<Mood> {
        self.mood
    }
}
