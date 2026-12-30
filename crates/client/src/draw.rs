//! A frame of the game as the engine draws it: props and avatars as lit
//! shapes, frozen hiders in ice, and the
//! living room's lamplight.
//!
//! `game::Vec2(x, y)` is world `(x, 0, y)`; both crates put yaw 0 on +Z.

use game::{AvatarView, Body, PlayerId, Role, Setting, Status, Vec2, ViewState, World};
use glam::Vec3;
use lightrender::figure::{Character, Figure};
use lightrender::{
    Environment, FollowCamera, Grade, Instance, Material, Placed, PointLight, SceneDraw, Veil,
    View, Wedge,
};

use crate::costume;
use crate::gait::Gaits;
use crate::scenery;

/// A frozen hider's colour, whoever it is.
pub const ICE: [f32; 3] = [0.55, 0.85, 1.0];
const PAD: [f32; 3] = [0.25, 0.95, 1.0];
/// Rings rise off each pad, this many at once, each over this long.
const PAD_RINGS: usize = 3;
const RING_MS: f64 = 1200.0;
const RING_RISE: f32 = 2.5;

/// Which body a player wears: fixed by id, men and women in turn.
pub fn character(id: PlayerId) -> Character {
    Character::HUMANS[id.0 as usize % Character::HUMANS.len()]
}

pub fn ground(p: Vec2) -> Vec3 {
    Vec3::new(p.x, 0.0, p.y)
}

/// Where `body`'s feet are in world space.
pub fn feet(body: Body) -> Vec3 {
    Vec3::new(body.pos.x, body.y, body.pos.y)
}

/// How `setting` is lit: lamplight indoors, snow in the city or dusk on the harbour.
pub fn environment(setting: Setting) -> Environment {
    match setting {
        Setting::Indoors => room(),
        Setting::Outdoors => night(),
        Setting::Harbour => Environment {
            sky: [0.22, 0.4, 0.62],
            ground: [0.11, 0.6, 0.65],
            ground_material: Material::Water,
            sun: Vec3::new(0.68, 0.87, -0.32),
            sun_color: [1.0, 0.79, 0.62],
            haze: [0.94, 0.72, 0.59, 0.21],
            fog: [105.0, 365.0],
            metres_per_unit: 1.0 / game::streets::STREETS_SCALE,
            grade: Grade {
                saturation: 1.08,
                contrast: 1.04,
                ..Grade::NONE
            },
        },
    }
}

/// Christmas Eve in the streets: a deep blue night sky, snow on the
/// ground, a cool high moon, and fog far enough off to see down a block.
fn night() -> Environment {
    Environment {
        sky: [0.16, 0.2, 0.36],
        ground: [0.86, 0.9, 0.98],
        sun: Vec3::new(-0.35, 1.0, 0.45),
        sun_color: [0.62, 0.7, 0.92],
        haze: [0.32, 0.36, 0.52, 0.12],
        ground_material: Material::Plain,
        fog: [160.0, 520.0],
        grade: Grade {
            gain: [1.02, 1.0, 1.06],
            saturation: 1.1,
            contrast: 1.06,
            shadows: [0.86, 0.9, 1.08],
            ..Grade::NONE
        },
        // The facade counts storeys up a building, and buildings stand
        // at their own, flatter scale.
        metres_per_unit: 1.0 / game::streets::RISE_SCALE,
    }
}

/// Christmas Eve in the living room: a warm lamplit ceiling for a sky, a
/// plank floor, a low golden overhead light, and a cosy grade with deep,
/// slightly blue shadows.
fn room() -> Environment {
    Environment {
        // Ambient light mixes sky and ground; cool skylight over warm floor bounce.
        sky: [0.52, 0.56, 0.69],
        ground: [0.56, 0.4, 0.32],
        // Near overhead, so 40 u walls do not shade the whole floor.
        sun: Vec3::new(0.25, 1.0, -0.14),
        sun_color: [1.0, 0.84, 0.62],
        haze: [0.9, 0.7, 0.5, 0.08],
        ground_material: Material::Wood,
        fog: [150.0, 320.0],
        grade: Grade {
            gain: [1.0, 0.98, 0.96],
            saturation: 1.02,
            contrast: 1.05,
            shadows: [0.89, 0.96, 1.1],
            rim: [0.54, 0.78, 1.0, 0.42],
            vignette: 0.18,
            bloom: 0.025,
            ..Grade::NONE
        },
        // The room is built 10 u to the metre, so bricks, grain, and
        // weave are drawn the size they would be in a real room.
        metres_per_unit: 0.1,
    }
}

