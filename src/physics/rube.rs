//! Reads RUBE json exports

use std::{cell::RefCell, rc::Rc};

use bevy::prelude::*;
use box2d_rs::{
    b2_body::{B2body, B2bodyDef, B2bodyType, BodyPtr},
    b2_fixture::B2fixtureDef,
    b2_math::B2vec2,
    b2_world::{B2world, B2worldPtr},
    shapes::{b2_circle_shape::B2circleShape, b2_polygon_shape::B2polygonShape},
};
use serde_json::Value;

use super::{
    ART_PIXELS_PER_METER, PIXELS_PER_METER, SPACE_DRAG, to_b2, to_vec2,
    world::{BodyData, FixtureData, UserData},
};

// How far a RUBE image's size can be from the size of its art before it is reported, 0.01 = 1%
const IMAGE_SIZE_TOLERANCE: f32 = 0.01;
/// The docking port the game adds to a body at each of its extension ports: a sensor, and its art. Authored lying along
/// the north side of a module, around the origin.
pub(crate) const DOCKING_PORT_PATH: &str = "assets/docking-port.json";
// How far an extension port can be from where it lines up with the art before it is reported, in meters
const PORT_SNAP_TOLERANCE: f32 = 0.001;

/// A RUBE image, in meters
pub(crate) struct RubeImage {
    pub(crate) file: String,
    pub(crate) center: Vec2,
    pub(crate) size: Vec2,
}

impl RubeImage {
    /// The image drawn `scale` times as big, around the body's origin
    pub(crate) fn scaled(self, scale: f32) -> Self {
        Self { center: self.center * scale, size: self.size * scale, ..self }
    }
}

