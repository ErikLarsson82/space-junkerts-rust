//! The screen of a terminal, drawn with ratatui on top of the minimap

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
    sync::Arc,
};

use bevy::{ecs::system::SystemParam, prelude::*, ui::widget::NodeImageMode};
use bevy_tui_texture::{
    Font as TerminalFont, Fonts,
    prelude::{TerminalPlugin, TerminalSystemSet, Tui, TuiRequest},
};
use font_kit::{
    family_name::FamilyName,
    properties::{Properties, Weight},
    source::SystemSource,
};
use ratatui::{
    layout::{Constraint, Flex, Layout},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Gauge, Paragraph},
};

use crate::{
    ControllerInput, FreeMode, Sandbox,
    battery_indicator::BatteryEmpty,
    camera::{MainView, view_names, view_options},
    claw::ClawModule,
    crafting::{Recipe, Upgrade, Upgrades, can_afford, pay},
    derelict::{Derelict, Identified},
    drill_station::DrillStation,
    module_roles::{Capabilities, Capability, ModuleRole, NeedsRepair},
    effects::Gain,
    generator::{Generator, GeneratorPhase},
    enemy::DistressCall,
    interact::{BatteryCharge, Interactable, ON_BOARD_CAPACITY},
    inventory::{CargoInventory, equipment_name},
    nicknames::Nickname,
    particles::material_color,
    physics::{
        CargoModule, InWorld, PIXELS_PER_METER, PhysicsWorlds, RawMaterial, ShipAlpha, WideFrameModule, WorldId,
        world_to_meters,
    },
    player::{Player, PlayerParts},
    power::{Powered, ShipCharge},
    ship_modules::{DockingSensor, DrillModule, ExtensionPorts, FlashedPorts, PortState, ShipModuleType, ShipPart},
    spacecraft::{self, Fuel, Spacecraft, SpacecraftPart, Victory, tethered_to},
    storage::{ASTRONAUT_CAPACITY_PER_UPGRADE, RawStorage},
};

// Height of a character on the screen, in pixels
const FONT_PX: u32 = 24;
// The font of the terminals, by family name, the first of them the system has, or else any monospace font. It has
// to be monospace, as every character gets a cell of the same width. On Windows there are also "Cascadia Code",
// with ligatures, "Courier New" and "Lucida Console".
const TEXT_FONTS: [&str; 2] = ["Cascadia Mono", "Consolas"];
// Fonts with the menu icons in them, see icon, by family name. Segoe UI Symbol and Segoe UI Emoji are on Windows.
const SYMBOL_FONTS: [&str; 4] = ["Segoe UI Symbol", "Segoe UI Emoji", "Noto Emoji", "Apple Symbols"];
// The selected entry of a menu, see highlighted
const HIGHLIGHT_TEXT: ratatui::style::Color = ratatui::style::Color::Rgb(0x9b, 0xbc, 0x0f);
// The TUI is drawn lighter than its colors say, so the darkest green of the art comes out as its dark green
const HIGHLIGHT_BACKGROUND: ratatui::style::Color = ratatui::style::Color::Rgb(0x0f, 0x38, 0x0f);

// How fast charge moves from an astronaut's battery to an on-board battery, in charge per second. The other way it
// charges to full in FULL_CHARGE_SECONDS.
const CHARGE_RATE: f32 = 10.;
// While an astronaut works the Recharge astronauts screen, the astronauts outside this close to the middle of the
// module charge from its on-board battery, in meters. The circle shows how far it reaches.
const RECHARGE_RADIUS: f32 = 2.;
// An astronaut's battery charges to full from an on-board battery in this long, however much it needs, see FullCharge
const FULL_CHARGE_SECONDS: f32 = 1.5;
const RECHARGE_COLOR: Color = Color::srgba(0x9b as f32 / 255., 0xbc as f32 / 255., 0x0f as f32 / 255., 0.6);
// The handcrank has a handle for each stick, and its dynamo turns as fast as the slower of them, up to
// CRANK_MAX_TURNS_PER_SECOND. Each turn of the dynamo puts CHARGE_PER_TURN into the on-board battery, so at full pace
// it fills from empty in a minute.
const CHARGE_PER_TURN: f32 = 4.;
const CRANK_MAX_TURNS_PER_SECOND: f32 = 2.;
// A stick turns its handle while it is pushed out at least this far
const CRANK_REACH: f32 = 0.7;
// How quickly a handle's speed follows the stick, so the jerks of a stick even out, and how quickly a handle that is
// let go of slows down, in seconds
const CRANK_SMOOTH_SECONDS: f32 = 0.3;
const CRANK_SPIN_DOWN_SECONDS: f32 = 0.5;
// How many characters wide the bar of the power a repair needs is, see repair_status
const POWER_BAR_CELLS: usize = 20;
// A handcrank turning at least this fast lights the lightning bolts of its ship, see module_hud.rs. Its speed only
// dies away after the sticks let go, so it never quite reaches 0.
const CRANK_LIT_TURNS_PER_SECOND: f32 = 0.2;

/// A list of choices on the screen
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Root,
    /// The screen of an on-board battery, see TerminalScreen::battery
    Battery,
    /// All options that have to do with inventory
    InventoryCategory,
    /// What the player carries. Has no entries, back returns from it.
    AstronautInventory,
    /// What the ship module the terminal is in stores, see TerminalScreen::module
    ModuleInventory,
    /// The recipes, made from what the ship module stores
    Craft,
    /// Only says the module has no power, for a panel that needs it, see TerminalScreen::open_power_off
    PowerOff,
    /// The worlds the main view can show, see camera.rs
    Camera,
    /// Upgrades for the player using the terminal, paid for with what the ship module stores
    Upgrade,
    /// The sticks fly the ship module the terminal is in, see pilot.rs. Has no entries, back stops piloting.
    Pilot,
    /// The free extension ports of the ship the terminal is in, which is its module and the modules docked to it, and
    /// autobuild, see ship_modules.rs
    BuildShipModule,
    /// The ship modules that can be built on the port with this index in the ExtensionPorts of this module
    ChooseShipModule(Entity, usize),
    /// The cargo modules that can be built on that same port, see module_roles.rs, in a menu of their own, as the
    /// screen has no room for them all among the others
    ChooseCargoModule(Entity, usize),
    /// What the docking sensors of the ship see, and docking to another ship once the ports are aligned, see
    /// ship_modules.rs
    Docking,
    /// What the spacecraft still needs, and travelling away in it once it has it all
    SpaceTravel,
    /// Starts and stops the generator of the module the terminal is in, and shows how far along it is, see generator.rs
    Generator,
    /// Charges the on-board battery of the module the astronaut is in for as long as it is open, see
    /// handcrank_batteries. Has no entries, back stops it.
    Handcrank,
    /// Recharges the batteries of the astronauts outside round the module the terminal is in, from its on-board battery,
    /// for as long as it is open, see recharge_astronauts. Has no entries, back stops it.
    Recharge,
    /// Category for everything regarding this particular ship (and all docked modules)
    Ship,
    /// Every "station" or Panel one astronaut can operate, ie piloting the ship or cranking a shaft
    OperationPanels,
}

/// Which battery is being charged, from the other one
#[derive(Clone, Copy, PartialEq)]
enum Charge {
    /// The player's, from the on-board battery
    Personal,
    /// The on-board battery, from the player's
    OnBoard,
}

/// What choosing an entry in a menu does
#[derive(Clone, Copy)]
enum Command {
    /// Shows another menu. Back returns from it.
    Open(Menu),
    /// Starts charging a battery, or stops if it is already charging
    Charge(Charge),
    /// Something done to the ship module the terminal is in, see choose_in_terminals
    Do(Task),
    /// Can't be chosen, and is shown grayed out
    Disabled,
}

/// What a terminal does to its ship module
#[derive(Clone, Copy)]
enum Task {
    /// Makes equipment from what the module stores, and puts it in the cargo hold
    Craft(Recipe),
    /// Moves the raw materials the player carries into the module's storage, as much as there is room for
    MoveToModule,
    /// Shows this world in the main view
    View(WorldId),
    /// Upgrades the player using the terminal, with what the module stores
    Upgrade(Upgrade),
    /// Lures an enemy ship in, see enemy.rs
    DistressCall,
    /// Repairs the broken module the terminal is in with what the player carries, see NeedsRepair
    RepairModule,
    /// Switches the drill station the terminal is in on or off, see drill_station.rs
    ToggleDrillStation,
    /// Switches the drill module of the ship on or off, see ship_drill.rs
    ToggleShipDrill,
    /// Starts the generator of the module the terminal is in when true, and stops it when false, see generator.rs
    RunGenerator(bool),
    /// Puts a blueprint of a ship module on the docking port with this index of this module, see ship_modules.rs
    StartShipModule(Entity, usize, ShipModuleType),
    /// Switches autobuild of the ship's blueprints on or off
    ToggleAutobuild,
    /// Docks the ship to the other ship its docking sensors show aligned
    Dock,
    /// Travels away in the spacecraft, which shows the victory
    Travel,
}

/// What the Camera menu lists: the worlds the main view can show, with a name each and whether the module it is the
/// inside of is derelict, and the one it shows now
struct Views {
    options: Vec<(WorldId, String, bool)>,
    shown: WorldId,
}

impl Views {
    fn new(
        interactables: &Query<(&Interactable, Option<&ChildOf>)>,
        derelicts: &Query<Has<Identified>, With<Derelict>>,
        nicknames: &Query<&Nickname>,
        roles: &Query<&ModuleRole>,
        worlds: &PhysicsWorlds,
        main_view: &MainView,
    ) -> Self {
        let options = view_options(interactables.iter().map(|(interactable, _)| interactable));
        // The module whose portal leads into a world
        let module = |id: WorldId| interactables.iter()
            .find(|(interactable, _)| interactable.leads_to() == Some(id))
            .and_then(|(_, parent)| Some(parent?.parent()));
        // A derelict nobody has looked at the terminal of is just an unknown module, see Identified
        let unknown = |id: WorldId| module(id).is_some_and(|module| derelicts.get(module).is_ok_and(|identified| !identified));
        let nickname = |id: WorldId| if unknown(id) { None } else { Some(nicknames.get(module(id)?).ok()?.0) };
        // Every cargo module has the same inside, so one with a role is named by its role, not its inside
        let role = |id: WorldId| if unknown(id) { Some("unknown module") } else { Some(roles.get(module(id)?).ok()?.name()) };
        let names = view_names(&options, worlds, role, nickname);
        // A derelict module's inside is the world its portal leads into
        let is_derelict = |id: WorldId| interactables.iter().any(|(interactable, parent)| {
            interactable.leads_to() == Some(id) && parent.is_some_and(|parent| derelicts.contains(parent.parent()))
        });
        let options = options.into_iter().zip(names).map(|(id, name)| (id, name, is_derelict(id))).collect();
        Self { options, shown: main_view.0 }
    }
}

