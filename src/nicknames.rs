//! Nicknames for the cargo modules, from NAMES. Each new cargo module gets one, and every name is given out once, in
//! a random order, before any of them comes round again. It goes after the module's name in quotes, as in
//! Cargo module "Agnes", wherever the module is named, see terminal.rs and camera.rs.

use bevy::prelude::*;

use crate::physics::CargoModule;

const NAMES: [&str; 11] = [
    "Agnes",
    "Kajsa",
    "Signe",
    "Cassandra",
    "Laura",
    "Molly",
    "Tilda",
    "Selina",
    "Amanda",
    "Hanna",
    "Elaine"
];

/// The nickname of a cargo module
#[derive(Component)]
pub(crate) struct Nickname(pub(crate) &'static str);

impl Nickname {
    /// `name` with the nickname after it in quotes, as in Cargo module "Agnes"
    pub(crate) fn after(&self, name: &str) -> String {
        format!("{name} \"{}\"", self.0)
    }
}

/// The names not given out yet in this round, in the order they will be
#[derive(Resource, Default)]
struct NamesLeft(Vec<&'static str>);

impl NamesLeft {
    /// The next name, starting a new round in a new random order once every name has been given out
    fn next(&mut self) -> &'static str {
        if self.0.is_empty() {
            self.0 = NAMES.to_vec();
            fastrand::shuffle(&mut self.0);
        }
        self.0.pop().unwrap_or(NAMES[0])
    }
}

/// Two different names from NAMES, joined with a dash. Not used yet.
#[allow(dead_code)]
pub(crate) fn generate_nickname() -> String {
    let first = fastrand::usize(..NAMES.len());
    // One of the others: picked from one fewer, and skipping past the first
    let mut second = fastrand::usize(..NAMES.len() - 1);
    if second >= first {
        second += 1;
    }
    format!("{}-{}", NAMES[first], NAMES[second])
}

/// Every new cargo module gets the next nickname, in the order they were spawned
fn name_cargo_modules(mut commands: Commands, mut left: ResMut<NamesLeft>, new: Query<Entity, Added<CargoModule>>) {
    let mut new: Vec<Entity> = new.iter().collect();
    new.sort();
    for module in new {
        commands.entity(module).insert(Nickname(left.next()));
    }
}

pub(crate) struct NicknamesPlugin;

impl Plugin for NicknamesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NamesLeft>().add_systems(Update, name_cargo_modules);
    }
}