pub(crate) fn material(m: game::Material) -> Material {
    match m {
        game::Material::Plain => Material::Plain,
        game::Material::Wood => Material::Wood,
        game::Material::Plaster => Material::Plaster,
        game::Material::Concrete => Material::Concrete,
        game::Material::Tile => Material::Tile,
        game::Material::Fabric => Material::Fabric,
        game::Material::Metal => Material::Metal,
        game::Material::Brick => Material::Brick,
        game::Material::Foliage => Material::Foliage,
        game::Material::Bark => Material::Bark,
        game::Material::Stone => Material::Stone,
        game::Material::Glow => Material::Glow,
        game::Material::Festive | game::Material::Waterfront => Material::Plaster,
    }
}

/// Owned instances, figures, and wedges, so a frame can borrow them as a
/// `SceneDraw`.
#[derive(Clone, Debug)]
pub struct Scene {
    pub instances: Vec<Instance>,
    pub models: Vec<Placed>,
    pub figures: Vec<Figure>,
    pub wedges: Vec<Wedge>,
    pub veils: Vec<Veil>,
    pub lights: Vec<PointLight>,
    pub env: Environment,
    /// The clock water ripples by, in seconds.
    pub seconds: f32,
}

impl Scene {
    pub fn draw(&self) -> SceneDraw<'_> {
        SceneDraw {
            instances: &self.instances,
            models: &self.models,
            figures: &self.figures,
            wedges: &self.wedges,
            veils: &self.veils,
            lights: &self.lights,
            env: self.env,
            seconds: self.seconds,
        }
    }
}

/// Every avatar in `view`: yours, predicted, then everyone else.
pub fn avatars(view: &ViewState<'_>) -> Vec<AvatarView> {
    view.me.iter().chain(&view.others).copied().collect()
}

/// `world` with `avatars` standing in it, each mid-stride as `gaits` has
/// it, except `hidden`'s figure. Frozen hiders stand in ice.
pub fn scene(
    world: &World,
    avatars: &[AvatarView],
    hidden: Option<PlayerId>,
    gaits: &Gaits,
) -> Scene {
    let mut instances: Vec<Instance> = Vec::with_capacity(world.props.len() * 8);
    let mut models = Vec::new();
    if world.setting == Setting::Harbour {
        models.push(Placed::new(
            art::Model::Sydney,
            Vec3::Y * 0.04,
            0.0,
            Vec3::splat(game::streets::STREETS_SCALE),
        ));
    }
    for p in &world.props {
        scenery::prop(p, &mut instances, &mut models);
    }
    let mut wedges = Vec::new();
    for d in &world.pads {
        let at = Vec3::new(d.center.x, d.y, d.center.y);
        scenery::pad(at, d.radius, PAD, &mut instances);
        wedges.extend(pad_rings(at, d.radius, gaits.at_ms()));
    }
    let mut figures = Vec::new();
    let mut veils = Vec::new();
    for a in avatars {
        let feet = feet(a.body);
        if hidden != Some(a.id) {
            let d = costume::dress_banked(a, feet, gaits.pose(a.id), gaits.bank(a.id));
            instances.extend(d.instances);
            figures.extend(d.figures);
            veils.extend(d.veils);
            wedges.extend(d.wedges);
        }
    }
    Scene {
        instances,
        models,
        figures,
        wedges,
        veils,
        lights: scenery::lights(world),
        env: environment(world.setting),
        // Wrapped, so f32 keeps sub-frame precision in a long session.
        seconds: (gaits.at_ms() / 1000.0 % 3600.0) as f32,
    }
}

/// Translucent rings rising off a pad at `at` and fading as they go.
fn pad_rings(at: Vec3, radius: f32, now_ms: f64) -> impl Iterator<Item = Wedge> {
    (0..PAD_RINGS).map(move |i| {
        let t = ((now_ms / RING_MS + i as f64 / PAD_RINGS as f64).fract()) as f32;
        let [r, g, b] = PAD;
        Wedge {
            center: at + Vec3::Y * (0.05 + t * RING_RISE),
            yaw: 0.0,
            half_angle: std::f32::consts::PI,
            radius: radius * (1.0 - 0.3 * t),
            color: [r, g, b, 0.45 * (1.0 - t)],
        }
    })
}