/// The kind of ship module a terminal is in, which decides what its root menu has
#[derive(Clone, Copy)]
enum ModuleKind {
    /// Any module that is broken, see NeedsRepair. Its terminal only repairs it.
    Broken,
    /// Only switches the drill station on and off. It is on when true.
    DrillStation(bool),
    /// Only pilots the ship
    ShipAlpha,
    /// Everything else, as in a cargo module, or a terminal in no module, which can do what its ship's Capabilities
    /// let it. With whether the generator of the ship is running, when it has one.
    Other(Option<bool>),
}

/// The docking ports of one ship module of the ship a terminal is in, and what the module is called there. None for the
/// module the terminal is in.
struct ShipPorts<'a> {
    module: Entity,
    name: Option<String>,
    ports: &'a ExtensionPorts,
}

/// The machines of the ship modules, which decide what the terminals in them can do
#[derive(SystemParam)]
struct Machines<'w, 's> {
    drill_stations: Query<'w, 's, &'static mut DrillStation>,
    generators: Query<'w, 's, &'static mut Generator>,
    ship_alphas: Query<'w, 's, (), With<ShipAlpha>>,
    extension_ports: Query<'w, 's, &'static mut ExtensionPorts>,
    ship_parts: Query<'w, 's, &'static ShipPart>,
    names: Query<'w, 's, (Has<CargoModule>, Has<WideFrameModule>, Has<ClawModule>, Has<DrillModule>)>,
    drills: Query<'w, 's, &'static mut DrillModule>,
    nicknames: Query<'w, 's, &'static Nickname>,
    roles: Query<'w, 's, &'static ModuleRole>,
    broken: Query<'w, 's, &'static NeedsRepair>,
    /// The derelicts the players don't know yet, see Identified
    unknown: Query<'w, 's, (), (With<Derelict>, Without<Identified>)>,
}

