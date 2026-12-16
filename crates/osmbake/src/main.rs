//! Bakes the streets round a landmark from OpenStreetMap into
//! `crates/game/maps/<slug>.bin`, which the game embeds.
//!
//! ```sh
//! cargo run -p osmbake -- union-square      # or rockefeller, or all
//! ```
//!
//! It asks the Overpass API for the buildings, streets, parks, plazas,
//! water, coastline, car parks, street trees, and famous sights round the
//! landmark, projects them flat in metres round it, turns the map so the
//! street grid runs along the axes, drops whatever stands in the tree's
//! clearing, simplifies the lines, and fills the sea the coastline bounds.
//! What it keeps reaches `SKYLINE` times past the landmark's play square.
//! Map data © OpenStreetMap contributors (ODbL).

use std::collections::BTreeMap;
use std::error::Error;
use std::f64::consts::PI;
use std::path::PathBuf;

use game::Landmark;
use game::Vec2;
use game::streets::{
    Area, Building, Class, Ground, Icon, MAX_POINTS, MAX_STOREY_HEIGHT, MAX_STREETS_REACH, Road,
    Sight, Streets, Use,
};
use serde_json::Value;

const OVERPASS: &str = "https://overpass-api.de/api/interpreter";
/// The square kept is this many times the play square: the play area and
/// a skyline round it.
const SKYLINE: f32 = 1.4;
/// The box fetched reaches this far past the kept square, so its corners
/// are covered however the map turns.
const FETCH: f32 = 1.42;
/// An arch bridge is drawn as itself only over this much water, in
/// metres; smaller ones are left out.
const LEAST_ARCH: f32 = 100.0;
/// No two street trees kept stand nearer than this, in metres.
const TREE_GAP: f32 = 20.0;
/// The sea is filled in cells this many metres a side.
const SEA_CELL: f32 = 8.0;
/// Nothing but streets stands nearer the tree than this.
const CLEARING: f32 = 24.0;
/// Lines are simplified to within this, in metres.
const TOLERANCE: f32 = 0.5;
const STOREY: f32 = 3.2;
const DEFAULT_HEIGHT: f32 = 9.0;
const EARTH: f64 = 6_371_000.0;

fn main() -> Result<(), Box<dyn Error>> {
    let arg = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let picks: Vec<Landmark> = if arg == "all" {
        Landmark::ALL.to_vec()
    } else {
        let one = Landmark::ALL
            .into_iter()
            .find(|l| l.slug() == arg)
            .ok_or_else(|| format!("no landmark {arg}; try one of {:?}", slugs()))?;
        vec![one]
    };
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../game/maps");
    for landmark in picks {
        let json = fetch(landmark)?;
        let streets = bake(landmark, &json)?;
        let bytes = streets.encode();
        let path = out.join(format!("{}.bin", landmark.slug()));
        std::fs::write(&path, &bytes)?;
        let summary = serde_json::json!({
            "name": streets.name,
            "lat_lon": landmark.lat_lon(),
            "buildings": streets.buildings.len(),
            "roads": streets.roads.len(),
            "areas": streets.areas.len(),
            "icons": streets.icons.len(),
            "play": streets.play,
            "trees": streets.trees.len(),
            "bytes": bytes.len(),
            "attribution": "© OpenStreetMap contributors, ODbL",
        });
        std::fs::write(
            out.join(format!("{}.json", landmark.slug())),
            serde_json::to_string_pretty(&summary)? + "\n",
        )?;
        println!("{}: {summary}", path.display());
    }
    Ok(())
}

fn slugs() -> Vec<&'static str> {
    Landmark::ALL.iter().map(|l| l.slug()).collect()
}