pub(crate) fn load_json(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// The custom properties of bodies that are only there to mark a spot on a prefab, without fixtures of their own
const SPOT_PROPERTIES: [&str; 2] = ["turret_nozzle", "asteroid_chute"];

/// The body of a RUBE file that is the prefab: the first one that is not only there to mark a spot
pub(crate) fn prefab_body_json(json: &Value) -> Option<&Value> {
    json["body"].as_array()?.iter().find(|body| !SPOT_PROPERTIES.iter().any(|property| json_custom_bool(body, property)))
}

/// Where the guns of a prefab shoot from, relative to its body
pub(crate) fn turret_nozzles(path: &str) -> Vec<B2vec2> {
    spots(path, "turret_nozzle")
}

/// Where a drill station's asteroid-a come out, relative to its body
pub(crate) fn asteroid_chutes(path: &str) -> Vec<B2vec2> {
    spots(path, "asteroid_chute")
}

/// The spots of a prefab marked with `property`, relative to its body. Each is a body of its own in RUBE, without
/// fixtures. The prefab's body is not turned in the file.
fn spots(path: &str, property: &str) -> Vec<B2vec2> {
    let json = load_json(path);
    let origin = prefab_body_json(&json).map(|body| json_vec2(&body["position"])).unwrap_or(B2vec2::zero());
    json["body"].as_array().into_iter().flatten()
        .filter(|body| json_custom_bool(body, property))
        .map(|body| json_vec2(&body["position"]) - origin)
        .collect()
}

/// The mass of the body of a RUBE file, in kg
pub(crate) fn prefab_mass(path: &str) -> f32 {
    let world = B2world::<UserData>::new(B2vec2::new(0., 0.));
    let json = load_json(path);
    let body = create_body(&world, prefab_body_json(&json).unwrap_or(&Value::Null), 1.);
    body.borrow().get_mass()
}

/// `scale` makes the fixtures that many times as big around the body's origin, with the same density
pub(crate) fn create_body(world: &B2worldPtr<UserData>, json: &Value, scale: f32) -> BodyPtr<UserData> {
    let body_def = B2bodyDef {
        body_type: match json["type"].as_i64() {
            Some(1) => B2bodyType::B2KinematicBody,
            Some(2) => B2bodyType::B2DynamicBody,
            _ => B2bodyType::B2StaticBody,
        },
        position: json_vec2(&json["position"]),
        angle: json_f32(&json["angle"]),
        linear_velocity: json_vec2(&json["linearVelocity"]),
        angular_velocity: json_f32(&json["angularVelocity"]),
        // On top of what the body has in RUBE
        linear_damping: json_f32(&json["linearDamping"]) + SPACE_DRAG,
        angular_damping: json_f32(&json["angularDamping"]) + SPACE_DRAG,
        awake: json["awake"].as_bool().unwrap_or(true),
        fixed_rotation: json["fixedRotation"].as_bool().unwrap_or(false),
        bullet: json["bullet"].as_bool().unwrap_or(false),
        user_data: Some(BodyData::default()),
        ..default()
    };
    let body = B2world::create_body(world.clone(), &body_def);
    add_fixtures(&body, json, scale, B2vec2::zero(), 0.);
    body
}

/// Adds the docking port's sensor to a body, at `at` relative to the body and turned by `turn` from lying along the
/// north side, see DOCKING_PORT_PATH
pub(crate) fn add_docking_port(body: &BodyPtr<UserData>, at: B2vec2, turn: f32) {
    let json = load_json(DOCKING_PORT_PATH);
    add_fixtures(body, prefab_body_json(&json).unwrap_or(&Value::Null), 1., at, turn);
}

/// Adds the fixtures of a json body to `body`, `scale` times as big around the json body's origin, then turned by
/// `turn` and moved to `at`
fn add_fixtures(body: &BodyPtr<UserData>, json: &Value, scale: f32, at: B2vec2, turn: f32) {
    let place = |point: B2vec2| at + to_b2(Vec2::from_angle(turn).rotate(to_vec2(scale * point)));
    for fixture in json["fixture"].as_array().into_iter().flatten() {
        // Only marks a spot, see extension_ports
        if json_custom_property(fixture, "extension_port").is_some() {
            continue;
        }
        let is_sensor = fixture["sensor"].as_bool().unwrap_or(false);
        let mut fixture_def = B2fixtureDef {
            // A sensor only detects, it should not make its body heavier or shift its center of mass
            density: if is_sensor { 0. } else { json_f32(&fixture["density"]) },
            friction: json_f32(&fixture["friction"]),
            restitution: json_f32(&fixture["restitution"]),
            is_sensor,
            user_data: Some(FixtureData { chomp_area: json_custom_bool(fixture, "chomp_area") }),
            ..default()
        };

        if let Some(circle) = fixture.get("circle") {
            let mut shape = B2circleShape::default();
            shape.m_p = place(json_vec2(&circle["center"]));
            shape.base.m_radius = scale * json_f32(&circle["radius"]);
            fixture_def.shape = Some(Rc::new(RefCell::new(shape)));
        } else if let Some(polygon) = fixture.get("polygon") {
            let xs = polygon["vertices"]["x"].as_array().into_iter().flatten();
            let ys = polygon["vertices"]["y"].as_array().into_iter().flatten();
            let points: Vec<B2vec2> = xs.zip(ys).map(|(x, y)| place(B2vec2::new(json_f32(x), json_f32(y)))).collect();
            let mut shape = B2polygonShape::default();
            shape.set(&points);
            fixture_def.shape = Some(Rc::new(RefCell::new(shape)));
        } else {
            warn!("Skipping fixture {} with unsupported shape", fixture["name"]);
            continue;
        }

        B2body::create_fixture(body.clone(), &fixture_def);
    }
}

/// What the player can do with a fixture, from the custom property that is set on it
pub(crate) enum RubeAction<'a> {
    /// portal_to, with the name of the world file it leads to
    Portal(&'a str),
    Cargo,
    /// battery, with its charge
    Battery(i32),
    Terminal,
    Deposit,
}

/// The circle and the action of every fixture of a json body that the player can interact with
pub(crate) fn interactables_json(json: &Value) -> impl Iterator<Item = (&Value, RubeAction<'_>)> {
    json["fixture"].as_array().into_iter().flatten().filter_map(|fixture| {
        let action = if let Some(name) = json_custom_str(fixture, "portal_to") {
            RubeAction::Portal(name)
        } else if json_custom_bool(fixture, "cargo") {
            RubeAction::Cargo
        } else if let Some(charge) = json_custom_property(fixture, "battery").and_then(|property| property["int"].as_i64()) {
            RubeAction::Battery(charge as i32)
        } else if json_custom_bool(fixture, "terminal") {
            RubeAction::Terminal
        } else if json_custom_bool(fixture, "deposit") {
            RubeAction::Deposit
        } else {
            return None;
        };
        Some((fixture.get("circle")?, action))
    })
}

/// The center and radius of the circle fixture of a json body whose custom string property `name` is `value`
pub(crate) fn circle_with(json: &Value, name: &str, value: &str) -> Option<(B2vec2, f32)> {
    let fixture = json["fixture"].as_array()?.iter().find(|fixture| json_custom_str(fixture, name) == Some(value))?;
    let circle = fixture.get("circle")?;
    Some((json_vec2(&circle["center"]), json_f32(&circle["radius"])))
}

/// The centers of the circle fixtures of a json body with the custom property power_indicator, relative to the body
pub(crate) fn power_indicators_json(json: &Value) -> impl Iterator<Item = B2vec2> + '_ {
    marked_circles_json(json, "power_indicator")
}

/// The center of every circle fixture of a json body with the custom bool `property`, relative to the body
pub(crate) fn marked_circles_json<'a>(json: &'a Value, property: &'a str) -> impl Iterator<Item = B2vec2> + 'a {
    json["fixture"].as_array().into_iter().flatten()
        .filter(move |fixture| json_custom_bool(fixture, property))
        .filter_map(|fixture| Some(json_vec2(&fixture.get("circle")?["center"])))
}