impl Machines<'_, '_> {
    /// The kind of the ship module a terminal is in, if it is in one
    fn kind(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> ModuleKind {
        let Some(module) = module else {
            return ModuleKind::Other(None);
        };
        if self.broken.contains(module) {
            return ModuleKind::Broken;
        }
        match self.drill_stations.get(module) {
            Ok(station) => ModuleKind::DrillStation(station.on),
            Err(_) if self.ship_alphas.contains(module) => ModuleKind::ShipAlpha,
            Err(_) => ModuleKind::Other(
                self.ship_generator(worlds, Some(module)).and_then(|generator| self.generators.get(generator).ok()).map(|generator| generator.running),
            ),
        }
    }

    /// What a terminal in the module can do: what every working module tethered or docked to it gives, see
    /// module_roles.rs. A cargo module without a role gives everything, and so does a terminal in no module.
    fn capabilities(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Capabilities {
        let Some(module) = module else {
            return Capabilities::ALL;
        };
        tethered_to(worlds, module).into_iter()
            .filter(|entity| !self.broken.contains(*entity))
            .fold(Capabilities::default(), |capabilities, entity| match self.roles.get(entity) {
                Ok(role) => capabilities.union(role.capabilities()),
                Err(_) if matches!(self.names.get(entity), Ok((true, ..))) => Capabilities::ALL,
                Err(_) => capabilities,
            })
    }

    /// The working generator of the ship the module is part of, the module's own if it has one
    fn ship_generator(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Option<Entity> {
        tethered_to(worlds, module?).into_iter()
            .find(|entity| self.generators.contains(*entity) && !self.broken.contains(*entity))
    }

    /// The module and the modules docked to it, the module first
    fn ship_modules(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Vec<Entity> {
        let Some(module) = module else {
            return Vec::new();
        };
        // The module first
        tethered_to(worlds, module)
    }

    /// The docking ports of the ship the module is part of, by module, the module's own first
    fn ship_ports(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Vec<ShipPorts<'_>> {
        self.ship_modules(worlds, module).into_iter()
            .filter_map(|entity| {
                let ports = self.extension_ports.get(entity).ok()?;
                let name = (Some(entity) != module).then(|| self.name(entity));
                Some(ShipPorts { module: entity, name, ports })
            })
            .collect()
    }

    /// What a ship module is called in the terminal, with its nickname after it if it has one
    /// A derelict nobody has looked at the terminal of is just an unknown module, see Identified.
    fn name(&self, module: Entity) -> String {
        if self.unknown.contains(module) {
            return "unknown module".to_owned();
        }
        self.known_name(module)
    }

    /// What a ship module is, whether the players know it yet or not, with its nickname after it if it has one
    fn known_name(&self, module: Entity) -> String {
        if let Ok(part) = self.ship_parts.get(module) {
            return part.0.name().to_owned();
        }
        let name = match self.names.get(module) {
            _ if self.roles.contains(module) => self.roles.get(module).map_or("module", |role| role.name()),
            Ok((true, ..)) => "cargo module",
            Ok((_, true, ..)) => "wide frame",
            Ok((_, _, true, _)) => "claw",
            Ok((.., true)) => "drill",
            _ => "module",
        };
        match self.nicknames.get(module) {
            Ok(nickname) => nickname.after(name),
            Err(_) => name.to_owned(),
        }
    }

    /// What the terminal's own screen is called: the module it is in, when that has a nickname. For what it is, as
    /// whoever is at its terminal finds that out, see identify_derelicts.
    fn screen_title(&self, module: Option<Entity>) -> Option<String> {
        let module = module.filter(|module| self.nicknames.contains(*module))?;
        Some(capitalized(&self.known_name(module)))
    }

    /// The parts of the spacecraft docked to the ship the module is part of
    fn spacecraft(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Spacecraft {
        let docked = module.map(|module| tethered_to(worlds, module)).unwrap_or_default();
        Spacecraft::new(docked.into_iter().filter_map(|entity| self.ship_parts.get(entity).ok().map(|part| part.0)))
    }

    /// The drill module of the ship the module is part of, found the way the parts of the spacecraft are
    fn ship_drill(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Option<Entity> {
        tethered_to(worlds, module?).into_iter().find(|entity| self.drills.contains(*entity))
    }

    /// Whether the drill module of the ship is on, if it has one
    fn ship_drill_on(&self, worlds: &PhysicsWorlds, module: Option<Entity>) -> Option<bool> {
        self.ship_drill(worlds, module).and_then(|drill| self.drills.get(drill).ok()).map(|drill| drill.on)
    }
}

/// What the entries of the menus depend on, for the terminal a player is at
struct MenuContext<'a> {
    views: &'a Views,
    module: ModuleKind,
    /// What the ship the terminal is on can do, see Machines::capabilities
    capabilities: Capabilities,
    spacecraft: &'a Spacecraft,
    fuel: Fuel,
    ports: Option<&'a ExtensionPorts>,
    ship_ports: &'a [ShipPorts<'a>],
    handcrank: bool,
    drill: Option<bool>,
}

impl Menu {
    /// Whether an entry with `command` is there at all, by what the ship can do. A menu of menus is only there when it
    /// has something in it.
    fn shown(command: Command, context: &MenuContext) -> bool {
        let has = |capability| context.capabilities.has(capability);
        match command {
            Command::Open(Menu::InventoryCategory) => has(Capability::Inventory),
            Command::Open(Menu::Craft) => has(Capability::Craft),
            Command::Open(Menu::Upgrade) => has(Capability::Upgrade),
            Command::Open(Menu::BuildShipModule) => has(Capability::BuildShipModule),
            Command::Open(Menu::SpaceTravel) => has(Capability::SpaceTravel),
            // A ship needs a cockpit to be piloted too, see pilot.rs
            Command::Open(Menu::Pilot) => has(Capability::Pilot) && context.spacecraft.has(SpacecraftPart::Cockpit),
            // Docks the terminal's own module by its ports, so it is there whenever that has any, whatever its role
            Command::Open(Menu::Docking) => context.ports.is_some_and(|ports| !ports.ports.is_empty()),
            Command::Open(Menu::Recharge) => has(Capability::Recharge),
            Command::Open(Menu::Generator) => has(Capability::Generator),
            Command::Open(Menu::Camera) => has(Capability::Camera),
            Command::Do(Task::DistressCall) => has(Capability::DistressCall),
            Command::Open(menu @ (Menu::Ship | Menu::OperationPanels)) => !menu.current_entries(context).is_empty(),
            _ => true,
        }
    }

    /// The entries of the menu, made up as the game goes for the ones that change
    fn current_entries(self, context: &MenuContext) -> Vec<(String, Command)> {
        let &MenuContext { views, module, spacecraft, fuel, ports, ship_ports, handcrank, drill, .. } = context;
        let entries = || self.entries().iter().map(|(name, command)| (name.to_string(), *command));
        // Only what the ship can do
        let shown_entries = || entries().filter(|(_, command)| Menu::shown(*command, context));
        match self {
            // A derelict can't be watched until it has power
            Menu::Camera => views.options.iter()
                .map(|(id, name, derelict)| match (*derelict, *id == views.shown) {
                    (true, _) => (format!("{name} (derelict)"), Command::Disabled),
                    (false, true) => (format!("{name} (on main view)"), Command::Do(Task::View(*id))),
                    (false, false) => (name.clone(), Command::Do(Task::View(*id))),
                })
                .collect(),
            Menu::Root => match module {
                // What it needs is shown under the menu, see repair_status
                ModuleKind::Broken => vec![("Repair".to_owned(), Command::Do(Task::RepairModule))],
                ModuleKind::DrillStation(on) => {
                    let toggle = if on { "Turn drill station off" } else { "Turn drill station on" };
                    vec![(toggle.to_owned(), Command::Do(Task::ToggleDrillStation))]
                }
                ModuleKind::ShipAlpha => vec![("Pilot ship".to_owned(), Command::Open(Menu::Pilot))],
                ModuleKind::Other(_) => {
                    let entries: Vec<_> = shown_entries().collect();
                    if entries.is_empty() {
                        return vec![("Nothing to do here alone. Dock or tether modules.".to_owned(), Command::Disabled)];
                    }
                    entries
                }
            },
            Menu::Ship => shown_entries().collect(),
            // Only what it can do now can be chosen
            Menu::Generator => {
                let running = match module {
                    ModuleKind::Other(running) => running,
                    _ => None,
                };
                let can = |can: bool, task: Task| if can { Command::Do(task) } else { Command::Disabled };
                let mut entries = vec![
                    ("Start generator".to_owned(), can(running == Some(false), Task::RunGenerator(true))),
                    ("Stop generator".to_owned(), can(running == Some(true), Task::RunGenerator(false))),
                ];
                if handcrank {
                    entries.push(("Handcrank".to_owned(), Command::Open(Menu::Handcrank)));
                }
                entries
            }
            // What the ship can do, see shown, and the drill of the ship, when it has one
            Menu::OperationPanels => {
                let mut entries: Vec<_> = shown_entries().collect();
                if let Some(on) = drill {
                    let name = if on { "Drill: on" } else { "Drill: off" };
                    entries.push((name.to_owned(), Command::Do(Task::ToggleShipDrill)));
                }
                entries
            }
            Menu::Battery => {
                let mut entries: Vec<_> = entries().collect();
                if handcrank {
                    entries.push(("Handcrank".to_owned(), Command::Open(Menu::Handcrank)));
                }
                entries
            }
            // The free ports of every module of the ship, and the blueprints on them. Only a free port can get one.
            Menu::BuildShipModule => {
                let mut entries: Vec<(String, Command)> = Vec::new();
                for ship in ship_ports {
                    for (index, port) in ship.ports.ports.iter().enumerate() {
                        let name = match &ship.name {
                            Some(module) => format!("{} port ({module})", port.name.title()),
                            None => format!("{} port", port.name.title()),
                        };
                        match port.state {
                            PortState::Free => entries.push((name, Command::Open(Menu::ChooseShipModule(ship.module, index)))),
                            PortState::Building { module, .. } => {
                                entries.push((format!("{name}: {} blueprint", module.name().to_lowercase()), Command::Disabled));
                            }
                            PortState::Docked { .. } => {}
                        }
                    }
                }
                if entries.is_empty() {
                    return vec![("No free extension ports".to_owned(), Command::Disabled)];
                }
                let autobuild = ship_ports.iter().any(|ship| ship.ports.autobuild);
                let toggle = if autobuild { "Disable autobuild" } else { "Enable autobuild" };
                entries.push((toggle.to_owned(), Command::Do(Task::ToggleAutobuild)));
                entries
            }
            // Only aligned ports can be docked
            Menu::Docking => match ports.filter(|ports| !ports.ports.is_empty()) {
                None => vec![("No docking ports".to_owned(), Command::Disabled)],
                Some(ports) if matches!(ports.sensor, DockingSensor::Aligned { .. }) => {
                    vec![("Dock".to_owned(), Command::Do(Task::Dock))]
                }
                Some(_) => vec![("Dock".to_owned(), Command::Disabled)],
            },
            // The small ones, and the cargo modules in a menu of their own
            Menu::ChooseShipModule(ship_module, index) => ShipModuleType::ALL.iter()
                .map(|&module| (module.name().to_owned(), Command::Do(Task::StartShipModule(ship_module, index, module))))
                .chain(std::iter::once(("Cargo modules".to_owned(), Command::Open(Menu::ChooseCargoModule(ship_module, index)))))
                .collect(),
            Menu::ChooseCargoModule(ship_module, index) => ModuleRole::ALL.iter()
                .map(|&role| {
                    let module = ShipModuleType::Role(role);
                    (module.name().to_owned(), Command::Do(Task::StartShipModule(ship_module, index, module)))
                })
                .collect(),
            Menu::SpaceTravel => vec![match spacecraft.can_travel(fuel) {
                true => ("Travel!".to_owned(), Command::Do(Task::Travel)),
                false => ("Missing requirements".to_owned(), Command::Disabled),
            }],
            _ => entries().collect(),
        }
    }
}

impl Menu {
    /// The entries from the top, with what each one does. The example entries are only there in sandbox mode.
    fn entries(self) -> &'static [(&'static str, Command)] {
        match self {
            Menu::Root => &[
                ("Ship", Command::Open(Menu::Ship)),
                ("Inventory management", Command::Open(Menu::InventoryCategory)),
                ("Craft handheld item", Command::Open(Menu::Craft)),
                ("Upgrade handheld equipment", Command::Open(Menu::Upgrade)),
                ("Send fake distress call", Command::Do(Task::DistressCall)),
            ],
            Menu::Ship => &[
                ("Operation Panels", Command::Open(Menu::OperationPanels)),
                ("Build ship module", Command::Open(Menu::BuildShipModule)),
                ("Space travel", Command::Open(Menu::SpaceTravel)),
            ],
            Menu::InventoryCategory => &[
                ("Astronaut inventory", Command::Open(Menu::AstronautInventory)),
                ("Ship module inventory", Command::Open(Menu::ModuleInventory)),
                ("Move materials to ship module", Command::Do(Task::MoveToModule)),
            ],
            Menu::OperationPanels => &[
                ("Pilot ship", Command::Open(Menu::Pilot)),
                ("Docking", Command::Open(Menu::Docking)),
                ("Recharge astronauts", Command::Open(Menu::Recharge)),
                ("Generator", Command::Open(Menu::Generator)),
                ("Camera", Command::Open(Menu::Camera)),                
            ],
            Menu::Upgrade => &[
                ("Additional equipment slot", Command::Do(Task::Upgrade(Upgrade::EquipmentSlot))),
                ("Handheld drill", Command::Do(Task::Upgrade(Upgrade::Drill))),
                ("Handheld claw", Command::Do(Task::Upgrade(Upgrade::Claw))),
                ("Raw material storage", Command::Do(Task::Upgrade(Upgrade::Storage))),
            ],
            Menu::Craft => &[
                ("Tether", Command::Do(Task::Craft(Recipe::Tether))),
                ("Welder", Command::Do(Task::Craft(Recipe::Welder))),
                ("Handheld drill", Command::Do(Task::Craft(Recipe::Drill))),
                ("EMP", Command::Do(Task::Craft(Recipe::Emp))),
                ("Battery", Command::Do(Task::Craft(Recipe::Battery))),
                ("Handheld claw", Command::Do(Task::Craft(Recipe::Claw))),
                ("Wide frame module schematic", Command::Do(Task::Craft(Recipe::WideFrameModuleSchematic))),
            ],
            Menu::Battery => &[
                ("Charge personal battery", Command::Charge(Charge::Personal)),
                ("Charge on-board battery", Command::Charge(Charge::OnBoard)),
            ],
            // The Camera menu's entries change as the game goes, see current_entries
            Menu::AstronautInventory
            | Menu::ModuleInventory
            | Menu::PowerOff
            | Menu::Camera
            | Menu::Pilot
            | Menu::BuildShipModule
            | Menu::ChooseShipModule(..)
            | Menu::ChooseCargoModule(..)
            | Menu::Docking
            | Menu::SpaceTravel
            | Menu::Recharge
            | Menu::Generator
            | Menu::Handcrank => &[],
        }
    }
}

/// A player's terminal screen, over its minimap. While it is open the controller works its menu instead of the player.
#[derive(Component)]
pub(crate) struct TerminalScreen {
    pub(crate) open: bool,
    menu: Menu,
    /// Index in the entries of `menu`
    selected: usize,
    /// The menus that were opened to get to `menu`, with what was selected in each, so back can return to them
    parents: Vec<(Menu, usize)>,
    /// The interactable of the on-board battery the screen belongs to, with a BatteryCharge
    battery: Option<Entity>,
    /// The ship module the terminal is in, with a RawStorage
    module: Option<Entity>,
    charging: Option<Charge>,
    /// While charging the personal battery from the on-board one
    full_charge: Option<FullCharge>,
    /// Charge that is due to move but is less than a whole unit yet
    charge_due: f32,
    /// How the last task went, shown under the menu until the player does something else
    message: Option<String>,
    /// The module the panel is in has a Handcrank
    handcrank: bool,
    /// While handcranking
    crank: Crank,
}

/// One of the two handles of the handcrank, turned round by a stick
#[derive(Default, Clone, Copy)]
struct CrankHandle {
    /// Which way the stick pointed last frame, in radians, while it was pushed out far enough
    stick: Option<f32>,
    /// How far the handle has turned, in radians, counterclockwise
    angle: f32,
    /// How fast it turns, in rad/s counterclockwise
    speed: f32,
}

impl CrankHandle {
    /// Follows `stick` round for `seconds`. Let go of, the handle spins down.
    fn turn(&mut self, stick: Vec2, seconds: f32) {
        if seconds <= 0. {
            return;
        }
        if stick.length() < CRANK_REACH {
            self.stick = None;
            self.speed *= (-seconds / CRANK_SPIN_DOWN_SECONDS).exp();
            self.angle += self.speed * seconds;
            return;
        }
        let at = stick.to_angle();
        // The shortest way round from where it was, as a stick can't go half a turn in a frame
        let delta = self.stick.map_or(0., |last| (at - last + PI).rem_euclid(TAU) - PI);
        self.stick = Some(at);
        self.angle += delta;
        let follow = 1. - (-seconds / CRANK_SMOOTH_SECONDS).exp();
        self.speed += (delta / seconds - self.speed) * follow;
    }

    /// Either way round, so jiggling a stick back and forth evens out to nothing
    fn turns_per_second(&self) -> f32 {
        self.speed.abs() / TAU
    }
}

/// The handcrank an astronaut is turning: a handle for each stick, and the charge it has made that is less than a
/// whole unit yet
#[derive(Default, Clone, Copy)]
struct Crank {
    left: CrankHandle,
    right: CrankHandle,
    due: f32,
}

impl Crank {
    /// How fast the dynamo turns: as fast as the slower handle, up to CRANK_MAX_TURNS_PER_SECOND
    fn turns_per_second(&self) -> f32 {
        self.left.turns_per_second().min(self.right.turns_per_second()).min(CRANK_MAX_TURNS_PER_SECOND)
    }
}

/// A module whose battery and generator panels can be handcranked. Only the cargo module the players start in has one.
#[derive(Component)]
pub(crate) struct Handcrank;

impl Default for TerminalScreen {
    fn default() -> Self {
        Self {
            open: false,
            menu: Menu::Root,
            selected: 0,
            parents: Vec::new(),
            battery: None,
            module: None,
            charging: None,
            full_charge: None,
            charge_due: 0.,
            message: None,
            handcrank: false,
            crank: default(),
        }
    }
}

impl TerminalScreen {
    /// Opens a terminal at the top of the root menu, in the ship module `module` if it is in one, which has a
    /// Handcrank if `handcrank`
    pub(crate) fn open_terminal(&mut self, module: Option<Entity>, handcrank: bool) {
        *self = Self { open: true, module, handcrank, ..default() };
    }

    /// Says that the module has no power, for a panel in it that needs power to be used
    pub(crate) fn open_power_off(&mut self, module: Entity) {
        *self = Self { open: true, menu: Menu::PowerOff, module: Some(module), ..default() };
    }

    /// The screen only says "Power off": the module it is in has no power. The battery and the handcrank work
    /// without it, so that is how a module gets its power back.
    pub(crate) fn shows_power_off(&self, powered: &Query<(), With<Powered>>) -> bool {
        self.menu == Menu::PowerOff
            || !matches!(self.menu, Menu::Battery | Menu::Handcrank) && self.module.is_some_and(|module| !powered.contains(module))
    }

    /// Opens the screen of an on-board battery, in a module that has a Handcrank if `handcrank`
    pub(crate) fn open_battery(&mut self, battery: Entity, handcrank: bool) {
        *self = Self { open: true, menu: Menu::Battery, battery: Some(battery), handcrank, ..default() };
    }

    /// The ship module the player is piloting from this screen, if it is
    pub(crate) fn piloted(&self) -> Option<Entity> {
        self.module.filter(|_| self.open && self.menu == Menu::Pilot)
    }

    /// The screen is hidden, so the minimap under it shows the ship being piloted, see camera.rs. Without power it
    /// says "Power off" instead.
    fn shows_ship(&self, powered: &Query<(), With<Powered>>) -> bool {
        self.piloted().is_some() && !self.shows_power_off(powered)
    }

    /// The sticks turn the handcrank, see handcrank_batteries
    pub(crate) fn cranking(&self) -> bool {
        self.open && self.menu == Menu::Handcrank
    }

    /// The screen turns a handcrank fast enough to make charge, see module_hud.rs. It is the handcrank of the module the
    /// astronaut is inside of, as it charges the battery there, see handcrank_batteries. Not always the screen's
    /// `module`, as a battery panel's screen has none.
    pub(crate) fn handcranking(&self) -> bool {
        self.cranking() && self.crank.turns_per_second() >= CRANK_LIT_TURNS_PER_SECOND
    }
}

#[derive(Resource)]
pub(crate) struct TerminalFonts(pub(crate) Arc<Fonts>);

/// The ui node that shows a player's screen, see PlayerParts
#[derive(Component)]
struct TerminalUi;

/// The text font, see TEXT_FONTS, regular and bold, with the symbol fonts after it for the icons it doesn't have, see
/// icon. The icons are drawn in the color of the text, like the rest of it.
/// The text font comes first in each list, as the first font in a list with a character draws it, and the symbol
/// fonts have letters too, which are not monospace.
fn load_terminal_font(mut commands: Commands) {
    let source = SystemSource::new();
    let families: Vec<FamilyName> = TEXT_FONTS.iter()
        .map(|family| FamilyName::Title(family.to_string()))
        .chain([FamilyName::Monospace])
        .collect();
    let load = |families: &[FamilyName], properties: &Properties| -> Option<TerminalFont> {
        let data = source.select_best_match(families, properties).ok()?.load().ok()?.copy_font_data()?;
        // Font::new wants &'static [u8]; leaking once at startup is fine here.
        TerminalFont::new(Box::leak(data.to_vec().into_boxed_slice()))
    };
    let symbols = || -> Vec<TerminalFont> {
        // Whichever of them the system has
        SYMBOL_FONTS.iter().filter_map(|family| load(&[FamilyName::Title(family.to_string())], &Properties::new())).collect()
    };
    let regular = Properties::new();
    let bold = *Properties::new().weight(Weight::BOLD);

    // The text font is also the last resort, for what none of the fonts have
    let mut fonts = Fonts::new(load(&families, &regular).expect("no monospace font found"), FONT_PX);
    let symbol_fonts = symbols();
    if symbol_fonts.is_empty() {
        warn!("No symbol font found, the terminal icons won't show");
    }
    fonts.add_regular_fonts(load(&families, &regular).into_iter().chain(symbol_fonts));
    fonts.add_bold_fonts(load(&families, &bold).into_iter().chain(symbols()));
    commands.insert_resource(TerminalFonts(Arc::new(fonts)));
}

/// The symbol in front of a menu entry, so what it is about is seen at a glance. Each is two characters wide, as is
/// the blank for an entry without one, so the names line up.
fn icon(command: Command) -> &'static str {
    match command {
        Command::Open(menu) => match menu {
            Menu::Ship => "🚀",
            Menu::InventoryCategory | Menu::ModuleInventory => "📦",
            Menu::AstronautInventory => "🎒",
            Menu::Craft => "🔧",
            Menu::Upgrade => "🔼",
            Menu::BuildShipModule | Menu::ChooseShipModule(..) | Menu::ChooseCargoModule(..) => "🔨",
            Menu::SpaceTravel => "🌠",
            Menu::OperationPanels => "📟",
            Menu::Pilot => "🎮",
            Menu::Docking => "🔗",
            Menu::Recharge => "🔋",
            Menu::Generator => "⚡",
            Menu::Camera => "📷",
            Menu::Handcrank => "🔄",
            Menu::Root | Menu::Battery | Menu::PowerOff => "  ",
        },
        Command::Charge(Charge::Personal) => "🔋",
        Command::Charge(Charge::OnBoard) => "🔌",
        Command::Do(task) => match task {
            Task::Craft(_) => "🔧",
            Task::MoveToModule => "📥",
            Task::View(_) => "📷",
            Task::Upgrade(_) => "🔼",
            Task::DistressCall => "📡",
            Task::RepairModule => "🔧",
            Task::ToggleDrillStation | Task::ToggleShipDrill => "🔩",
            Task::RunGenerator(_) => "⚡",
            Task::StartShipModule(..) => "🔨",
            Task::ToggleAutobuild => "🤖",
            Task::Dock => "🔗",
            Task::Travel => "🚀",
        },
        Command::Disabled => "  ",
    }
}

/// The selected entry of a menu: light green on dark green, the colors of the art, and bold, which reads more easily
/// than the text turned round
pub(crate) fn highlighted(line: Line<'_>) -> Line<'_> {
    line.fg(HIGHLIGHT_TEXT).bg(HIGHLIGHT_BACKGROUND).bold()
}

/// Spawns a player's screen the first time it opens a terminal, then shows and hides it. It is hidden while
/// piloting, so the minimap under it shows the ship.
/// It is never despawned: bevy_tui_texture drops a font's glyphs from the GPU when its last terminal
/// goes, but keeps believing they are there, so a new terminal with the same font draws without them.
fn show_terminals(
    mut commands: Commands,
    // Every frame, not only when the screen changes, as the ship can lose its power while it is piloted
    mut players: Query<(&TerminalScreen, &mut PlayerParts)>,
    fonts: Res<TerminalFonts>,
    mut terminal_uis: Query<&mut Visibility, With<TerminalUi>>,
    cameras: Query<&Camera>,
    powered: Query<(), With<Powered>>,
) {
    for (screen, mut parts) in &mut players {
        if let Some(mut visibility) = parts.terminal.and_then(|terminal| terminal_uis.get_mut(terminal).ok()) {
            let shown = screen.open && !screen.shows_ship(&powered);
            visibility.set_if_neq(if shown { Visibility::Inherited } else { Visibility::Hidden });
            continue;
        }
        if !screen.open {
            continue;
        }

        let Some(size) = cameras.get(parts.minimap).ok().and_then(Camera::physical_viewport_size) else {
            continue;
        };
        // As many characters as fit on the minimap
        let cols = (size.x / fonts.0.min_width_px()) as u16;
        let rows = (size.y / fonts.0.height_px()) as u16;
        let terminal = commands.spawn((
            TuiRequest::ui(cols, rows, fonts.0.clone()),
            Node {
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
            // Ui for this camera is laid out in its viewport, and drawn on top of what the camera shows
            UiTargetCamera(parts.minimap),
            TerminalUi,
        )).id();
        parts.terminal = Some(terminal);
    }
}

/// The screen is a whole number of characters, so it is not quite the shape of the minimap.
/// By default the image keeps its shape and leaves a gap, so it is stretched to cover the minimap instead.
fn stretch_terminal(mut images: Query<&mut ImageNode, (With<TerminalUi>, Added<ImageNode>)>) {
    for mut image in &mut images {
        image.image_mode = NodeImageMode::Stretch;
    }
}

/// D-pad up and down move through the menu, South (A / cross) chooses, and East (B / circle) goes back.
/// Back from the root menu closes the terminal.
fn choose_in_terminals(
    mut commands: Commands,
    mut players: Query<(Entity, &ControllerInput, &mut TerminalScreen, &InWorld, &Transform, &mut RawStorage, &mut Player, &mut Upgrades)>,
    mut modules: Query<(Entity, &mut RawStorage, &InWorld, &Transform), Without<TerminalScreen>>,
    ship_charge: ShipCharge,
    mut cargo_holds: Query<(&InWorld, &mut CargoInventory)>,
    powered: Query<(), With<Powered>>,
    interactables: Query<(&Interactable, Option<&ChildOf>)>,
    derelicts: Query<Has<Identified>, With<Derelict>>,
    worlds: NonSend<PhysicsWorlds>,
    mut main_view: ResMut<MainView>,
    sandbox: Res<Sandbox>,
    free: Res<FreeMode>,
    mut distress_calls: MessageWriter<DistressCall>,
    mut machines: Machines,
    mut victories: MessageWriter<Victory>,
) {
    let views = Views::new(&interactables, &derelicts, &machines.nicknames, &machines.roles, &worlds, &main_view);
    // The charge of each astronaut's battery, for the handheld batteries that count towards a ship's, see ShipCharge
    let handheld: HashMap<Entity, u32> = players.iter().map(|(entity, .., player, _)| (entity, player.power as u32)).collect();
    for (_, controller_input, mut screen, in_world, transform, mut carried, mut player, mut upgrades) in &mut players {
        if !screen.open {
            continue;
        }
        // Without power only back works, and it closes the screen
        if screen.shows_power_off(&powered) {
            if controller_input.menu_back {
                screen.open = false;
            }
            continue;
        }
        let module = machines.kind(&worlds, screen.module);
        let capabilities = machines.capabilities(&worlds, screen.module);
        // The other modules are tethered to it, so the modules are looked up as the player isn't one of them
        let ice_in = |entity| modules.get(entity).ok().map(|(_, stored, ..)| stored.count(RawMaterial::Ice));
        let fuel = Fuel::new(screen.module.map_or(0, |module| spacecraft::tethered_ice(&worlds, module, ice_in)), free.0);
        let spacecraft = machines.spacecraft(&worlds, screen.module);
        let drill = machines.ship_drill_on(&worlds, screen.module);
        let ports = screen.module.and_then(|module| machines.extension_ports.get(module).ok());
        let ship_ports = machines.ship_ports(&worlds, screen.module);
        let context = MenuContext {
            views: &views,
            module,
            capabilities,
            spacecraft: &spacecraft,
            fuel,
            ports,
            ship_ports: &ship_ports,
            handcrank: screen.handcrank,
            drill,
        };
        let entries = screen.menu.current_entries(&context);
        drop(context);
        drop(ship_ports);
        let Some(task) = choose_in_terminal(controller_input, &mut screen, &entries) else {
            continue;
        };
        // Moving the main view needs no ship module
        if let Task::View(id) = task {
            main_view.0 = id;
            continue;
        }
        // Sending one only needs the terminal to have power
        if let Task::DistressCall = task {
            distress_calls.write(DistressCall);
            screen.message = Some("Distress call sent. Something is coming.".into());
            continue;
        }
        // A drill station has no storage, so it is done before that is looked for
        if let Task::ToggleShipDrill = task {
            if let Some(drill) = machines.ship_drill(&worlds, screen.module)
                && let Ok(mut drill) = machines.drills.get_mut(drill)
            {
                drill.on = !drill.on;
                screen.message = Some(if drill.on { "Drill on." } else { "Drill off." }.into());
            }
            continue;
        }
        // Paid with what the player carries, as long as the ship has the charge it needs, which stays where it is.
        // Free in free mode.
        if let Task::RepairModule = task {
            if let Some(module) = screen.module
                && let Ok(&NeedsRepair { cost, power }) = machines.broken.get(module)
            {
                let name = capitalized(&machines.name(module));
                let charge = ship_charge.of(&worlds, module, |holder| handheld.get(&holder).copied().unwrap_or(0));
                screen.message = Some(if !free.0 && !can_afford(cost, &[&mut *carried]) {
                    "You don't carry what it takes to repair it.".into()
                } else if !free.0 && charge < power {
                    format!("Not enough power: {charge} of {power}. Charge it, or connect charged modules.")
                } else {
                    if !free.0 {
                        pay(cost, &mut [&mut *carried]);
                    }
                    commands.entity(module).remove::<NeedsRepair>();
                    format!("{name} repaired.")
                });
            }
            continue;
        }
        if let Task::ToggleDrillStation = task {
            if let Some(mut station) = screen.module.and_then(|module| machines.drill_stations.get_mut(module).ok()) {
                station.on = !station.on;
                screen.message = Some(if station.on { "Drill station on." } else { "Drill station off." }.into());
            }
            continue;
        }
        // The generator of the ship, wherever on it that is
        if let Task::RunGenerator(run) = task {
            let generator = machines.ship_generator(&worlds, screen.module);
            if let Some(mut generator) = generator.and_then(|generator| machines.generators.get_mut(generator).ok()) {
                generator.running = run;
                screen.message = Some(if run { "Generator started." } else { "Generator stopped." }.into());
            }
            continue;
        }
        // The blueprint takes its raw materials later, see ship_modules.rs
        if let Task::StartShipModule(ship_module, index, built) = task {
            if let Ok(mut ports) = machines.extension_ports.get_mut(ship_module)
                && ports.start(index, built)
            {
                let side = ports.ports[index].name.title().to_lowercase();
                screen.message = Some(format!("{} blueprint on the {side} port.", built.name()));
            }
            // Back to the ports, where it shows, past the menu of the small modules from the one of the cargo modules
            while let Some((menu, selected)) = screen.parents.pop() {
                screen.menu = menu;
                screen.selected = selected;
                if menu == Menu::BuildShipModule {
                    break;
                }
            }
            continue;
        }
        if let Task::ToggleAutobuild = task {
            // For every module of the ship, as any one that has it on feeds them all
            let ship = machines.ship_modules(&worlds, screen.module);
            let on = !ship.iter().any(|module| machines.extension_ports.get(*module).is_ok_and(|ports| ports.autobuild));
            for module in ship {
                if let Ok(mut ports) = machines.extension_ports.get_mut(module) {
                    ports.autobuild = on;
                }
            }
            screen.message = Some(if on { "Autobuild on." } else { "Autobuild off." }.into());
            continue;
        }
        // Docked in ship_modules.rs, before the sensors look again
        if let Task::Dock = task {
            if let Some(mut ports) = screen.module.and_then(|module| machines.extension_ports.get_mut(module).ok()) {
                ports.dock = true;
                screen.message = Some("Docked.".into());
            }
            continue;
        }
        let Some((module, module_world, module_transform)) = screen.module
            .and_then(|module| modules.get(module).ok())
            .map(|(module, _, module_world, module_transform)| (module, module_world.0, *module_transform))
        else {
            screen.message = Some("No ship module connected.".into());
            continue;
        };
        // What the whole ship stores, the module's own first, which crafting and upgrades take from together
        let ship = machines.ship_modules(&worlds, Some(module));
        let mut ship_storages: Vec<(Entity, Mut<RawStorage>)> = modules.iter_mut()
            .filter(|(entity, ..)| ship.contains(entity))
            .map(|(entity, stored, ..)| (entity, stored))
            .collect();
        ship_storages.sort_by_key(|(entity, _)| *entity != module);
        let mut stores: Vec<&mut RawStorage> = ship_storages.iter_mut().map(|(_, stored)| &mut **stored).collect();
        screen.message = Some(match task {
            Task::Craft(recipe) => {
                // The cargo hold of the module, which the terminal is inside of along with the player
                let holds = cargo_holds.iter_mut().filter(|(hold_world, _)| hold_world.0 == in_world.0);
                craft(recipe, &mut stores, holds.map(|(_, hold)| hold), free.0)
            }
            // Into the module's own storage first, and what doesn't fit there into the others of the ship, as the
            // lifeboat stores nothing
            Task::MoveToModule => match stores.iter_mut().map(|store| carried.move_into(store)).sum::<u32>() {
                0 if carried.total() == 0 => "You carry no raw materials.".into(),
                0 => "The ship has no room for what you carry.".into(),
                moved => {
                    let position = world_to_meters(in_world.0, transform.translation.truncate());
                    commands.trigger(Gain { world: in_world.0, position, amount: moved, material: None });
                    // And on the outside of the module, for whoever watches it from where it floats
                    let position = world_to_meters(module_world, module_transform.translation.truncate());
                    commands.trigger(Gain { world: module_world, position, amount: moved, material: None });
                    format!("Moved {moved} to the ship module.")
                }
            },
            Task::Upgrade(upgrade) => {
                apply_upgrade(upgrade, &mut stores, &mut player, &mut upgrades, &mut carried, sandbox.0 || free.0)
            }
            // Only there to choose when the spacecraft can travel. The ice stays where it is, as the game carries on.
            Task::Travel => {
                victories.write(Victory);
                "The spacecraft travels!".into()
            }
            Task::View(_)
            | Task::DistressCall
            | Task::RepairModule
            | Task::ToggleDrillStation
            | Task::ToggleShipDrill
            | Task::RunGenerator(_)
            | Task::StartShipModule(..)
            | Task::ToggleAutobuild
            | Task::Dock => {
                unreachable!("handled above")
            }
        });
    }
}

/// Makes `recipe` from what `stores` have together, and puts it in the first of `holds` with room for it. Gives how it
/// went.
fn craft<'a>(
    recipe: Recipe,
    stores: &mut [&mut RawStorage],
    mut holds: impl Iterator<Item = Mut<'a, CargoInventory>>,
    free: bool,
) -> String {
    let name = equipment_name(recipe.equipment());
    if !free && !recipe.can_afford(stores) {
        return format!("Not enough materials for {name}.");
    }
    if !holds.any(|mut hold| hold.put(recipe.equipment())) {
        return "The cargo hold is full.".into();
    }
    if !free {
        recipe.pay(stores);
    }
    format!("{name} is in the cargo hold.")
}

/// Gives `player` the next level of the upgrade, paid for from what `stores` have together, or for free in sandbox
/// mode and free mode. Gives how it went.
fn apply_upgrade(
    upgrade: Upgrade,
    stores: &mut [&mut RawStorage],
    player: &mut Player,
    upgrades: &mut Upgrades,
    carried: &mut RawStorage,
    free: bool,
) -> String {
    let level = upgrades.level(upgrade);
    if level >= upgrade.max_level() {
        return format!("{} is fully upgraded.", upgrade.name());
    }
    if !free {
        let cost = upgrade.cost(level + 1);
        if !can_afford(&cost, stores) {
            return format!("Not enough materials for {}.", upgrade.name());
        }
        pay(&cost, stores);
    }
    upgrades.raise(upgrade);
    match upgrade {
        Upgrade::EquipmentSlot => {
            player.equipment_slots += 1;
            format!("You can carry {} pieces of equipment now.", player.equipment_slots)
        }
        Upgrade::Storage => {
            carried.grow(ASTRONAUT_CAPACITY_PER_UPGRADE);
            format!("You can carry {} of each raw material now.", carried.capacity(RawMaterial::Metal))
        }
        Upgrade::Drill | Upgrade::Claw => format!("{} is at level {} of {} now.", upgrade.name(), level + 1, upgrade.max_level()),
    }
}

/// Works the menu, and gives the task the player chose, if any
fn choose_in_terminal(controller_input: &ControllerInput, screen: &mut TerminalScreen, entries: &[(String, Command)]) -> Option<Task> {
    // The list can get shorter while it is shown, when a module goes
    screen.selected = screen.selected.min(entries.len().saturating_sub(1));
    if controller_input.menu_move != IVec2::ZERO || controller_input.menu_select || controller_input.menu_back {
        screen.message = None;
    }

    if controller_input.menu_move.y != 0 && !entries.is_empty() {
        let moved = screen.selected as i32 + controller_input.menu_move.y;
        screen.selected = moved.rem_euclid(entries.len() as i32) as usize;
    }

    if controller_input.menu_select && !entries.is_empty() {
        let (_name, command) = &entries[screen.selected];
        match *command {
            Command::Open(menu) => {
                let parent = (screen.menu, screen.selected);
                screen.parents.push(parent);
                screen.menu = menu;
                screen.selected = 0;
            }
            Command::Charge(charge) => {
                screen.charging = if screen.charging == Some(charge) { None } else { Some(charge) };
            }
            Command::Do(task) => return Some(task),
            Command::Disabled => {}
        }
    } else if controller_input.menu_back {
        match screen.parents.pop() {
            Some((menu, selected)) => {
                screen.menu = menu;
                screen.selected = selected;
            }
            None => screen.open = false,
        }
    }
    None
}

/// Moves charge from one battery to the other while charging, and stops when there is nothing more to move
fn charge_batteries(
    time: Res<Time>,
    mut players: Query<(&mut TerminalScreen, &mut Player)>,
    mut batteries: Query<&mut BatteryCharge>,
    mut tried_empty: MessageWriter<BatteryEmpty>,
) {
    for (mut screen, mut player) in &mut players {
        let Some(charge) = screen.charging.filter(|_| screen.open) else {
            // Only written when it differs, since writing marks the screen as changed, see show_terminals
            if screen.charging.is_some() || screen.charge_due != 0. || screen.full_charge.is_some() {
                screen.charging = None;
                screen.charge_due = 0.;
                screen.full_charge = None;
            }
            continue;
        };
        let Some(mut on_board) = screen.battery.and_then(|battery| batteries.get_mut(battery).ok()) else {
            continue;
        };
        // The charge in the battery it comes from, and the charge and capacity of the one it goes to
        let (from, to, capacity) = match charge {
            Charge::Personal => (on_board.0, player.power as u32, player.capacity() as u32),
            Charge::OnBoard => (player.power as u32, on_board.0, ON_BOARD_CAPACITY),
        };
        if from == 0 || to >= capacity {
            // Charging from an empty on-board battery makes it blink, see battery_indicator.rs
            if from == 0 && charge == Charge::Personal && let Some(battery) = screen.battery {
                tried_empty.write(BatteryEmpty(battery));
            }
            screen.charging = None;
            screen.full_charge = None;
            continue;
        }

        let wanted = match charge {
            Charge::Personal => {
                let full_charge = screen.full_charge.get_or_insert_with(|| FullCharge::new(&player));
                full_charge.step(&player, time.delta_secs()) as u32
            }
            Charge::OnBoard => {
                screen.charge_due += CHARGE_RATE * time.delta_secs();
                let wanted = screen.charge_due as u32;
                screen.charge_due -= wanted as f32;
                wanted
            }
        };
        let moved = wanted.min(from).min(capacity - to);
        // Never more than the personal battery has, or has room for, so it fits in its u16
        match charge {
            Charge::Personal => {
                on_board.0 -= moved;
                player.power += moved as u16;
            }
            Charge::OnBoard => {
                player.power -= moved as u16;
                on_board.0 += moved;
            }
        }
    }
}

fn draw_terminals(
    players: Query<(&TerminalScreen, &Player, &RawStorage, &PlayerParts, &Upgrades, &InWorld)>,
    mut terminals: Query<&mut Tui, With<TerminalUi>>,
    batteries: Query<&BatteryCharge>,
    on_board: Query<(&InWorld, &BatteryCharge)>,
    storages: Query<&RawStorage>,
    powered: Query<(), With<Powered>>,
    interactables: Query<(&Interactable, Option<&ChildOf>)>,
    derelicts: Query<Has<Identified>, With<Derelict>>,
    worlds: NonSend<PhysicsWorlds>,
    main_view: Res<MainView>,
    sandbox: Res<Sandbox>,
    free: Res<FreeMode>,
    machines: Machines,
    mut flashed: ResMut<FlashedPorts>,
    ship_charge: ShipCharge,
) {
    flashed.0.clear();
    let views = Views::new(&interactables, &derelicts, &machines.nicknames, &machines.roles, &worlds, &main_view);
    // An astronaut tethered to a module isn't one, so what it carries isn't fuel
    let ice_in = |entity| storages.get(entity).ok().filter(|_| !players.contains(entity)).map(|stored| stored.count(RawMaterial::Ice));
    // What the whole ship the screen's module is part of stores together, not what the astronauts tethered to it carry
    let ship_stored = |screen: &TerminalScreen| {
        let ship = machines.ship_modules(&worlds, screen.module);
        let stored: Vec<&RawStorage> = ship.iter()
            .filter(|entity| !players.contains(**entity))
            .filter_map(|entity| storages.get(*entity).ok())
            .collect();
        (!stored.is_empty()).then(|| RawStorage::pooled(stored))
    };
    for (screen, player, carried, parts, upgrades, in_world) in &players {
        let Some(tui) = parts.terminal.and_then(|terminal| terminals.get_mut(terminal).ok()) else {
            continue;
        };
        if !screen.open || screen.shows_ship(&powered) {
            continue;
        }
        if screen.shows_power_off(&powered) {
            draw_power_off(tui, machines.screen_title(screen.module));
            continue;
        }
        match screen.menu {
            Menu::AstronautInventory => draw_inventory(tui, "Astronaut inventory", Some(carried)),
            Menu::ModuleInventory => draw_inventory(tui, "Ship module inventory", ship_stored(screen).as_ref()),
            // Hidden while piloting, see shows_ship
            Menu::Pilot => {}
            Menu::Handcrank => {
                let charge = on_board.iter().find(|(battery_world, _)| battery_world.0 == in_world.0);
                draw_handcrank(tui, &screen.crank, charge.map(|(_, charge)| charge.0));
            }
            Menu::Recharge => {
                let charge = on_board.iter().find(|(battery_world, _)| battery_world.0 == in_world.0);
                draw_recharge(tui, charge.map(|(_, charge)| charge.0));
            }
            _ => {
                let stored = ship_stored(screen);
                let module = machines.kind(&worlds, screen.module);
                let fuel = Fuel::new(screen.module.map_or(0, |module| spacecraft::tethered_ice(&worlds, module, ice_in)), free.0);
                let spacecraft = machines.spacecraft(&worlds, screen.module);
                let drill = machines.ship_drill_on(&worlds, screen.module);
                let ports = screen.module.and_then(|module| machines.extension_ports.get(module).ok());
                let ship_ports = machines.ship_ports(&worlds, screen.module);
                let context = MenuContext {
                    views: &views,
                    module,
                    capabilities: machines.capabilities(&worlds, screen.module),
                    spacecraft: &spacecraft,
                    fuel,
                    ports,
                    ship_ports: &ship_ports,
                    handcrank: screen.handcrank,
                    drill,
                };
                let entries = screen.menu.current_entries(&context);
                // The port the screen is about flashes in deep space
                match (screen.menu, entries.get(screen.selected).map(|(_, command)| *command)) {
                    (Menu::ChooseShipModule(module, index) | Menu::ChooseCargoModule(module, index), _)
                    | (_, Some(Command::Open(Menu::ChooseShipModule(module, index)))) => flashed.0.push((module, index)),
                    _ => {}
                }
                let details = match screen.menu {
                    Menu::Root if matches!(module, ModuleKind::Broken) => screen.module
                        .and_then(|module| machines.broken.get(module).ok())
                        .map(|needs| {
                            let handheld = |holder| players.get(holder).map_or(0, |(_, player, ..)| player.power as u32);
                            let charge = screen.module.map_or(0, |module| ship_charge.of(&worlds, module, handheld));
                            repair_status(carried, needs, charge, free.0)
                        }),
                    Menu::SpaceTravel => Some(requirements(&spacecraft, fuel)),
                    Menu::BuildShipModule => Some(ship_module_status(&ship_ports)),
                    Menu::Docking => ports.map(|ports| docking_status(ports.sensor)),
                    // The same ice as for the spacecraft's fuel
                    Menu::Generator => machines.ship_generator(&worlds, screen.module)
                        .and_then(|generator| machines.generators.get(generator).ok())
                        .map(|generator| generator_status(generator, fuel.ice)),
                    _ => None,
                };
                draw_terminal(screen, tui, player, &batteries, stored.as_ref(), upgrades, &entries, sandbox.0, free.0, details, machines.screen_title(screen.module));
            }
        }
    }
}

/// A bar for each raw material, and one for how full the storage is. `storage` is None when there is nothing to show.
fn draw_inventory(mut tui: Mut<Tui>, title: &str, storage: Option<&RawStorage>) {
    tui.draw(|frame| {
        let block = Block::bordered().title(title);
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        let Some(storage) = storage else {
            frame.render_widget(Paragraph::new("No ship module connected."), inside);
            return;
        };

        // A gauge for each material, out of the room there is for it
        let rows = Layout::vertical([Constraint::Length(3); RawMaterial::ALL.len()]).split(inside);
        for (material, row) in RawMaterial::ALL.into_iter().zip(rows.iter()) {
            let (count, capacity) = (storage.count(material), storage.capacity(material));
            let full = storage.is_full(material);
            let title = if full { format!("{} (full)", material_name(material)) } else { material_name(material).to_owned() };
            // The color of the material, as on the storage bars, or red once it is full
            let color = material_color(material).to_srgba();
            let [r, g, b] = [color.red, color.green, color.blue].map(|channel| (channel * 255.).round() as u8);
            let gauge = Gauge::default()
                .block(Block::bordered().title(title))
                .gauge_style(if full { Style::new().red() } else { Style::new().fg(ratatui::style::Color::Rgb(r, g, b)) })
                .ratio((count as f64 / capacity.max(1) as f64).min(1.))
                .label(format!("{count} / {capacity}"));
            frame.render_widget(gauge, *row);
        }
    });
}

/// "Power off", under what the module is called, so a derelict tells what it is even without power
fn draw_power_off(mut tui: Mut<Tui>, title: Option<String>) {
    tui.draw(|frame| {
        let block = Block::bordered().title(title.unwrap_or_else(|| "Terminal".to_owned()));
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        // In the middle of the screen
        let [middle] = Layout::vertical([Constraint::Length(1)]).flex(Flex::Center).areas(inside);
        frame.render_widget(Paragraph::new("Power off").centered(), middle);
    });
}

fn material_name(material: RawMaterial) -> &'static str {
    match material {
        RawMaterial::ElectronicCircuit => "Electronic circuits",
        RawMaterial::Metal => "Metal",
        RawMaterial::Ice => "Ice",
    }
}

fn draw_terminal(
    screen: &TerminalScreen,
    mut tui: Mut<Tui>,
    player: &Player,
    batteries: &Query<&BatteryCharge>,
    stored: Option<&RawStorage>,
    upgrades: &Upgrades,
    entries: &[(String, Command)],
    sandbox: bool,
    free: bool,
    // What goes under the menu when nothing selected in it has anything to show there
    details: Option<Paragraph<'static>>,
    // What the screen is called where it has no title of its own, as in Cargo module "Agnes"
    screen_title: Option<String>,
) {
    let lines: Vec<Line> = entries.iter().enumerate()
        .map(|(index, (name, command))| {
            let charging = matches!(command, Command::Charge(charge) if screen.charging == Some(*charge));
            let name = if charging { format!("{name} (charging)") } else { name.to_string() };
            let line = Line::from(format!("{} {} {name} ", if index == screen.selected { "▶" } else { " " }, icon(*command)));
            match (index == screen.selected, command) {
                (_, Command::Disabled) if index != screen.selected => line.dark_gray(),
                (true, _) => highlighted(line),
                _ => line,
            }
        })
        .collect();
    let on_board = screen.battery.and_then(|battery| batteries.get(battery).ok());
    // What the selected recipe or upgrade takes
    let needs = match entries.get(screen.selected) {
        Some((_, Command::Do(Task::Craft(recipe)))) => {
            Some(needs(if free { "Needs, free in free mode" } else { "Needs" }, recipe.cost(), stored))
        }
        Some((_, Command::Do(Task::StartShipModule(.., module)))) => {
            Some(needs(if free { "Needs, free in free mode" } else { "Needs" }, module.cost(), stored))
        }
        Some((_, Command::Do(Task::Upgrade(upgrade)))) => {
            let (level, max) = (upgrades.level(*upgrade), upgrade.max_level());
            Some(if level >= max {
                Paragraph::new("Fully upgraded").block(Block::bordered().title(format!("Level {level} of {max}")))
            } else {
                // Shown in sandbox mode and free mode too, so the costs can be tried out, but nothing is paid there
                let free = match (free, sandbox) {
                    (true, _) => ", free in free mode",
                    (false, true) => ", free in sandbox",
                    (false, false) => "",
                };
                needs(&format!("Level {} of {max} needs{free}", level + 1), &upgrade.cost(level + 1), stored)
            })
        }
        _ => None,
    }
    .or(details);
    let message = screen.message.clone();

    tui.draw(|frame| {
        let title = match screen.menu {
            Menu::Craft => "Craft item".to_owned(),
            Menu::Camera => "Camera".to_owned(),
            Menu::Upgrade => "Upgrade astronaut".to_owned(),
            Menu::BuildShipModule => "Build ship module".to_owned(),
            Menu::ChooseShipModule(..) => "Choose ship module".to_owned(),
            Menu::ChooseCargoModule(..) => "Choose cargo module".to_owned(),
            Menu::Docking => "Docking".to_owned(),
            Menu::SpaceTravel => "Space travel".to_owned(),
            Menu::Recharge => "Recharge astronauts".to_owned(),
            Menu::Generator => "Generator".to_owned(),
            _ => screen_title.unwrap_or_else(|| "Terminal".to_owned()),
        };
        let menu = Paragraph::new(lines).block(Block::bordered().title(title));
        // The menu, what goes with it under that, and how the last task went at the bottom
        let [menu_area, details_area, message_area] = Layout::vertical([
            Constraint::Length(entries.len() as u16 + 2),
            Constraint::Fill(1),
            Constraint::Length(message.is_some() as u16),
        ])
        .areas(frame.area());
        frame.render_widget(menu, menu_area);

        if let Some(on_board) = on_board {
            // A gauge for each battery
            let [personal_area, on_board_area] =
                Layout::vertical([Constraint::Length(3), Constraint::Length(3)]).areas(details_area);
            let gauge = battery_gauge("Personal battery", player.power as u32, player.capacity() as u32);
            frame.render_widget(gauge, personal_area);
            frame.render_widget(battery_gauge("On-board battery", on_board.0, ON_BOARD_CAPACITY), on_board_area);
        }
        if let Some(needs) = needs {
            frame.render_widget(needs, details_area);
        }
        if let Some(message) = message {
            frame.render_widget(Paragraph::new(message), message_area);
        }
    });
}

/// A line for each raw material something costs, with how many the ship module has. Red where it has too few.
/// Whether the generator runs, the ice there is for it, and how far along it is with the ice it is on
fn generator_status(generator: &Generator, ice: u32) -> Paragraph<'static> {
    // Running with no ice to run on is stalled
    let running = match (generator.running, generator.phase) {
        (false, _) => Line::from("Stopped".red()),
        (true, GeneratorPhase::Empty) => Line::from(vec!["Running - ".white(), "Stalled".yellow()]),
        (true, _) => Line::from("Running".green()),
    };
    let (doing, progress) = match generator.phase {
        GeneratorPhase::Empty if !generator.running => ("Idle", None),
        GeneratorPhase::Empty => ("Waiting for ice", None),
        GeneratorPhase::Oxidizing(done) => ("Oxidizing ice into fuel", Some(done)),
        GeneratorPhase::Burning(left) => ("Burning fuel", Some(left)),
    };
    let mut lines = vec![running, Line::from(format!("Ice in storage: {ice}")), Line::from(doing)];
    if let Some(progress) = progress {
        lines.push(Line::from(progress_bar(progress)));
    }
    Paragraph::new(lines).block(Block::bordered().title("Status"))
}

