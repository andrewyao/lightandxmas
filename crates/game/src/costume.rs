//! Who a hider is dressed as, and what that lets it do: some run fast but
//! jump low, some only walk but jump high, and angels fly. Every seeker is
//! Santa whatever its costume says.

use serde::{Deserialize, Serialize};

use crate::model::PlayerId;

/// WIRE STABILITY: append-only, like every enum on the wire.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Costume {
    Gingerbread,
    CandyCane,
    Ornament,
    TeddyBear,
    Stocking,
    Elf,
    MarchingBand,
    Snowman,
    PolarBear,
    Angel,
}

/// How a costume moves. `rules::stride` turns it into numbers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Build {
    /// The ordinary speed and jump.
    Plain,
    /// Runs fast, jumps low.
    Speedy,
    /// Only walks, jumps high.
    Bouncy,
    /// The ordinary speed, and flies, rising and sinking slower than
    /// Santa.
    Winged,
}

impl Costume {
    /// What hiders wear, in turn by id, bots and people alike.
    pub const WARDROBE: [Costume; 10] = [
        Costume::Gingerbread,
        Costume::CandyCane,
        Costume::Ornament,
        Costume::TeddyBear,
        Costume::Stocking,
        Costume::Elf,
        Costume::MarchingBand,
        Costume::Snowman,
        Costume::PolarBear,
        Costume::Angel,
    ];

    /// A seated player's costume, fixed by its id.
    pub fn of(id: PlayerId) -> Costume {
        Costume::WARDROBE[id.0 as usize % Costume::WARDROBE.len()]
    }

    pub fn build(self) -> Build {
        match self {
            Costume::Elf | Costume::Snowman | Costume::PolarBear => Build::Speedy,
            Costume::MarchingBand | Costume::CandyCane => Build::Bouncy,
            Costume::Angel => Build::Winged,
            Costume::Gingerbread | Costume::Ornament | Costume::TeddyBear | Costume::Stocking => {
                Build::Plain
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wardrobe_goes_round_by_id_and_holds_every_build() {
        let n = Costume::WARDROBE.len() as u32;
        for id in 0..n {
            assert_eq!(Costume::of(PlayerId(id)), Costume::of(PlayerId(id + n)));
        }
        let worn: Vec<Costume> = (0..n).map(|id| Costume::of(PlayerId(id))).collect();
        assert_eq!(worn, Costume::WARDROBE);
        for b in [Build::Plain, Build::Speedy, Build::Bouncy, Build::Winged] {
            assert!(Costume::WARDROBE.iter().any(|c| c.build() == b), "{b:?}");
        }
    }
}