/// Where the camera sits in `setting`, as (pitch, distance): following
/// you, then watching someone else. In the room it is close behind; in the
/// streets it rides behind you, a little higher and farther back, looking
/// over the ordinary blocks as a giant among them sees.
fn framing(setting: Setting) -> [(f32, f32); 2] {
    match setting {
        Setting::Indoors => [(0.35, 4.5), (0.6, 9.0)],
        Setting::Outdoors | Setting::Harbour => [(0.45, 6.0), (0.7, 11.0)],
    }
}

/// Third person behind `body` in `setting`, looking along `yaw`.
pub fn follow(setting: Setting, body: Body, yaw: f32) -> FollowCamera {
    let (pitch, distance) = framing(setting)[0];
    FollowCamera {
        pitch,
        distance,
        ..FollowCamera::new(feet(body), yaw)
    }
}

/// A spectator's camera: higher and further back than `follow`, circling
/// `body` at `yaw`.
pub fn orbit(setting: Setting, body: Body, yaw: f32) -> FollowCamera {
    let (pitch, distance) = framing(setting)[1];
    FollowCamera {
        pitch,
        distance,
        ..FollowCamera::new(feet(body), yaw)
    }
}

/// How far back `cam` can sit without a solid between the eye and the
/// watched avatar.
pub fn free_distance(world: &World, cam: &FollowCamera) -> f32 {
    cam.free_distance(|from, to| {
        let g = |v: Vec3| game::Vec3::new(v.x, v.y, v.z);
        world.ray_hit(g(from), g(to)).unwrap_or(f32::INFINITY)
    })
}

/// `cam` as far back as `world` lets it, with no easing.
pub fn clipped(world: &World, cam: FollowCamera, aspect: f32) -> View {
    cam.view_at(free_distance(world, &cam), aspect)
}

/// How long the eye takes to get about two thirds of the way back out after
/// a wall stops pulling it in.
const EASE_OUT_MS: f64 = 350.0;

/// The eye's distance from the followed avatar across frames. A wall pulls
/// it in at once, so the eye never sees through it; once the way clears it
/// eases back out, so passing a pole does not make it pop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Zoom {
    pub distance: f32,
    at_ms: f64,
}

impl Zoom {
    /// This frame's distance, given `free_distance` now.
    pub fn next(prev: Option<Zoom>, free: f32, now_ms: f64) -> Zoom {
        let distance = match prev {
            Some(z) if z.distance < free => {
                let dt = (now_ms - z.at_ms).max(0.0);
                let k = 1.0 - (-dt / EASE_OUT_MS).exp() as f32;
                z.distance + (free - z.distance) * k
            }
            _ => free,
        };
        Zoom {
            distance,
            at_ms: now_ms,
        }
    }
}

/// What `cam` sees at `zoom`'s distance. `own` is your avatar when `cam`
/// follows it, left out when the eye is too close to it.
pub fn shot(
    world: &World,
    avatars: &[AvatarView],
    cam: &FollowCamera,
    zoom: Zoom,
    own: Option<PlayerId>,
    aspect: f32,
    gaits: &Gaits,
) -> (View, Scene) {
    let hidden = own.filter(|_| zoom.distance < lightrender::camera::CLOSE);
    (
        cam.view_at(zoom.distance, aspect),
        scene(world, avatars, hidden, gaits),
    )
}

/// The house the lobby shows behind its panel, the same every time.
pub const BACKDROP_SEED: u64 = 25;

/// The lobby's preview of `map`, the same every time it is shown.
pub fn backdrop_world(map: game::MapChoice) -> World {
    World::for_map(map, BACKDROP_SEED, game::DEFAULT_HOUSES)
}

/// Half the living room's width, the backdrop's yardstick.
const ROOM_HALF: f32 = 60.0;

/// How much farther off the lobby's camera sits in `world` than in the
/// living room, so a street map is seen whole rather than one block of it.
fn backdrop_reach(world: &World) -> f32 {
    let span = world.bounds.max - world.bounds.min;
    (span.x.max(span.y) / (2.0 * ROOM_HALF)).max(1.0).sqrt()
}

/// Santa's sleigh circling the tree `reach` times as far out as in the
/// living room while the lobby waits, `now_ms` into the circuit.
pub fn circling_santa(now_ms: f64, reach: f32) -> AvatarView {
    let a = (now_ms / 1000.0 * 0.3 / f64::from(reach) % std::f64::consts::TAU) as f32;
    let (sin, cos) = a.sin_cos();
    AvatarView {
        id: PlayerId(0),
        body: Body {
            pos: Vec2::new(cos, sin) * 15.0 * reach,
            yaw: (-sin).atan2(cos),
            y: 13.0 + (a * 3.0).sin(),
            vy: 0.0,
        },
        role: Role::Seeker,
        status: Status::Active,
        control: game::Control::Human,
        costume: game::Costume::Gingerbread,
    }
}