/// A bar of characters, `full` of the way filled, from 0 to 1
fn progress_bar(full: f32) -> String {
    const WIDTH: usize = 20;
    let filled = ((full.clamp(0., 1.) * WIDTH as f32).round() as usize).min(WIDTH);
    format!("[{}{}]", "=".repeat(filled), " ".repeat(WIDTH - filled))
}

/// The Handcrank screen: the two handles turning, how fast the dynamo goes, and how much the on-board battery has.
/// `on_board` is None when the module has no on-board battery.
fn draw_handcrank(mut tui: Mut<Tui>, crank: &Crank, on_board: Option<u32>) {
    tui.draw(|frame| {
        let block = Block::bordered().title("Handcrank");
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        let Some(charge) = on_board else {
            frame.render_widget(Paragraph::new("No on-board battery."), inside);
            return;
        };
        let [text_area, dials_area, dynamo_area, gauge_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(CRANK_DIAL_SIZE.y as u16 + 1),
            Constraint::Length(1),
            Constraint::Length(3),
        ]).areas(inside);
        let text = if charge >= ON_BOARD_CAPACITY { "Färdig-runkad (NNN)" } else { "Runka den där cranken nu Janne! Cleeeeep!" };
        frame.render_widget(Paragraph::new(text), text_area);

        let [left_area, right_area] = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).areas(dials_area);
        // The slower handle is the one holding the dynamo back
        let slower_left = crank.left.turns_per_second() < crank.right.turns_per_second();
        frame.render_widget(crank_dial("Left stick", &crank.left, slower_left), left_area);
        frame.render_widget(crank_dial("Right stick", &crank.right, !slower_left), right_area);

        let pace = crank.turns_per_second() / CRANK_MAX_TURNS_PER_SECOND;
        let dynamo = Line::from(format!("Dynamo {}", progress_bar(pace)));
        frame.render_widget(Paragraph::new(if pace > 0.1 { dynamo.green() } else { dynamo }).centered(), dynamo_area);
        frame.render_widget(battery_gauge("On-board battery", charge, ON_BOARD_CAPACITY), gauge_area);
    });
}

