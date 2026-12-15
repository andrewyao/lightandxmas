//! The glowing gifts a round's hiders carry to the Gingerbread Houses.
//!
//! A gift lies loose on the floor, or where it was dropped. A hider who
//! stands by it for `rules::PICKUP_SECS` carries it. A carrier who reaches
//! a house's door delivers it, and it unwraps there for
//! the round's `Tuning::unwrap_secs` before a new friend comes out and a fresh gift
//! appears at a free gift spot. Santa tagging a carrier drops the gift at
//! its feet.

use serde::{Deserialize, Serialize};

use crate::geom::{Vec2, Vec3};
use crate::model::{AvatarState, Body, PlayerId, Role, Status, Tick};
use crate::physics;
use crate::rng::Rng;
use crate::rules::{PICKUP_SECS, at_door, can_pick_up, secs};
use crate::world::World;

/// A gift in one round. Never reused within it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GiftId(pub u16);

/// A hider part way through picking a gift up.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picker {
    pub by: PlayerId,
    /// When it started, so the HUD can show how far along it is.
    pub since: Tick,
    /// When the gift is its to carry.
    pub done: Tick,
}

/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GiftState {
    /// Lying with its foot at `at`, maybe with a hider picking it up.
    Loose {
        at: Vec3,
        picker: Option<Picker>,
    },
    Carried {
        by: PlayerId,
    },
    /// Delivered to the house at index `house` of `World::houses` at
    /// `since`; a new friend comes out at `until`.
    Unwrapping {
        house: u8,
        since: Tick,
        until: Tick,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gift {
    pub id: GiftId,
    pub state: GiftState,
}

impl Gift {
    /// Who carries it, if anyone.
    pub fn carrier(&self) -> Option<PlayerId> {
        match self.state {
            GiftState::Carried { by } => Some(by),
            GiftState::Loose { .. } | GiftState::Unwrapping { .. } => None,
        }
    }

    /// How far its unwrapping has got at `now`, 0 to 1, if it is
    /// unwrapping.
    pub fn unwrapped(&self, now: Tick) -> Option<f32> {
        let GiftState::Unwrapping { since, until, .. } = self.state else {
            return None;
        };
        let whole = since.until(until).max(1) as f32;
        Some((since.until(now) as f32 / whole).min(1.0))
    }

    /// How far a pickup has got at `now`, 0 to 1, if one is under way.
    pub fn pickup(&self, now: Tick) -> Option<(PlayerId, f32)> {
        let GiftState::Loose {
            picker: Some(p), ..
        } = self.state
        else {
            return None;
        };
        let whole = p.since.until(p.done).max(1) as f32;
        let done = p.since.until(now).min(p.since.until(p.done)) as f32;
        Some((p.by, done / whole))
    }
}

/// What happened to the gifts in one tick, for the room to announce.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Happened {
    PickedUp {
        gift: GiftId,
        by: PlayerId,
    },
    Delivered {
        gift: GiftId,
        by: PlayerId,
        house: u8,
    },
    /// A gift finished unwrapping: a new friend comes out of `house`.
    Unwrapped {
        house: u8,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Gifts {
    list: Vec<Gift>,
    next: u16,
    /// How long a delivered gift unwraps, in ticks.
    unwrap: u32,
}

impl Gifts {
    /// `world.gifts` loose gifts, each on a gift spot drawn at random, that
    /// unwrap for `unwrap_secs` once delivered.
    pub fn new(world: &World, unwrap_secs: u8, rng: &mut Rng) -> Gifts {
        let mut gifts = Gifts {
            unwrap: secs(unwrap_secs.into()),
            ..Gifts::default()
        };
        for _ in 0..world.gifts {
            if let Some(at) = gifts.free_spot(world, rng) {
                gifts.add(at);
            }
        }
        gifts
    }

    pub fn all(&self) -> &[Gift] {
        &self.list
    }

    fn add(&mut self, at: Vec3) {
        let id = GiftId(self.next);
        self.next = self.next.wrapping_add(1);
        self.list.push(Gift {
            id,
            state: GiftState::Loose { at, picker: None },
        });
    }

    /// One tick of pickups, deliveries, and unwrapping among `avatars`.
    pub fn tick(
        &mut self,
        now: Tick,
        avatars: &[AvatarState],
        world: &World,
        rng: &mut Rng,
    ) -> Vec<Happened> {
        let mut out = Vec::new();
        let hider = |id: PlayerId| {
            avatars
                .iter()
                .find(|a| a.id == id && a.role == Role::Hider && a.status == Status::Active)
        };
        // Who already carries a gift or is picking one up, first, so no
        // one takes two.
        let mut busy: Vec<PlayerId> = Vec::new();
        for g in &mut self.list {
            match &mut g.state {
                GiftState::Carried { by } => busy.push(*by),
                GiftState::Loose { at, picker } => {
                    let kept = picker
                        .filter(|p| hider(p.by).is_some_and(|h| can_pick_up(h.body, *at)))
                        .filter(|p| !busy.contains(&p.by));
                    *picker = kept;
                    busy.extend(kept.map(|p| p.by));
                }
                GiftState::Unwrapping { .. } => {}
            }
        }
        let mut unwrapped = 0;
        let mut orphans = Vec::new();
        for g in &mut self.list {
            match &mut g.state {
                GiftState::Loose { at, picker } => match picker {
                    Some(p) if now >= p.done => {
                        out.push(Happened::PickedUp {
                            gift: g.id,
                            by: p.by,
                        });
                        g.state = GiftState::Carried { by: p.by };
                    }
                    Some(_) => {}
                    None => {
                        let at = *at;
                        let nearest = avatars
                            .iter()
                            .filter(|a| a.role == Role::Hider && a.status == Status::Active)
                            .filter(|a| !busy.contains(&a.id) && can_pick_up(a.body, at))
                            .min_by(|a, b| {
                                let d =
                                    |x: &AvatarState| x.body.pos.distance(Vec2::new(at.x, at.z));
                                d(a).total_cmp(&d(b))
                            });
                        if let Some(a) = nearest {
                            busy.push(a.id);
                            *picker = Some(Picker {
                                by: a.id,
                                since: now,
                                done: now.plus(secs(PICKUP_SECS)),
                            });
                        }
                    }
                },
                GiftState::Carried { by } => {
                    let by = *by;
                    match avatars.iter().find(|a| a.id == by) {
                        Some(a) if a.status == Status::Active => {
                            let door = world.houses.iter().position(|h| at_door(a.body, h));
                            if let Some(house) = door.and_then(|i| u8::try_from(i).ok()) {
                                out.push(Happened::Delivered {
                                    gift: g.id,
                                    by,
                                    house,
                                });
                                g.state = GiftState::Unwrapping {
                                    house,
                                    since: now,
                                    until: now.plus(self.unwrap),
                                };
                            }
                        }
                        Some(a) => g.state = loose_at(a.body, world),
                        None => orphans.push(g.id),
                    }
                }
                GiftState::Unwrapping { house, until, .. } if now >= *until => {
                    out.push(Happened::Unwrapped { house: *house });
                    unwrapped += 1;
                }
                GiftState::Unwrapping { .. } => {}
            }
        }
        self.list
            .retain(|g| !matches!(g.state, GiftState::Unwrapping { until, .. } if now >= until));
        for _ in 0..unwrapped {
            if let Some(at) = self.free_spot(world, rng) {
                self.add(at);
            }
        }
        // A carrier that left the round without dropping its gift: it goes
        // back to a gift spot.
        for id in orphans {
            let spot = self.free_spot(world, rng);
            let g = self.list.iter_mut().find(|g| g.id == id);
            if let (Some(g), Some(at)) = (g, spot) {
                g.state = GiftState::Loose { at, picker: None };
            }
        }
        out
    }

    /// A gift spot with no loose gift on it, at random, or any spot if
    /// every one is taken.
    fn free_spot(&self, world: &World, rng: &mut Rng) -> Option<Vec3> {
        let taken = |s: &Vec3| {
            self.list.iter().any(|g| match g.state {
                GiftState::Loose { at, .. } => {
                    Vec2::new(at.x, at.z).distance(Vec2::new(s.x, s.z)) < 1.0
                }
                GiftState::Carried { .. } | GiftState::Unwrapping { .. } => false,
            })
        };
        let free: Vec<Vec3> = world
            .gift_spots
            .iter()
            .copied()
            .filter(|s| !taken(s))
            .collect();
        let from = if free.is_empty() {
            &world.gift_spots
        } else {
            &free
        };
        (!from.is_empty()).then(|| from[rng.below(from.len())])
    }

    /// `carrier` lets go of whatever it carries, which falls at its feet
    /// at `body`. Returns what it dropped.
    pub fn drop_from(&mut self, carrier: PlayerId, body: Body, world: &World) -> Option<GiftId> {
        let g = self
            .list
            .iter_mut()
            .find(|g| g.carrier() == Some(carrier))?;
        g.state = loose_at(body, world);
        Some(g.id)
    }

    /// One paused tick: every deadline moves on with the clock.
    pub fn hold(&mut self) {
        for g in &mut self.list {
            match &mut g.state {
                GiftState::Loose {
                    picker: Some(p), ..
                } => {
                    p.since = p.since.plus(1);
                    p.done = p.done.plus(1);
                }
                GiftState::Unwrapping { since, until, .. } => {
                    *since = since.plus(1);
                    *until = until.plus(1);
                }
                GiftState::Loose { picker: None, .. } | GiftState::Carried { .. } => {}
            }
        }
    }
}

/// Lying loose on whatever is under `body`.
fn loose_at(body: Body, world: &World) -> GiftState {
    let y = physics::ground(body.pos, body.y, world);
    GiftState::Loose {
        at: Vec3::new(body.pos.x, y, body.pos.y),
        picker: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costume::Costume;
    use crate::world::House;

    const UNWRAP_SECS: u8 = 5;

    fn hider(id: u32, x: f32) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role: Role::Hider,
            status: Status::Active,
            costume: Costume::Gingerbread,
            score: crate::score::Score::default(),
        }
    }

    /// An open field with two gifts, on the spots at x = 0 and x = 5 (in
    /// either order), and a house whose door is at x = 10.
    fn field() -> World {
        let mut w = World::open();
        w.gift_spots = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)];
        w.gifts = 2;
        w.houses = vec![House {
            center: Vec2::new(10.0, 4.0),
            door: Vec2::new(10.0, 0.0),
            facing: 0.0,
        }];
        w
    }

    /// The field's gifts, the one at x = 0 first.
    fn laid(world: &World) -> Gifts {
        let mut gifts = Gifts::new(world, UNWRAP_SECS, &mut Rng::new(3));
        gifts.list.sort_by(|a, b| {
            let x = |g: &Gift| match g.state {
                GiftState::Loose { at, .. } => at.x,
                _ => 0.0,
            };
            x(a).total_cmp(&x(b))
        });
        for (k, g) in gifts.list.iter_mut().enumerate() {
            g.id = GiftId(k as u16);
        }
        gifts
    }

    /// Ticks `gifts` from `from` for `n` ticks with `avatars` standing still.
    fn run(
        gifts: &mut Gifts,
        from: u32,
        n: u32,
        avatars: &[AvatarState],
        world: &World,
    ) -> Vec<Happened> {
        let mut rng = Rng::new(1);
        (from..from + n)
            .flat_map(|t| gifts.tick(Tick(t), avatars, world, &mut rng))
            .collect()
    }

    #[test]
    fn a_hider_standing_by_a_gift_for_two_seconds_picks_it_up_and_not_sooner() {
        let world = field();
        let mut gifts = laid(&world);
        let me = [hider(1, 0.5)];
        let pickup = secs(PICKUP_SECS);
        assert!(run(&mut gifts, 0, pickup, &me, &world).is_empty());
        assert_eq!(gifts.all()[0].carrier(), None);
        let (_, part) = gifts.all()[0].pickup(Tick(pickup - 1)).expect("under way");
        assert!(part > 0.9 && part < 1.0, "{part}");
        let happened = run(&mut gifts, pickup, 1, &me, &world);
        assert_eq!(
            happened,
            [Happened::PickedUp {
                gift: GiftId(0),
                by: PlayerId(1)
            }]
        );
        assert_eq!(gifts.all()[0].carrier(), Some(PlayerId(1)));
        assert_eq!(gifts.all()[1].carrier(), None, "out of reach");
    }

    #[test]
    fn stepping_away_resets_a_pickup_and_one_hider_carries_one_gift() {
        let world = field();
        let mut gifts = laid(&world);
        run(&mut gifts, 0, 30, &[hider(1, 0.5)], &world);
        run(&mut gifts, 30, 1, &[hider(1, 3.0)], &world);
        assert!(gifts.all()[0].pickup(Tick(31)).is_none(), "reset");
        let back = secs(PICKUP_SECS) + 31;
        run(&mut gifts, 31, back - 31, &[hider(1, 0.5)], &world);
        assert_eq!(gifts.all()[0].carrier(), None, "started over");
        run(&mut gifts, back, 1, &[hider(1, 0.5)], &world);
        assert_eq!(gifts.all()[0].carrier(), Some(PlayerId(1)));
        // Carrying one, it walks by the other and does not take it.
        run(&mut gifts, back + 1, 100, &[hider(1, 5.0)], &world);
        assert!(gifts.all()[1].pickup(Tick(back + 50)).is_none());
        assert_eq!(gifts.all()[1].carrier(), None);
    }

    #[test]
    fn the_first_hider_there_keeps_the_pickup_and_santa_never_picks_up() {
        let world = field();
        let mut gifts = laid(&world);
        run(&mut gifts, 0, 5, &[hider(2, 0.8)], &world);
        let both = [hider(1, 0.1), hider(2, 0.8)];
        run(&mut gifts, 5, 10, &both, &world);
        assert_eq!(
            gifts.all()[0].pickup(Tick(15)).map(|p| p.0),
            Some(PlayerId(2))
        );
        let mut santa = hider(3, 5.0);
        santa.role = Role::Seeker;
        run(&mut gifts, 0, 100, &[santa], &world);
        assert!(gifts.all()[1].pickup(Tick(50)).is_none());
    }

    #[test]
    fn a_carrier_at_a_door_delivers_and_the_gift_unwraps_into_a_new_one() {
        let world = field();
        let mut gifts = laid(&world);
        let pickup = secs(PICKUP_SECS);
        run(&mut gifts, 0, pickup + 1, &[hider(1, 0.0)], &world);
        let at_door = [hider(1, 10.0)];
        let happened = run(&mut gifts, 100, 1, &at_door, &world);
        assert_eq!(
            happened,
            [Happened::Delivered {
                gift: GiftId(0),
                by: PlayerId(1),
                house: 0
            }]
        );
        let unwrap = secs(UNWRAP_SECS.into());
        let away = [hider(1, -10.0)];
        assert!(run(&mut gifts, 101, unwrap - 1, &away, &world).is_empty());
        let happened = run(&mut gifts, 100 + unwrap, 1, &away, &world);
        assert_eq!(happened, [Happened::Unwrapped { house: 0 }]);
        let ids: Vec<GiftId> = gifts.all().iter().map(|g| g.id).collect();
        assert_eq!(ids.len(), 2, "a fresh gift");
        assert!(!ids.contains(&GiftId(0)), "the delivered one is gone");
        let GiftState::Loose { at, .. } = gifts.all()[1].state else {
            panic!("the new gift lies loose");
        };
        assert_eq!(at, world.gift_spots[0], "on the free spot");
    }

    #[test]
    fn a_dropped_gift_lands_where_its_carrier_stood_and_can_be_picked_up_again() {
        let world = field();
        let mut gifts = laid(&world);
        let pickup = secs(PICKUP_SECS);
        run(&mut gifts, 0, pickup + 1, &[hider(1, 0.0)], &world);
        let caught = Body {
            pos: Vec2::new(3.0, 2.0),
            y: 0.4,
            ..Body::default()
        };
        assert_eq!(
            gifts.drop_from(PlayerId(1), caught, &world),
            Some(GiftId(0))
        );
        assert_eq!(
            gifts.all()[0].state,
            GiftState::Loose {
                at: Vec3::new(3.0, 0.0, 2.0),
                picker: None
            },
            "falls to the floor"
        );
        assert_eq!(gifts.drop_from(PlayerId(1), caught, &world), None);
        let mut friend = hider(2, 3.0);
        friend.body.pos.y = 2.0;
        run(&mut gifts, 100, pickup + 1, &[friend], &world);
        assert_eq!(gifts.all()[0].carrier(), Some(PlayerId(2)));
    }

    #[test]
    fn each_round_lays_its_gifts_on_spots_drawn_at_random() {
        let mut world = World::open();
        world.gift_spots = (0..40).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        world.gifts = 5;
        let spots = |seed: u64| -> Vec<f32> {
            Gifts::new(&world, UNWRAP_SECS, &mut Rng::new(seed))
                .all()
                .iter()
                .map(|g| match g.state {
                    GiftState::Loose { at, .. } => at.x,
                    _ => f32::NAN,
                })
                .collect()
        };
        assert_eq!(spots(1).len(), 5);
        assert_eq!(spots(1), spots(1), "deterministic in the seed");
        assert_ne!(spots(1), spots(2), "and different from round to round");
        let mut a = spots(1);
        a.dedup();
        assert_eq!(a.len(), 5, "each on its own spot");
    }

    #[test]
    fn a_pause_holds_a_pickup_and_an_unwrap_where_they_were() {
        let world = field();
        let mut gifts = laid(&world);
        run(&mut gifts, 0, 10, &[hider(1, 0.0)], &world);
        let before = gifts.all()[0].pickup(Tick(10));
        gifts.hold();
        assert_eq!(gifts.all()[0].pickup(Tick(11)), before);
    }
}