/// The lobby's backdrop: `world` seen from a camera turning slowly round
/// the tree, Santa flying circuits about it.
pub fn backdrop(
    world: &World,
    now_ms: f64,
    gaits: &mut Gaits,
) -> (lightrender::OrbitCamera, Scene) {
    let reach = backdrop_reach(world);
    let santa = circling_santa(now_ms, reach);
    gaits.update(&[santa], now_ms);
    let mut cam = lightrender::OrbitCamera::new(Vec3::new(0.0, 9.0, 0.0));
    cam.yaw = (now_ms / 20000.0 % std::f64::consts::TAU) as f32;
    cam.pitch = 0.32 + 0.1 * (reach - 1.0).min(1.0);
    cam.distance = 42.0 * reach;
    if world.setting == Setting::Indoors {
        cam.distance = 49.0;
    }
    let mut scene = scene(world, &[santa], None, gaits);
    scene.wedges.clear();
    // Seen from farther off, the fog starts farther off too.
    scene.env.fog = scene.env.fog.map(|f| f + cam.distance - 42.0);
    (cam, scene)
}

#[cfg(test)]
mod tests {
    use game::{Body, Control, Prop};
    use lightrender::Shape;

    use super::*;

    #[test]
    fn the_lobby_previews_the_chosen_map_from_far_enough_to_see_it() {
        art::installed();
        let mut gaits = Gaits::default();
        let room = backdrop_world(game::MapChoice::Room);
        assert_eq!(room.setting, Setting::Indoors);
        let (near, _) = backdrop(&room, 0.0, &mut gaits);
        for l in game::Landmark::ALL {
            assert_ne!(
                backdrop_world(game::MapChoice::Streets(l)).setting,
                Setting::Indoors,
                "{l:?}"
            );
        }
        let sydney = backdrop_world(game::MapChoice::Streets(game::Landmark::Sydney));
        let (far, _) = backdrop(&sydney, 0.0, &mut gaits);
        assert!(
            far.distance > near.distance,
            "{} vs {}",
            far.distance,
            near.distance
        );
    }