// The wheel of a handle on the Handcrank screen, in characters, and how far its rim is from the middle. Characters are
// about twice as tall as they are wide, so it is twice as wide as it is tall to look round.
const CRANK_DIAL_SIZE: UVec2 = UVec2::new(11, 5);
const CRANK_DIAL_RADIUS: Vec2 = Vec2::new(4., 2.);

/// A handle of the handcrank, `title` over a wheel of dots with the handle where it has turned to. Yellow when it is
/// the `slower` one.
fn crank_dial(title: &str, handle: &CrankHandle, slower: bool) -> Paragraph<'static> {
    let size = CRANK_DIAL_SIZE.as_usizevec2();
    let mut grid = vec![vec![' '; size.x]; size.y];
    let middle = (size / 2).as_vec2();
    // The row and column at `angle` on the rim, counterclockwise from the right, with rows going down
    let at = |angle: f32| {
        let point = middle + Vec2::new(angle.cos(), -angle.sin()) * CRANK_DIAL_RADIUS;
        (point.y.round() as usize, point.x.round() as usize)
    };
    for step in 0..16 {
        let (row, column) = at(step as f32 / 16. * TAU);
        grid[row][column] = '·';
    }
    grid[size.y / 2][size.x / 2] = '+';
    let (row, column) = at(handle.angle);
    grid[row][column] = 'O';

    let mut lines = vec![Line::from(title.to_owned())];
    lines.extend(grid.into_iter().map(|row| Line::from(row.into_iter().collect::<String>())));
    let paragraph = Paragraph::new(lines).centered();
    if slower && handle.turns_per_second() < CRANK_MAX_TURNS_PER_SECOND { paragraph.yellow() } else { paragraph }
}