/// The center of every circle fixture of the body of a RUBE file with the custom bool drill_tip, relative to the body.
/// A drill drills from there, away from the middle of the body.
pub(crate) fn drill_tips(path: &str) -> Vec<B2vec2> {
    let json = load_json(path);
    prefab_body_json(&json).and_then(|body| body["fixture"].as_array()).into_iter().flatten()
        .filter(|fixture| json_custom_bool(fixture, "drill_tip"))
        .filter_map(|fixture| Some(json_vec2(&fixture.get("circle")?["center"])))
        .collect()
}

/// The side and center of every circle fixture of the body of a RUBE file with the custom string property
/// extension_port, relative to the body. They only mark where a docking port goes, and are left out of the body.
/// A docking port is an even number of art pixels across both ways, so its middle is moved onto the nearest corner
/// of the art's pixels, with a warning when that moves it, so the ports of two docked modules line up pixel for pixel.
pub(crate) fn extension_ports(path: &str, json: &Value) -> Vec<(String, B2vec2)> {
    let image = rube_image(json);
    let fixtures = prefab_body_json(json).and_then(|body| body["fixture"].as_array()).into_iter().flatten();
    fixtures
        .filter_map(|fixture| {
            let side = json_custom_str(fixture, "extension_port")?;
            let at = to_vec2(json_vec2(&fixture.get("circle")?["center"]));
            let Some(image) = &image else {
                return Some((side.to_owned(), to_b2(at)));
            };
            // The art's pixels count from its top left
            let top_left = image.center + Vec2::new(-image.size.x, image.size.y) / 2.;
            let snapped = top_left + ((at - top_left) * ART_PIXELS_PER_METER).round() / ART_PIXELS_PER_METER;
            if snapped.distance(at) > PORT_SNAP_TOLERANCE {
                warn!("{path}: extension port {side} is at {at}, moved to {snapped} to line up with the art's pixels");
            }
            Some((side.to_owned(), to_b2(snapped)))
        })
        .collect()
}

/// The first image of a RUBE file, leaving out derelict art, see rube_derelict_image.
/// An image with the custom property `unused` is only a reference in RUBE, and is drawn some other way.
pub(crate) fn rube_image(json: &Value) -> Option<RubeImage> {
    rube_image_where(json, false)
}

/// The art of a RUBE file for when it is derelict: the image with "derelict" in its file name
pub(crate) fn rube_derelict_image(json: &Value) -> Option<RubeImage> {
    rube_image_where(json, true)
}

fn rube_image_where(json: &Value, derelict: bool) -> Option<RubeImage> {
    let is_derelict = |image: &Value| image["file"].as_str().is_some_and(|file| file.contains("derelict"));
    let image = json["image"].as_array()?.iter().find(|image| is_derelict(image) == derelict)?;
    if json_custom_bool(image, "unused") {
        return None;
    }
    let corners = &image["corners"];
    // RUBE is set up with the 1x art, the game draws the 4x art
    let file = image["file"].as_str()?.replace("1x/", "4x/");
    let size = Vec2::new(json_extent(&corners["x"]), json_extent(&corners["y"]));

    if let Some(pixels) = png_size(&format!("assets/{file}")) {
        let art_size = pixels / PIXELS_PER_METER;
        if (size - art_size).abs().max_element() > art_size.max_element() * IMAGE_SIZE_TOLERANCE {
            warn!("{file} is {size} m in RUBE, but its art is {art_size} m and will be drawn stretched");
        }
    }

    Some(RubeImage {
        file,
        center: to_vec2(json_vec2(&image["center"])),
        size,
    })
}

/// Width and height of a png in pixels, read from its header
fn png_size(path: &str) -> Option<Vec2> {
    let mut header = [0; 24];
    std::io::Read::read_exact(&mut std::fs::File::open(path).ok()?, &mut header).ok()?;
    let dimension = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    Some(Vec2::new(dimension(16) as f32, dimension(20) as f32))
}

/// Distance between the smallest and largest number in a json array
fn json_extent(values: &Value) -> f32 {
    let values = values.as_array().into_iter().flatten().map(json_f32);
    let (min, max) = values.fold((f32::MAX, f32::MIN), |(min, max), v| (min.min(v), max.max(v)));
    (max - min).max(0.)
}

fn json_custom_property<'a>(owner: &'a Value, name: &str) -> Option<&'a Value> {
    owner["customProperties"].as_array().into_iter().flatten().find(|property| property["name"] == name)
}

/// Value of a RUBE custom bool property, false if the body, fixture or image does not have it
pub(crate) fn json_custom_bool(owner: &Value, name: &str) -> bool {
    json_custom_property(owner, name).and_then(|property| property["bool"].as_bool()).unwrap_or(false)
}

/// Value of a RUBE custom string property of a fixture
fn json_custom_str<'a>(owner: &'a Value, name: &str) -> Option<&'a str> {
    json_custom_property(owner, name)?["string"].as_str()
}

pub(crate) fn json_f32(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.) as f32
}

/// RUBE writes a zero vector as a plain 0 instead of an object
pub(crate) fn json_vec2(value: &Value) -> B2vec2 {
    B2vec2::new(json_f32(&value["x"]), json_f32(&value["y"]))
}
