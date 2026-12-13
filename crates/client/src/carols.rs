//! Christmas carols, all in the public domain, written out as a melody and
//! a chord a bar, and played a bar at a time: the melody plucked, the
//! chord held on a pad, the bass on the first and third beats, and sleigh
//! bells when the arrangement asks for them.

use lightaudio::music::{BEATS_PER_BAR, Note, Voice};

/// A chord under one bar: its root, in the octave below middle C.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Chord {
    Major(u8),
    Minor(u8),
    Seventh(u8),
}

#[derive(Debug)]
pub struct Carol {
    pub name: &'static str,
    /// The key's tonic, as a pitch class (0 = C).
    key: u8,
    /// Beats in one unit of the melody's lengths.
    unit: f32,
    /// Each note's midi number, or `REST`, and its length in units.
    melody: &'static [(u8, u8)],
    /// One chord a bar.
    chords: &'static [Chord],
}

const REST: u8 = 0;

const C3: u8 = 48;
const D3: u8 = 50;
const F3: u8 = 53;
const G3: u8 = 55;
const A3: u8 = 57;

use Chord::{Major, Seventh};

pub const JINGLE_CHORUS: Carol = Carol {
    name: "Jingle Bells",
    key: 7,
    unit: 0.5,
    melody: &[
        (71, 2),
        (71, 2),
        (71, 4),
        (71, 2),
        (71, 2),
        (71, 4),
        (71, 2),
        (74, 2),
        (67, 3),
        (69, 1),
        (71, 8),
        (72, 2),
        (72, 2),
        (72, 3),
        (72, 1),
        (72, 2),
        (71, 2),
        (71, 2),
        (71, 1),
        (71, 1),
        (71, 2),
        (69, 2),
        (69, 2),
        (71, 2),
        (69, 4),
        (74, 4),
        (71, 2),
        (71, 2),
        (71, 4),
        (71, 2),
        (71, 2),
        (71, 4),
        (71, 2),
        (74, 2),
        (67, 3),
        (69, 1),
        (71, 8),
        (72, 2),
        (72, 2),
        (72, 3),
        (72, 1),
        (72, 2),
        (71, 2),
        (71, 2),
        (71, 1),
        (71, 1),
        (74, 2),
        (74, 2),
        (72, 2),
        (69, 2),
        (67, 8),
    ],
    chords: &[
        Major(G3),
        Major(G3),
        Major(G3),
        Major(G3),
        Major(C3),
        Major(G3),
        Seventh(A3),
        Seventh(D3),
        Major(G3),
        Major(G3),
        Major(G3),
        Major(G3),
        Major(C3),
        Major(G3),
        Seventh(D3),
        Major(G3),
    ],
};

pub const JINGLE_VERSE: Carol = Carol {
    name: "Jingle Bells (verse)",
    key: 7,
    unit: 0.5,
    melody: &[
        (62, 2),
        (71, 2),
        (69, 2),
        (67, 2),
        (62, 6),
        (62, 1),
        (62, 1),
        (62, 2),
        (71, 2),
        (69, 2),
        (67, 2),
        (64, 8),
        (64, 2),
        (72, 2),
        (71, 2),
        (69, 2),
        (66, 8),
        (74, 2),
        (74, 2),
        (72, 2),
        (69, 2),
        (71, 8),
        (62, 2),
        (71, 2),
        (69, 2),
        (67, 2),
        (62, 8),
        (62, 2),
        (71, 2),
        (69, 2),
        (67, 2),
        (64, 6),
        (64, 2),
        (64, 2),
        (72, 2),
        (71, 2),
        (69, 2),
        (74, 2),
        (74, 2),
        (74, 2),
        (74, 2),
        (76, 2),
        (74, 2),
        (72, 2),
        (69, 2),
        (67, 4),
        (REST, 4),
    ],
    chords: &[
        Major(G3),
        Major(G3),
        Major(G3),
        Major(C3),
        Major(C3),
        Major(D3),
        Seventh(D3),
        Major(G3),
        Major(G3),
        Major(G3),
        Major(G3),
        Major(C3),
        Major(C3),
        Major(G3),
        Seventh(D3),
        Major(G3),
    ],
};