/// How far along the blueprint on each port of the ship is, and whether autobuild is on
fn ship_module_status(ship_ports: &[ShipPorts]) -> Paragraph<'static> {
    let autobuild = ship_ports.iter().any(|ship| ship.ports.autobuild);
    let mut lines = vec![if autobuild { Line::from("Autobuild: on".green()) } else { Line::from("Autobuild: off") }];
    for (ship, port) in ship_ports.iter().flat_map(|ship| ship.ports.ports.iter().map(move |port| (ship, port))) {
        let PortState::Building { module, .. } = port.state else {
            continue;
        };
        let on = ship.name.as_ref().map_or(String::new(), |name| format!(" ({name})"));
        lines.push(Line::from(format!("{} port{on}: {}", port.name.title(), module.name().to_lowercase())));
        for (material, delivered, needed) in port.progress() {
            let line = Line::from(format!("  {:<18}{:>6}", material_name(material), format!("{delivered}/{needed}")));
            lines.push(if delivered >= needed { line.green() } else { line });
        }
    }
    Paragraph::new(lines).block(Block::bordered().title("Blueprints"))
}

/// What the docking sensors see
fn docking_status(sensor: DockingSensor) -> Paragraph<'static> {
    let lines = match sensor {
        DockingSensor::Nothing => vec![Line::from("Nothing in sensor range")],
        DockingSensor::InRange { distance, degrees } => vec![
            Line::from("Docking port in range".yellow()),
            Line::from(format!("{:<20}{:>8}", "Distance", format!("{distance:.2} m"))),
            Line::from(format!("{:<20}{:>8}", "Angle off", format!("{degrees:.0} deg"))),
            Line::from("Align the ports to dock"),
        ],
        DockingSensor::Aligned { .. } => vec![Line::from("Docking ports aligned - ready to dock".green())],
    };
    Paragraph::new(lines).block(Block::bordered().title("Sensors"))
}