    fn avatar(id: u32, role: Role, status: Status, pos: Vec2) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos,
                yaw: 0.5,
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            costume: game::Costume::of(PlayerId(id)),
        }
    }

    fn centre(i: &Instance) -> Vec3 {
        i.model.transform_point3(Vec3::ZERO)
    }

    #[test]
    fn props_become_instances_with_their_colour_material_and_place() {
        let mut world = World::open();
        world.props.push(Prop {
            shape: game::Shape::Cylinder,
            center: game::Vec3::new(1.0, 2.0, 3.0),
            size: game::Vec3::new(0.5, 4.0, 0.5),
            color: [255, 0, 51],
            material: game::Material::Wood,
            yaw: 0.0,
        });
        let s = scene(&world, &[], None, &Gaits::default());
        assert_eq!(s.instances.len(), 1);
        let i = s.instances[0];
        assert_eq!(i.shape, Shape::Cylinder);
        assert_eq!(i.color, [1.0, 0.0, 0.2]);
        assert_eq!(i.material, Material::Wood);
        assert!(centre(&i).abs_diff_eq(Vec3::new(1.0, 2.0, 3.0), 1e-6));
        assert!(s.wedges.is_empty());
    }

    #[test]
    fn pads_glow_and_send_up_rings_that_fade_as_they_rise() {
        let mut world = World::open();
        world.pads.push(game::Pad {
            center: Vec2::new(3.0, -2.0),
            radius: 0.7,
            y: 1.5,
            boost: 10.0,
        });
        let mut gaits = Gaits::default();
        gaits.update(&[], 400.0);
        let s = scene(&world, &[], None, &gaits);
        assert!(
            s.instances
                .iter()
                .any(|i| i.material == Material::Glow && i.color == PAD),
            "it glows"
        );
        assert_eq!(s.wedges.len(), PAD_RINGS);
        let mut rings = s.wedges.clone();
        rings.sort_by(|a, b| a.center.y.total_cmp(&b.center.y));
        assert!(rings.iter().all(|w| w.center.y > 1.5), "above the pad");
        assert!(
            rings.windows(2).all(|w| w[0].color[3] > w[1].color[3]),
            "higher rings are fainter"
        );
        gaits.update(&[], 700.0);
        let later = scene(&world, &[], None, &gaits);
        assert_ne!(later.wedges[0].center.y, s.wedges[0].center.y, "they move");
    }

    #[test]
    fn santa_rides_a_reindeer_sleigh_and_casts_no_catch_wedge() {
        art::installed();
        art::installed();
        let world = World::open();
        let seeker = avatar(1, Role::Seeker, Status::Active, Vec2::new(2.0, -1.0));
        let s = scene(&world, &[seeker], None, &Gaits::default());

        let deer = s.figures.iter().filter(|f| f.character == Character::Stag);
        assert_eq!(deer.count(), 2, "two reindeer");
        assert!(
            s.instances
                .iter()
                .any(|i| i.color == [0.93, 0.33, 0.23] && i.model.w_axis.y > 1.),
            "Santa's nose above the sleigh"
        );
        assert!(
            s.instances
                .iter()
                .any(|i| i.material == Material::Glow && i.color[0] > 0.9 && i.color[1] < 0.2),
            "a red nose glows"
        );

        assert!(s.wedges.is_empty(), "no red scan area in front of Santa");
    }

    #[test]
    fn ornaments_and_the_like_are_shapes_and_elves_are_figures() {
        art::installed();
        art::installed();
        let world = World::open();
        let ornament = avatar(2, Role::Hider, Status::Active, Vec2::new(5.0, 5.0));
        let s = scene(&world, &[ornament], None, &Gaits::default());
        assert!(s.figures.is_empty());
        assert!(!s.instances.is_empty());
        let elf = avatar(ELF, Role::Hider, Status::Active, Vec2::new(5.0, 5.0));
        let s = scene(&world, &[elf], None, &Gaits::default());
        assert_eq!(s.figures.len(), 1);
        assert_eq!(s.figures[0].feet, Vec3::new(5.0, 0.0, 5.0));
    }

    #[test]
    fn frozen_hiders_stand_in_ice() {
        art::installed();
        art::installed();
        let world = World::open();
        let frozen = avatar(ELF, Role::Hider, Status::Frozen, Vec2::new(5.0, 5.0));
        let s = scene(&world, &[frozen], None, &Gaits::default());
        assert_eq!(s.figures.len(), 1);
        assert_ne!(s.figures[0].paint.top, costume_green());
        assert!(!s.veils.is_empty(), "in a shell of ice");
    }

    /// The id that hides as an elf.
    const ELF: u32 = 5;

    fn costume_green() -> [f32; 3] {
        let elf = avatar(ELF, Role::Hider, Status::Active, Vec2::ZERO);
        costume::dress(&elf, Vec3::ZERO, Default::default()).figures[0]
            .paint
            .top
    }

    #[test]
    fn a_jumping_avatar_is_drawn_and_followed_at_its_height() {
        art::installed();
        art::installed();
        let world = World::open();
        let mut a = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        a.body.y = 2.0;
        let s = scene(&world, &[a], None, &Gaits::default());
        assert!(s.figures.iter().all(|f| f.feet.y >= 2.0), "drawn at y = 2");
        let cam = follow(Setting::Indoors, a.body, 0.0);
        assert_eq!(cam.target.y, 2.0);
    }

    #[test]
    fn the_avatar_figure_is_as_tall_as_the_physics_body() {
        assert_eq!(lightrender::AVATAR_HEIGHT, game::physics::HEIGHT);
    }

    #[test]
    fn in_the_streets_the_camera_rides_behind_and_over_the_blocks() {
        let me = Body::default();
        for (room, street) in [
            (
                follow(Setting::Indoors, me, 0.0),
                follow(Setting::Outdoors, me, 0.0),
            ),
            (
                orbit(Setting::Indoors, me, 0.0),
                orbit(Setting::Outdoors, me, 0.0),
            ),
        ] {
            let (room, street) = (room.view(1.6).eye, street.view(1.6).eye);
            assert!(street.y > room.y + 1.0, "higher: {street} over {room}");
            assert!(
                street.length() > room.length(),
                "farther off: {street} past {room}"
            );
            assert!(
                street.y > game::physics::HEIGHT * 3.0,
                "over the blocks: {street}"
            );
        }
    }

    #[test]
    fn the_follow_camera_stays_on_the_near_side_of_a_wall() {
        let mut world = World::generate(3);
        world.solids.clear();
        let open = clipped(&world, follow(Setting::Indoors, Body::default(), 0.0), 1.5);
        world.solids.push(game::Solid {
            shape: game::Footprint::Aabb(game::Aabb2::centered(
                Vec2::new(0.0, -2.0),
                Vec2::new(5.0, 0.2),
            )),
            height: 3.0,
            base: 0.0,
        });
        let walled = clipped(&world, follow(Setting::Indoors, Body::default(), 0.0), 1.5);
        assert!(open.eye.z < -2.5, "behind the avatar: {}", open.eye);
        assert!(
            walled.eye.z > -1.8,
            "pulled in front of the wall: {}",
            walled.eye
        );
    }

    /// Your avatar's head as a share of the screen height: its projected
    /// radius. None when it is not drawn.
    /// How much of the screen's height the first figure's head fills, as a
    /// ball 0.2 across just under the top of the figure, if one is drawn.
    fn head_size(view: &View, scene: &Scene) -> Option<f32> {
        let figure = scene.figures.first()?;
        let radius = 0.1;
        let skull = figure.feet + Vec3::Y * (lightrender::AVATAR_HEIGHT - radius);
        let dist = skull.distance(view.eye);
        if dist <= radius {
            return Some(f32::INFINITY);
        }
        let angle = (radius / dist).asin();
        Some(angle.tan() / (lightrender::camera::FOV_Y / 2.0).tan() / 2.0)
    }

    fn backed_against_a_wall(gap: f32) -> World {
        let mut world = World::generate(3);
        world.solids.clear();
        world.props.clear();
        world.pads.clear();
        world.solids.push(game::Solid {
            shape: game::Footprint::Aabb(game::Aabb2::centered(
                Vec2::new(0.0, -gap - 0.5),
                Vec2::new(6.0, 0.5),
            )),
            height: 12.0,
            base: 0.0,
        });
        world
    }

    #[test]
    fn backed_against_a_wall_your_own_head_never_fills_the_view() {
        art::installed();
        art::installed();
        let mut me = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        me.body.yaw = 0.0;
        let cam = follow(Setting::Indoors, me.body, 0.0);
        let mut drawn_at = Vec::new();
        for gap in [0.3, 0.6, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0] {
            let world = backed_against_a_wall(gap);
            let zoom = Zoom::next(None, free_distance(&world, &cam), 0.0);
            let (view, scene) = shot(
                &world,
                &[me],
                &cam,
                zoom,
                Some(me.id),
                1.6,
                &Gaits::default(),
            );
            assert!(view.eye.z > -gap, "gap {gap}: eye {} in the wall", view.eye);
            if let Some(size) = head_size(&view, &scene) {
                assert!(size < 0.1, "gap {gap}: head is {size} of the screen");
                drawn_at.push(gap);
            }
        }
        assert!(
            drawn_at.contains(&6.0),
            "with room behind you, you are drawn"
        );
    }

    #[test]
    fn the_eye_snaps_in_at_once_and_eases_back_out() {
        let z = Zoom::next(None, 4.5, 0.0);
        let z = Zoom::next(Some(z), 0.8, 16.0);
        assert_eq!(z.distance, 0.8, "never lags behind a wall");
        let z = Zoom::next(Some(z), 4.5, 32.0);
        assert!(z.distance > 0.8 && z.distance < 1.2, "{}", z.distance);
        let z = Zoom::next(Some(z), 4.5, 1500.0);
        assert!(z.distance > 4.4, "{}", z.distance);
    }

    #[test]
    fn every_distance_the_eye_eases_out_through_is_clear_of_walls() {
        let g = |v: Vec3| game::Vec3::new(v.x, v.y, v.z);
        let cam = follow(Setting::Indoors, Body::default(), 0.0);
        for height in [0.9, 1.3, 1.6, 2.5] {
            for gap in [0.2, 0.3, 0.5, 0.8, 1.5] {
                let mut world = backed_against_a_wall(gap);
                world.solids[0].height = height;
                let free = free_distance(&world, &cam);
                let blocked = (1..)
                    .map(|i| i as f32 * 0.02)
                    .take_while(|&d| d < free)
                    .find(|&d| {
                        world
                            .ray_hit(g(cam.pivot()), g(cam.view_at(d, 1.0).eye))
                            .is_some()
                    });
                assert_eq!(blocked, None, "{height} tall, {gap} behind, free to {free}");
            }
        }
    }
}