pub const DECK_THE_HALLS: Carol = Carol {
    name: "Deck the Halls",
    key: 0,
    unit: 0.5,
    melody: &[
        (67, 3),
        (65, 1),
        (64, 2),
        (62, 2),
        (60, 2),
        (62, 2),
        (64, 2),
        (60, 2),
        (62, 1),
        (64, 1),
        (65, 1),
        (62, 1),
        (64, 3),
        (62, 1),
        (60, 2),
        (59, 2),
        (60, 4),
        (67, 3),
        (65, 1),
        (64, 2),
        (62, 2),
        (60, 2),
        (62, 2),
        (64, 2),
        (60, 2),
        (62, 1),
        (64, 1),
        (65, 1),
        (62, 1),
        (64, 3),
        (62, 1),
        (60, 2),
        (59, 2),
        (60, 4),
        (62, 3),
        (64, 1),
        (65, 2),
        (62, 2),
        (64, 3),
        (65, 1),
        (67, 2),
        (62, 2),
        (64, 1),
        (65, 1),
        (67, 2),
        (69, 1),
        (71, 1),
        (72, 2),
        (71, 2),
        (69, 2),
        (67, 4),
        (67, 3),
        (65, 1),
        (64, 2),
        (62, 2),
        (60, 2),
        (62, 2),
        (64, 2),
        (60, 2),
        (69, 1),
        (69, 1),
        (69, 1),
        (69, 1),
        (67, 3),
        (65, 1),
        (64, 2),
        (62, 2),
        (60, 4),
    ],
    chords: &[
        Major(C3),
        Major(C3),
        Seventh(G3),
        Major(C3),
        Major(C3),
        Major(C3),
        Seventh(G3),
        Major(C3),
        Major(G3),
        Major(C3),
        Major(C3),
        Major(G3),
        Major(C3),
        Major(F3),
        Major(F3),
        Major(C3),
    ],
};

/// In 6/8: a dotted quarter is one beat, so an eighth is a third of one,
/// and a bar of four beats holds two bars of the carol.
pub const SILENT_NIGHT: Carol = Carol {
    name: "Silent Night",
    key: 0,
    unit: 1.0 / 3.0,
    melody: &[
        (67, 3),
        (69, 1),
        (67, 2),
        (64, 6),
        (67, 3),
        (69, 1),
        (67, 2),
        (64, 6),
        (74, 4),
        (74, 2),
        (71, 6),
        (72, 4),
        (72, 2),
        (67, 6),
        (69, 4),
        (69, 2),
        (72, 3),
        (71, 1),
        (69, 2),
        (67, 3),
        (69, 1),
        (67, 2),
        (64, 6),
        (69, 4),
        (69, 2),
        (72, 3),
        (71, 1),
        (69, 2),
        (67, 3),
        (69, 1),
        (67, 2),
        (64, 6),
        (74, 4),
        (74, 2),
        (77, 3),
        (74, 1),
        (71, 2),
        (72, 6),
        (76, 6),
        (72, 3),
        (67, 1),
        (64, 2),
        (67, 3),
        (65, 1),
        (62, 2),
        (60, 12),
    ],
    chords: &[
        Major(C3),
        Major(C3),
        Seventh(G3),
        Major(C3),
        Major(F3),
        Major(C3),
        Major(F3),
        Major(C3),
        Seventh(G3),
        Major(C3),
        Major(C3),
        Major(C3),
    ],
};

/// How a mood plays its carols.
#[derive(Debug)]
pub struct Arrangement {
    pub bpm: f32,
    /// Played in turn, each to its end.
    pub carols: &'static [&'static Carol],
    /// Every major third, sixth, and seventh of the key flattened, and the
    /// chords on the tonic and the fourth turned minor.
    pub minor: bool,
    /// A sleigh bell shaken every eighth, and a chime on the first and
    /// third beats.
    pub bells: bool,
    /// The bass and the pad drop out, leaving the tune alone.
    pub sparse: bool,
}

const MELODY_GAIN: f32 = 0.07;
const PAD_GAIN: f32 = 0.035;
const BASS_GAIN: f32 = 0.07;
const SHAKE_GAIN: f32 = 0.02;
const CHIME_GAIN: f32 = 0.018;

impl Carol {
    pub fn bars(&self) -> u32 {
        self.chords.len() as u32
    }

    fn units_per_bar(&self) -> u32 {
        (BEATS_PER_BAR / self.unit).round() as u32
    }

    /// Bar `index`'s melody: each note that starts in it.
    fn melody_in(&self, index: u32) -> impl Iterator<Item = (u8, f32, f32)> + '_ {
        let per_bar = self.units_per_bar();
        let from = index * per_bar;
        self.melody
            .iter()
            .scan(0u32, |at, &(midi, len)| {
                let start = *at;
                *at += u32::from(len);
                Some((midi, start, len))
            })
            .filter(move |&(midi, start, _)| {
                midi != REST && (from..from + per_bar).contains(&start)
            })
            .map(move |(midi, start, len)| {
                let at_beat = (start - from) as f32 * self.unit;
                (midi, at_beat, f32::from(len) * self.unit)
            })
    }

    /// `midi` with the key's major third, sixth, and seventh flattened.
    fn minor(&self, midi: u8) -> u8 {
        let degree = (midi + 12 - self.key) % 12;
        if matches!(degree, 4 | 9 | 11) {
            midi - 1
        } else {
            midi
        }
    }

    /// The chord's notes, and its root for the bass.
    fn chord(&self, chord: Chord, minor: bool) -> ([u8; 3], u8) {
        let (root, third, seventh) = match chord {
            Chord::Major(r) => (r, 4, false),
            Chord::Minor(r) => (r, 3, false),
            Chord::Seventh(r) => (r, 4, true),
        };
        let (root, third) = if minor {
            let r = self.minor(root);
            let degree = (r + 12 - self.key) % 12;
            // The dominant keeps its major third; the tonic, the fourth,
            // and the second turn minor; the flattened degrees stay major.
            let third = match degree {
                0 | 2 | 5 => 3,
                _ => third,
            };
            (r, third)
        } else {
            (root, third)
        };
        let top = if seventh { root + 10 } else { root + 7 };
        ([root + 12, root + 12 + third, top + 12], root)
    }
}