/// A line for each thing the spacecraft needs to travel, green when it has it and red when it doesn't
fn requirements(spacecraft: &Spacecraft, fuel: Fuel) -> Paragraph<'static> {
    let line = |text: String, met: bool| if met { Line::from(text).green() } else { Line::from(text).red() };
    let mut lines: Vec<Line> = SpacecraftPart::ALL.iter()
        .map(|&part| {
            let built = spacecraft.has(part);
            line(format!("{:<20}{:>6}", part.name(), if built { "yes" } else { "no" }), built)
        })
        .collect();
    let ice = format!("{}/{}", fuel.ice, fuel.needed);
    lines.push(line(format!("{:<20}{:>6}", "Ice for fuel", ice), fuel.is_enough()));
    Paragraph::new(lines).block(Block::bordered().title("Requirements"))
}

/// That the module is broken, and what it takes to repair it: the raw materials, out of what the player carries, and
/// the charge, out of what its ship has altogether, `charge`, with a bar that fills up to what it needs
fn repair_status(carried: &RawStorage, needs: &NeedsRepair, charge: u32, free: bool) -> Paragraph<'static> {
    let mut lines = vec![Line::from("This is broken."), Line::from("")];
    lines.extend(needs.cost.iter().map(|&(material, amount)| {
        let have = carried.count(material);
        let line = Line::from(format!("{:<20}{amount:>3}  (have {have})", material_name(material)));
        if free || have >= amount { line } else { line.red() }
    }));
    let power = needs.power;
    let enough = free || charge >= power;
    let filled = (charge.min(power) as usize * POWER_BAR_CELLS).checked_div(power as usize).unwrap_or(POWER_BAR_CELLS);
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(POWER_BAR_CELLS - filled));
    let power_line = Line::from(format!("{:<20}{power:>3}  (have {charge})", "Power"));
    let bar_line = Line::from(format!("{bar}  {}", if enough { "enough" } else { "charge or connect" }));
    lines.extend([Line::from(""), if enough { power_line } else { power_line.red() }, if enough { bar_line.green() } else { bar_line.red() }]);
    let title = if free { "Repair needs, free in free mode" } else { "Repair needs" };
    Paragraph::new(lines).block(Block::bordered().title(title))
}

