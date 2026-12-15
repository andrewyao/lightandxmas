//! What each player has done this round, and the ranking it earns. There
//! is no winner, only a rank.

use serde::{Deserialize, Serialize};

use crate::model::AvatarState;

pub const CATCH_POINTS: u32 = 3;
pub const GIFT_POINTS: u32 = 3;
pub const RESCUE_POINTS: u32 = 2;

/// One avatar's tally this round. Santa catches; hiders deliver gifts to a
/// Gingerbread House and rescue frozen friends.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub catches: u16,
    pub gifts: u16,
    pub rescues: u16,
}

impl Score {
    pub fn points(self) -> u32 {
        u32::from(self.catches) * CATCH_POINTS
            + u32::from(self.gifts) * GIFT_POINTS
            + u32::from(self.rescues) * RESCUE_POINTS
    }
}

/// One line of the final standings. `rank` counts from 1, and a tie shares
/// it: 1, 2, 2, 4.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Standing {
    pub rank: u8,
    pub avatar: AvatarState,
}

/// Everyone by points, most first, ties in id order.
pub fn standings(avatars: &[AvatarState]) -> Vec<Standing> {
    let mut sorted = avatars.to_vec();
    sorted.sort_by_key(|a| (std::cmp::Reverse(a.score.points()), a.id));
    let mut out: Vec<Standing> = Vec::with_capacity(sorted.len());
    for (i, avatar) in sorted.into_iter().enumerate() {
        let rank = match out.last() {
            Some(prev) if prev.avatar.score.points() == avatar.score.points() => prev.rank,
            _ => u8::try_from(i + 1).unwrap_or(u8::MAX),
        };
        out.push(Standing { rank, avatar });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costume::Costume;
    use crate::model::{Body, PlayerId, Role, Status};

    fn scored(id: u32, catches: u16, gifts: u16, rescues: u16) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body::default(),
            role: Role::Hider,
            status: Status::Active,
            costume: Costume::of(PlayerId(id)),
            score: Score {
                catches,
                gifts,
                rescues,
            },
        }
    }

    fn ranks(avatars: &[AvatarState]) -> Vec<(u32, u8)> {
        standings(avatars)
            .iter()
            .map(|s| (s.avatar.id.0, s.rank))
            .collect()
    }

    #[test]
    fn a_catch_and_a_gift_are_worth_three_and_a_rescue_two() {
        assert_eq!(scored(1, 1, 0, 0).score.points(), 3);
        assert_eq!(scored(1, 0, 1, 0).score.points(), 3);
        assert_eq!(scored(1, 0, 0, 1).score.points(), 2);
        assert_eq!(scored(1, 2, 3, 4).score.points(), 6 + 9 + 8);
        assert_eq!(Score::default().points(), 0);
    }

    #[test]
    fn most_points_ranks_first() {
        let all = [scored(1, 0, 0, 1), scored(2, 0, 2, 0), scored(3, 1, 0, 0)];
        assert_eq!(ranks(&all), [(2, 1), (3, 2), (1, 3)]);
    }

    #[test]
    fn a_tie_shares_a_rank_and_the_next_rank_skips() {
        let all = [
            scored(4, 0, 0, 0),
            scored(3, 0, 1, 0),
            scored(2, 1, 0, 0),
            scored(1, 0, 0, 3),
        ];
        assert_eq!(ranks(&all), [(1, 1), (2, 2), (3, 2), (4, 4)]);
    }

    #[test]
    fn nobody_scoring_ties_everyone_first() {
        let all = [scored(2, 0, 0, 0), scored(1, 0, 0, 0)];
        assert_eq!(ranks(&all), [(1, 1), (2, 1)]);
    }
}