fn fetch(landmark: Landmark) -> Result<Value, Box<dyn Error>> {
    let (lat, lon) = landmark.lat_lon();
    let reach = f64::from(keep(landmark) * FETCH);
    let dlat = (reach / EARTH).to_degrees();
    let dlon = dlat / (lat * PI / 180.0).cos();
    let around = format!(
        "({},{},{},{})",
        lat - dlat,
        lon - dlon,
        lat + dlat,
        lon + dlon
    );
    // Tower sections in the CBD are often mapped separately from the
    // street-level building.
    let towers = if landmark == Landmark::Sydney {
        r#"way["building:part"](-33.874,151.195,-33.854,151.224);"#
    } else {
        ""
    };
    let query = format!(
        "[out:json][timeout:180][maxsize:536870912];(\
         way[building]{around};relation[building]{around};{towers}\
         way[highway]{around};\
         way[leisure~\"^(park|garden)$\"]{around};way[landuse~\"^(grass|village_green)$\"]{around};\
         way[place=square]{around};way[\"area:highway\"]{around};\
         way[highway=pedestrian][area=yes]{around};\
         way[natural=water]{around};way[amenity=parking]{around};\
         relation[natural=water]{around};\
         nwr[man_made=bridge][\"bridge:structure\"=arch]{around};\
         node[natural=tree]{around};\
         );out geom;"
    );
    // Overpass turns busy callers away; wait and ask again a few times.
    let mut wait = 15;
    loop {
        match ureq::post(OVERPASS)
            .set("User-Agent", "lightandxmas-osmbake/0.1")
            .send_form(&[("data", &query)])
        {
            Ok(r) => return Ok(serde_json::from_reader(r.into_reader())?),
            Err(ureq::Error::Status(code, _)) if (code == 429 || code >= 500) && wait <= 120 => {
                eprintln!("overpass said {code}; trying again in {wait}s");
                std::thread::sleep(std::time::Duration::from_secs(wait));
                wait *= 2;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Lat/lon to metres east and north of the landmark.
struct Projection {
    lat: f64,
    lon: f64,
    cos: f64,
}

impl Projection {
    fn new((lat, lon): (f64, f64)) -> Projection {
        Projection {
            lat,
            lon,
            cos: (lat * PI / 180.0).cos(),
        }
    }

    fn metres(&self, lat: f64, lon: f64) -> (f32, f32) {
        let east = (lon - self.lon) * PI / 180.0 * EARTH * self.cos;
        let north = (lat - self.lat) * PI / 180.0 * EARTH;
        (east as f32, north as f32)
    }
}

/// Half the side of the square kept round `landmark`, in metres.
fn keep(landmark: Landmark) -> f32 {
    (landmark.play() * SKYLINE).min(MAX_STREETS_REACH - 1.0)
}

/// Sights known by their Wikidata id, drawn as themselves.
const SIGHTS: [(&str, Sight); 1] = [("Q45178", Sight::OperaHouse)];

/// A feature before the map is turned: east/north points.
enum Raw {
    Building(Vec<(f32, f32)>, f32, Use),
    Road(Vec<(f32, f32)>, Class),
    Area(Vec<(f32, f32)>, Ground),
    Tree((f32, f32)),
    /// A body of water drawn as a multipolygon, too big to keep as an
    /// outline: its rings' pieces, in no order.
    Water(Vec<Vec<(f32, f32)>>),
    /// A sight's outline, its rings run together.
    Sight(Vec<(f32, f32)>, Sight),
}

fn bake(landmark: Landmark, json: &Value) -> Result<Streets, Box<dyn Error>> {
    let proj = Projection::new(landmark.lat_lon());
    let elements = json["elements"].as_array().ok_or("no elements")?;
    let mut raw = Vec::new();
    let mut parts = Vec::new();
    for e in elements {
        let tags = e["tags"].as_object().cloned().unwrap_or_default();
        let tag = |k: &str| tags.get(k).and_then(Value::as_str).unwrap_or("");
        let line = |geometry: &Value| -> Vec<(f32, f32)> {
            geometry
                .as_array()
                .map(|g| {
                    g.iter()
                        .filter_map(|p| Some(proj.metres(p["lat"].as_f64()?, p["lon"].as_f64()?)))
                        .collect()
                })
                .unwrap_or_default()
        };
        let sight = SIGHTS
            .iter()
            .find(|(id, _)| tag("wikidata") == *id)
            .map(|&(_, s)| s)
            .or(
                (tag("man_made") == "bridge" && tag("bridge:structure") == "arch")
                    .then_some(Sight::ArchBridge),
            );
        if let Some(sight) = sight {
            let mut pts = line(&e["geometry"]);
            for m in e["members"].as_array().into_iter().flatten() {
                pts.extend(line(&m["geometry"]));
            }
            raw.push(Raw::Sight(pts, sight));
            continue;
        }
        match e["type"].as_str() {
            Some("node") if tag("natural") == "tree" => {
                if let (Some(lat), Some(lon)) = (e["lat"].as_f64(), e["lon"].as_f64()) {
                    raw.push(Raw::Tree(proj.metres(lat, lon)));
                }
            }
            Some("way") => {
                let pts = line(&e["geometry"]);
                if !tag("building").is_empty() {
                    if tag("location") != "underground" && tag("layer") != "-1" {
                        // The parent outlines include the podium. Keep it
                        // at the height where the narrower sections begin.
                        let h = match (landmark, e["id"].as_u64()) {
                            (Landmark::Sydney, Some(335687879)) => 10.0, // Gateway
                            (Landmark::Sydney, Some(312373859)) => 24.0, // Quay Quarter
                            _ => height(&tags),
                        };
                        raw.push(Raw::Building(pts, h, usage(&tags)));
                    }
                } else if landmark == Landmark::Sydney && !matches!(tag("building:part"), "" | "no")
                {
                    let h = height(&tags);
                    let base = number(&tags, "min_height")
                        .or_else(|| number(&tags, "building:min_level").map(|l| l * STOREY))
                        .unwrap_or(0.0)
                        .round();
                    // South of the plaza only, leaving the bridge pylons to
                    // the bridge model. One Circular Quay repeats the same
                    // 198 m walls on both the building and its eastern part.
                    if pts.first().is_some_and(|&(_, north)| north < 0.0)
                        && e["id"] != 544255599
                        && h >= 48.0
                        && base < h
                        && tag("location") != "underground"
                    {
                        parts.push(Raw::Building(pts, h, Use::TowerPart { base: base as u16 }));
                    }
                } else if let Some(kind) = ground(&tags) {
                    raw.push(Raw::Area(pts, kind));
                } else if let Some(class) = class(&tags) {
                    raw.push(Raw::Road(pts, class));
                }
            }
            Some("relation") if tag("natural") == "water" => {
                let pieces = e["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|m| m["type"].as_str() == Some("way"))
                    .map(|m| line(&m["geometry"]))
                    .collect();
                raw.push(Raw::Water(pieces));
            }
            Some("relation") if !tag("building").is_empty() => {
                // A building drawn as a multipolygon: its outer rings.
                for m in e["members"].as_array().into_iter().flatten() {
                    if m["role"].as_str() == Some("outer") {
                        raw.push(Raw::Building(
                            line(&m["geometry"]),
                            height(&tags),
                            usage(&tags),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    let turn = grid_angle(&raw);
    raw.extend(parts);
    let (c, s) = (turn.cos(), turn.sin());
    // Turned by -turn, and north flipped to Y south.
    let at = |(e, n): (f32, f32)| Vec2::new(e * c + n * s, -(-e * s + n * c));
    let reach = keep(landmark);
    let kept = |p: &Vec2| p.x.abs() < reach && p.y.abs() < reach;
    let clamp = |p: Vec2| {
        let r = MAX_STREETS_REACH - 1.0;
        Vec2::new(p.x.clamp(-r, r), p.y.clamp(-r, r))
    };
    let ring = |pts: &[(f32, f32)]| -> Option<Vec<Vec2>> {
        let mut ps: Vec<Vec2> = pts.iter().map(|&p| at(p)).collect();
        if ps.len() > 1 && ps.first() == ps.last() {
            ps.pop();
        }
        let ps = simplify(&ps, true);
        let inside = ps.iter().any(kept);
        (ps.len() >= 3 && ps.len() <= MAX_POINTS && inside)
            .then(|| ps.into_iter().map(clamp).collect())
    };
    let clear = |ps: &[Vec2]| ps.iter().all(|p| p.length() > CLEARING);
    let mut streets = Streets {
        name: landmark.name().into(),
        play: landmark.play(),
        buildings: Vec::new(),
        roads: Vec::new(),
        areas: Vec::new(),
        trees: Vec::new(),
        icons: Vec::new(),
    };
    let sea = Sea::fill(&raw, reach, &at);
    for rect in sea.rects() {
        let outline = vec![
            Vec2::new(rect.0.x, rect.0.y),
            Vec2::new(rect.1.x, rect.0.y),
            Vec2::new(rect.1.x, rect.1.y),
            Vec2::new(rect.0.x, rect.1.y),
        ];
        streets.areas.push(Area {
            outline,
            kind: Ground::Water,
        });
    }
    for r in raw {
        match r {
            Raw::Water(_) => {}
            Raw::Sight(pts, sight) => {
                let ps: Vec<Vec2> = pts.iter().map(|&p| at(p)).collect();
                let ends = axis(&ps).and_then(|(a, b)| match sight {
                    Sight::ArchBridge => sea.crossing(a, b),
                    Sight::OperaHouse => Some((a, b)),
                });
                if let Some((a, b)) = ends.filter(|(a, b)| kept(a) || kept(b)) {
                    streets.icons.push(Icon {
                        sight,
                        a: clamp(a),
                        b: clamp(b),
                    });
                }
            }
            Raw::Building(pts, height, kind) => {
                if let Some(outline) = ring(&pts).filter(|o| clear(o) && !holds_origin(o)) {
                    streets.buildings.push(Building {
                        outline,
                        height,
                        kind,
                    });
                }
            }
            Raw::Area(pts, kind) => {
                if let Some(outline) = ring(&pts) {
                    streets.areas.push(Area { outline, kind });
                }
            }
            Raw::Road(pts, class) => {
                let ps: Vec<Vec2> = pts.iter().map(|&p| at(p)).collect();
                let ps = simplify(&ps, false);
                // Long roads in pieces, so no line runs past the cap.
                for piece in ps.windows(2).filter(|w| w.iter().any(kept)) {
                    let line: Vec<Vec2> = piece.iter().copied().map(clamp).collect();
                    match streets.roads.last_mut() {
                        Some(last)
                            if last.class == class
                                && last.line.last() == line.first()
                                && last.line.len() < MAX_POINTS =>
                        {
                            last.line.push(line[1]);
                        }
                        _ => streets.roads.push(Road { line, class }),
                    }
                }
            }
            Raw::Tree(p) => {
                // Only in play, and no two too close.
                let p = at(p);
                let play = landmark.play();
                if p.x.abs() < play
                    && p.y.abs() < play
                    && p.length() > CLEARING
                    && streets.trees.iter().all(|t| t.distance(p) > TREE_GAP)
                {
                    streets.trees.push(p);
                }
            }
        }
    }
    // Encoding then decoding holds the map to the game's own caps.
    let bytes = streets.encode();
    Streets::decode(&bytes).map_err(|e| {
        format!(
            "baked map refused: {e:?}: {} buildings, {} roads, {} areas, {} trees, {} icons, {} bytes",
            streets.buildings.len(),
            streets.roads.len(),
            streets.areas.len(),
            streets.trees.len(),
            streets.icons.len(),
            bytes.len(),
        )
        .into()
    })
}

/// The turn, in radians, that brings the longest run of building walls
/// onto the axes.
fn grid_angle(raw: &[Raw]) -> f32 {
    let mut bins: BTreeMap<i32, f32> = BTreeMap::new();
    for r in raw {
        let Raw::Building(pts, ..) = r else { continue };
        for w in pts.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = (dx * dx + dy * dy).sqrt();
            let deg = dy.atan2(dx).to_degrees().rem_euclid(90.0);
            *bins.entry(deg.round() as i32 % 90).or_default() += len;
        }
    }
    // Smooth over a degree each way, round the 90° wrap.
    let at = |d: i32| bins.get(&d.rem_euclid(90)).copied().unwrap_or(0.0);
    let best = (0..90)
        .max_by(|&a, &b| {
            let w = |d: i32| at(d - 1) + at(d) + at(d + 1);
            w(a).total_cmp(&w(b))
        })
        .unwrap_or(0);
    let deg = if best > 45 { best - 90 } else { best };
    (deg as f32).to_radians()
}

/// The two points of `ps` farthest apart: a long shape's axis.
fn axis(ps: &[Vec2]) -> Option<(Vec2, Vec2)> {
    let mut best: Option<(Vec2, Vec2)> = None;
    for (i, &a) in ps.iter().enumerate() {
        for &b in &ps[i + 1..] {
            if best.is_none_or(|(x, y)| a.distance(b) > x.distance(y)) {
                best = Some((a, b));
            }
        }
    }
    best
}

/// The sea within the kept square, as a grid of `SEA_CELL` cells: the
/// coast walls it off, and it floods out from just right of each stretch
/// of coast, which is the sea's side in OpenStreetMap.
struct Sea {
    reach: f32,
    side: usize,
    wet: Vec<bool>,
}

impl Sea {
    fn fill(raw: &[Raw], reach: f32, at: &dyn Fn((f32, f32)) -> Vec2) -> Sea {
        let side = (2.0 * reach / SEA_CELL).ceil() as usize;
        let mut sea = Sea {
            reach,
            side,
            wet: vec![false; side * side],
        };
        for r in raw {
            let Raw::Water(pieces) = r else { continue };
            let edges: Vec<(Vec2, Vec2)> = pieces
                .iter()
                .flat_map(|p| p.windows(2).map(|w| (at(w[0]), at(w[1]))))
                .collect();
            // Each row's crossings, across its middle; inside between
            // each pair, as the rings' pieces cross it in turn.
            for y in 0..side {
                let row = (y as f32 + 0.5) * SEA_CELL - reach;
                let mut xs: Vec<f32> = edges
                    .iter()
                    .filter(|(a, b)| (a.y > row) != (b.y > row))
                    .map(|(a, b)| a.x + (row - a.y) / (b.y - a.y) * (b.x - a.x))
                    .collect();
                xs.sort_by(f32::total_cmp);
                for pair in xs.chunks_exact(2) {
                    let first = ((pair[0] + reach) / SEA_CELL - 0.5).ceil().max(0.0) as usize;
                    let last = ((pair[1] + reach) / SEA_CELL - 0.5).floor();
                    if last < 0.0 {
                        continue;
                    }
                    for x in first..=(last as usize).min(side - 1) {
                        sea.wet[y * side + x] = true;
                    }
                }
            }
        }
        sea
    }

    fn cell(&self, p: Vec2) -> Option<usize> {
        let x = ((p.x + self.reach) / SEA_CELL).floor();
        let y = ((p.y + self.reach) / SEA_CELL).floor();
        let n = self.side as f32;
        (x >= 0.0 && y >= 0.0 && x < n && y < n).then(|| y as usize * self.side + x as usize)
    }

    fn wet_at(&self, p: Vec2) -> bool {
        self.cell(p).is_some_and(|i| self.wet[i])
    }

    /// The sea as boxes, min and max corners: each row's runs, a run
    /// merged into the box above when it spans the same cells.
    fn rects(&self) -> Vec<(Vec2, Vec2)> {
        let corner = |x: usize, y: usize| {
            Vec2::new(
                x as f32 * SEA_CELL - self.reach,
                y as f32 * SEA_CELL - self.reach,
            )
        };
        let mut done = Vec::new();
        // Open boxes by their run: first cell, past-the-end cell, first row.
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        for y in 0..=self.side {
            let mut runs = Vec::new();
            if y < self.side {
                let mut x = 0;
                while x < self.side {
                    if self.wet[y * self.side + x] {
                        let start = x;
                        while x < self.side && self.wet[y * self.side + x] {
                            x += 1;
                        }
                        runs.push((start, x));
                    } else {
                        x += 1;
                    }
                }
            }
            let mut next = Vec::new();
            for &(a, b) in &runs {
                match open.iter().position(|&(oa, ob, _)| oa == a && ob == b) {
                    Some(k) => next.push(open.swap_remove(k)),
                    None => next.push((a, b, y)),
                }
            }
            for (a, b, top) in open {
                done.push((corner(a, top), corner(b, y)));
            }
            open = next;
        }
        done
    }

    /// Where a bridge from `a` to `b` crosses the water: the ends of its
    /// longest run over the sea, if that is at least `LEAST_ARCH`.
    fn crossing(&self, a: Vec2, b: Vec2) -> Option<(Vec2, Vec2)> {
        let steps = (a.distance(b) / (SEA_CELL / 2.0)).ceil().max(1.0) as usize;
        let at = |k: usize| a.lerp(b, k as f32 / steps as f32);
        let (mut best, mut run) = ((0, 0), None);
        for k in 0..=steps {
            match (self.wet_at(at(k)), run) {
                (true, None) => run = Some(k),
                (false, Some(s)) => {
                    if k - s > best.1 - best.0 {
                        best = (s, k);
                    }
                    run = None;
                }
                _ => {}
            }
        }
        if let Some(s) = run.filter(|&s| steps - s > best.1 - best.0) {
            best = (s, steps);
        }
        let (p, q) = (at(best.0), at(best.1));
        (p.distance(q) >= LEAST_ARCH).then_some((p, q))
    }
}

fn holds_origin(outline: &[Vec2]) -> bool {
    let mut inside = false;
    for (a, b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
        if (a.y > 0.0) != (b.y > 0.0) && 0.0 < a.x + (0.0 - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

fn number(tags: &serde_json::Map<String, Value>, k: &str) -> Option<f32> {
    tags.get(k)
        .and_then(Value::as_str)
        .and_then(|v| v.trim().trim_end_matches('m').trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
}

fn height(tags: &serde_json::Map<String, Value>) -> f32 {
    number(tags, "height")
        .or_else(|| number(tags, "building:levels").map(|l| l * STOREY + 1.0))
        .unwrap_or(DEFAULT_HEIGHT)
        .min(MAX_STOREY_HEIGHT)
}

fn usage(tags: &serde_json::Map<String, Value>) -> Use {
    let tag = |k: &str| tags.get(k).and_then(Value::as_str).unwrap_or("");
    match (tag("building"), tag("amenity"), tag("tourism")) {
        (_, "place_of_worship", _) | ("church" | "cathedral" | "chapel", _, _) => Use::Church,
        (_, _, "hotel") | ("hotel", _, _) => Use::Hotel,
        ("retail" | "commercial" | "supermarket" | "kiosk", ..) => Use::Shop,
        _ if !tag("shop").is_empty() => Use::Shop,
        ("office", ..) => Use::Office,
        ("residential" | "apartments" | "house" | "terrace" | "detached", ..) => Use::Home,
        ("civic" | "public" | "government" | "train_station" | "museum", ..) => Use::Civic,
        _ => Use::Plain,
    }
}

fn class(tags: &serde_json::Map<String, Value>) -> Option<Class> {
    let tag = |k: &str| tags.get(k).and_then(Value::as_str).unwrap_or("");
    // A bridge would lie flat across whatever it spans.
    if tag("area") == "yes"
        || tag("tunnel") == "yes"
        || tag("bridge") == "yes"
        || tag("layer").starts_with('-')
    {
        return None;
    }
    match tag("highway") {
        "motorway" | "trunk" | "primary" | "secondary" | "tertiary" | "motorway_link"
        | "trunk_link" | "primary_link" | "secondary_link" | "tertiary_link" => Some(Class::Major),
        "residential" | "unclassified" | "living_street" => Some(Class::Minor),
        "service" => Some(Class::Lane),
        "pedestrian" | "path" | "steps" => Some(Class::Path),
        "footway" if !matches!(tag("footway"), "sidewalk" | "crossing") => Some(Class::Path),
        _ => None,
    }
}

fn ground(tags: &serde_json::Map<String, Value>) -> Option<Ground> {
    let tag = |k: &str| tags.get(k).and_then(Value::as_str).unwrap_or("");
    if matches!(tag("leisure"), "park" | "garden")
        || matches!(tag("landuse"), "grass" | "village_green")
    {
        Some(Ground::Park)
    } else if tag("place") == "square"
        || !tag("area:highway").is_empty()
        || (tag("highway") == "pedestrian" && tag("area") == "yes")
    {
        Some(Ground::Plaza)
    } else if tag("natural") == "water" {
        Some(Ground::Water)
    } else if tag("amenity") == "parking"
        && !matches!(tag("parking"), "underground" | "multi-storey")
    {
        Some(Ground::Parking)
    } else {
        None
    }
}

/// Douglas–Peucker to within `TOLERANCE`. A closed ring keeps its first
/// point and is simplified as a loop through it.
fn simplify(ps: &[Vec2], closed: bool) -> Vec<Vec2> {
    if ps.len() < 3 {
        return ps.to_vec();
    }
    let mut keep = vec![false; ps.len()];
    let last = if closed { ps.len() } else { ps.len() - 1 };
    keep[0] = true;
    keep[last % ps.len()] = true;
    let point = |i: usize| ps[i % ps.len()];
    let mut stack = vec![(0, last)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (point(a), point(b));
        let far = (a + 1..b)
            .map(|i| (i, off_line(point(i), pa, pb)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, _)) = far.filter(|&(_, d)| d > TOLERANCE) {
            keep[i] = true;
            stack.push((a, i));
            stack.push((i, b));
        }
    }
    ps.iter()
        .zip(keep)
        .filter_map(|(&p, k)| k.then_some(p))
        .collect()
}

fn off_line(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len = ab.length();
    if len < 1e-6 {
        return p.distance(a);
    }
    ((p.x - a.x) * ab.y - (p.y - a.y) * ab.x).abs() / len
}