/// `name` with its first letter capitalized, as in a title
fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn needs(title: &str, cost: &[(RawMaterial, u32)], stored: Option<&RawStorage>) -> Paragraph<'static> {
    let lines: Vec<Line> = cost.iter()
        .map(|&(material, amount)| {
            let have = stored.map_or(0, |stored| stored.count(material));
            let line = Line::from(format!("{:<20}{amount:>3}  (have {have})", material_name(material)));
            if have >= amount { line } else { line.red() }
        })
        .collect();
    Paragraph::new(lines).block(Block::bordered().title(title.to_string()))
}

/// What the Recharge astronauts screen does, and how much the on-board battery has left. `on_board` is None when the
/// module has no on-board battery.
fn draw_recharge(mut tui: Mut<Tui>, on_board: Option<u32>) {
    tui.draw(|frame| {
        let block = Block::bordered().title("Recharge astronauts");
        let inside = block.inner(frame.area());
        frame.render_widget(block, frame.area());
        let Some(charge) = on_board else {
            frame.render_widget(Paragraph::new("No on-board battery."), inside);
            return;
        };
        let [text_area, gauge_area] = Layout::vertical([Constraint::Length(3), Constraint::Length(3)]).areas(inside);
        let text = if charge == 0 { "The on-board battery is empty." } else { "Charging astronauts round the module." };
        frame.render_widget(Paragraph::new(vec![Line::from(text), Line::from("Back stops charging.")]), text_area);
        frame.render_widget(battery_gauge("On-board battery", charge, ON_BOARD_CAPACITY), gauge_area);
    });
}

/// An astronaut's battery charging to full from an on-board battery. It takes FULL_CHARGE_SECONDS however much it
/// needs, starting slowly, speeding up and slowing down again at the end.
#[derive(Clone, Copy)]
struct FullCharge {
    /// The charge it started at
    from: u16,
    seconds: f32,
}

impl FullCharge {
    fn new(player: &Player) -> Self {
        Self { from: player.power, seconds: 0. }
    }

    /// How much to add to the player's battery this frame, `seconds` long, to keep up with the curve
    fn step(&mut self, player: &Player, seconds: f32) -> u16 {
        self.seconds += seconds;
        let t = (self.seconds / FULL_CHARGE_SECONDS).min(1.);
        let eased = t * t * (3. - 2. * t);
        let capacity = player.capacity().max(self.from) as f32;
        let goal = self.from as f32 + (capacity - self.from as f32) * eased;
        (goal.round() as u16).saturating_sub(player.power)
    }
}

/// While an astronaut works the Recharge astronauts screen of a terminal with power, every astronaut outside within
/// RECHARGE_RADIUS of the middle of the module charges to full from the module's on-board battery, see FullCharge. The
/// on-board battery is inside, where the astronaut working the terminal is. A circle round the module shows how far it
/// reaches.
fn recharge_astronauts(
    time: Res<Time>,
    // The astronauts charging, from when they came within reach
    mut charging: Local<HashMap<Entity, FullCharge>>,
    mut players: Query<(Entity, &TerminalScreen, &InWorld, &Transform, &mut Player)>,
    modules: Query<(&InWorld, &Transform), Without<Player>>,
    mut batteries: Query<(&InWorld, &mut BatteryCharge)>,
    powered: Query<(), With<Powered>>,
    mut gizmos: Gizmos,
) {
    let reach = RECHARGE_RADIUS * PIXELS_PER_METER;
    // The world the on-board battery is in, and the world the module is in and where in it
    let operators: Vec<(WorldId, WorldId, Vec2)> = players.iter()
        .filter(|(_, screen, ..)| screen.open && screen.menu == Menu::Recharge && !screen.shows_power_off(&powered))
        .filter_map(|(_, screen, in_world, ..)| {
            let (module_world, module) = modules.get(screen.module?).ok()?;
            Some((in_world.0, module_world.0, module.translation.truncate()))
        })
        .collect();
    let mut in_reach = Vec::new();
    for (inside, world, center) in operators {
        gizmos.circle_2d(center, reach, RECHARGE_COLOR);
        let Some((_, mut battery)) = batteries.iter_mut().find(|(battery_world, _)| battery_world.0 == inside) else {
            continue;
        };
        for (entity, _, in_world, transform, mut player) in &mut players {
            if in_world.0 != world || transform.translation.truncate().distance(center) > reach {
                continue;
            }
            in_reach.push(entity);
            let charge = charging.entry(entity).or_insert_with(|| FullCharge::new(&player));
            let added = (charge.step(&player, time.delta_secs()) as u32).min(battery.0);
            player.power += added as u16;
            battery.0 -= added;
        }
    }
    // One that comes back starts over
    charging.retain(|entity, _| in_reach.contains(entity));
}

/// While an astronaut works the Handcrank screen, its sticks turn the handles of the crank round, and the dynamo
/// charges the on-board battery of the module it is in, up to full. The on-board battery is inside, where the
/// astronaut is.
fn handcrank_batteries(
    time: Res<Time>,
    mut players: Query<(&mut TerminalScreen, &InWorld, &ControllerInput)>,
    mut batteries: Query<(&InWorld, &mut BatteryCharge)>,
) {
    let seconds = time.delta_secs();
    for (mut screen, in_world, controller_input) in &mut players {
        if !screen.cranking() {
            continue;
        }
        let crank = &mut screen.crank;
        crank.left.turn(controller_input.crank_left, seconds);
        crank.right.turn(controller_input.crank_right, seconds);
        crank.due += crank.turns_per_second() * CHARGE_PER_TURN * seconds;
        let whole = crank.due as u32;
        crank.due -= whole as f32;

        let Some((_, mut battery)) = batteries.iter_mut().find(|(battery_world, _)| battery_world.0 == in_world.0) else {
            continue;
        };
        let charged = (battery.0 + whole).min(ON_BOARD_CAPACITY);
        // Only written when it changes, so a full battery isn't marked as changed
        if battery.0 != charged {
            battery.0 = charged;
        }
    }
}

fn battery_gauge(title: &str, charge: u32, capacity: u32) -> Gauge<'_> {
    Gauge::default()
        .block(Block::bordered().title(title))
        .gauge_style(Style::new().green())
        // A personal battery can be over its capacity after the battery is put away, see Player::power
        .ratio((charge as f64 / capacity as f64).min(1.))
        .label(format!("{charge} / {capacity}"))
}

/// A derelict is identified once someone opens its terminal, with power or without, as the screen says what it is.
/// From then on it is named for what it is everywhere, see Machines::name and Views.
fn identify_derelicts(
    mut commands: Commands,
    screens: Query<&TerminalScreen, Changed<TerminalScreen>>,
    unknown: Query<(), (With<Derelict>, Without<Identified>)>,
) {
    for screen in &screens {
        if let Some(module) = screen.module.filter(|module| screen.open && unknown.contains(*module)) {
            commands.entity(module).insert(Identified);
        }
    }
}

pub struct TerminalScreenPlugin;

impl Plugin for TerminalScreenPlugin {
    fn build(&self, app: &mut App) {
        // The menu is worked with the controller, so the plugin's own keyboard and mouse input is off
        app.add_plugins(TerminalPlugin::display_only())
            .add_systems(Startup, load_terminal_font)
            .add_systems(Update, (
                show_terminals,
                identify_derelicts,
                choose_in_terminals,
                charge_batteries.after(choose_in_terminals),
                recharge_astronauts.after(choose_in_terminals),
                handcrank_batteries.after(choose_in_terminals),
                stretch_terminal,
                draw_terminals.in_set(TerminalSystemSet::Render),
            ));
    }
}