/// Bar `index` of `arrangement`, counting through its carols in turn.
pub fn bar(arrangement: &Arrangement, index: u32) -> Vec<Note> {
    let total: u32 = arrangement.carols.iter().map(|c| c.bars()).sum();
    let mut i = index % total.max(1);
    let Some(carol) = arrangement.carols.iter().find(|c| {
        if i < c.bars() {
            true
        } else {
            i -= c.bars();
            false
        }
    }) else {
        return Vec::new();
    };
    let minor = arrangement.minor;
    let mut notes: Vec<Note> = carol
        .melody_in(i)
        .map(|(midi, at_beat, beats)| Note {
            at_beat,
            beats,
            midi: if minor { carol.minor(midi) } else { midi },
            voice: Voice::Pluck,
            gain: MELODY_GAIN,
        })
        .collect();
    if !arrangement.sparse
        && let Some(&chord) = carol.chords.get(i as usize)
    {
        let (pad, root) = carol.chord(chord, minor);
        notes.extend(pad.into_iter().map(|midi| Note {
            at_beat: 0.0,
            beats: BEATS_PER_BAR,
            midi,
            voice: Voice::Pad,
            gain: PAD_GAIN,
        }));
        notes.extend(
            [(0.0, root - 12), (2.0, root - 5)].map(|(at_beat, midi)| Note {
                at_beat,
                beats: 1.0,
                midi,
                voice: Voice::Bass,
                gain: BASS_GAIN,
            }),
        );
    }
    if arrangement.bells {
        for eighth in 0..8u8 {
            let on_beat = eighth % 2 == 0;
            notes.push(Note {
                at_beat: f32::from(eighth) * 0.5,
                beats: 0.25,
                midi: 0,
                voice: Voice::Tick,
                gain: SHAKE_GAIN * if on_beat { 1.0 } else { 0.55 },
            });
        }
        notes.extend([0.0, 2.0].into_iter().flat_map(|at_beat| {
            [88, 91].map(|midi| Note {
                at_beat,
                beats: 0.5,
                midi,
                voice: Voice::Pluck,
                gain: CHIME_GAIN,
            })
        }));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&Carol; 4] = [
        &JINGLE_CHORUS,
        &JINGLE_VERSE,
        &DECK_THE_HALLS,
        &SILENT_NIGHT,
    ];

    #[test]
    fn every_carol_fills_each_bar_exactly() {
        for c in ALL {
            let units: u32 = c.melody.iter().map(|&(_, len)| u32::from(len)).sum();
            assert_eq!(units, c.bars() * c.units_per_bar(), "{}", c.name);
            let mut at = 0u32;
            for &(_, len) in c.melody {
                let bar = at / c.units_per_bar();
                let end = at + u32::from(len) - 1;
                assert_eq!(
                    end / c.units_per_bar(),
                    bar,
                    "{} crosses a bar at unit {at}",
                    c.name
                );
                at += u32::from(len);
            }
        }
    }

    #[test]
    fn minor_flattens_the_third_sixth_and_seventh() {
        // B, E and F# in G major become B flat, E flat and F.
        assert_eq!(JINGLE_CHORUS.minor(71), 70);
        assert_eq!(JINGLE_CHORUS.minor(64), 63);
        assert_eq!(JINGLE_CHORUS.minor(66), 65);
        assert_eq!(JINGLE_CHORUS.minor(67), 67);
        assert_eq!(JINGLE_CHORUS.chord(Major(G3), true).0, [67, 70, 74]);
        assert_eq!(JINGLE_CHORUS.chord(Seventh(D3), true).0, [62, 66, 72]);
    }

    #[test]
    fn the_first_bar_of_jingle_bells_is_three_bs() {
        let plain = Arrangement {
            bpm: 120.0,
            carols: &[&JINGLE_CHORUS],
            minor: false,
            bells: false,
            sparse: true,
        };
        let tune: Vec<(u8, f32)> = bar(&plain, 0).iter().map(|n| (n.midi, n.at_beat)).collect();
        assert_eq!(tune, [(71, 0.0), (71, 1.0), (71, 2.0)]);
    }
}
