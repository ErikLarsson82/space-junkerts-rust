# space-junkerts-rust

## Rendering
Arbetshypotesen är att jag renderar fullskärm 2560x1440, men många assets är 1280x720 och dubblerade i storlek samt pixel perfect-placerade (exempelvis bakgrund eller ram, samt UI-element).

## TODO


- Rename Cargo module till Operations hub, hmm!?
- Lös bugg där man inte ser den tethrade moduels byggande moduler
- Dom delar inte batteri heller
- Cargo module har bara ett cargo som man kan loota om man ger den ström (och inte massa TUI)
- Sorta TUI i olika kategorier

## Frågor

## Render tech
Spelet är tänkt att köras på min TV med upplösning 2560x1440 i fullskärm. Jag kommer att rendera statiska grafiska element med en 1x-bild zoomad i kod med nearest neighbor på en grid så alla pixlar linjerar. Dessutom kommer mixels att renderas, 4x-bilder renderade med flyttal i position och rotation, med 1:1 skala i kod med linjär filtering.

## Physics
Zoom in and out with right stick.
Use D on keyboard to toggle debug rendering of scene and ship. Ship renders an image and uses box2d body.

## Design notes (2026-11-01)
Undecided ideas, not yet built.

### Current loop
Start with drills and claws in the cargo hold, drill the asteroid into asteroid-a, chomp them into metal and ice,
power up derelicts, claw the 4 electronic circuits out of the derelict hold, craft and upgrade at a terminal, build
new cargo modules from schematics. Missing: a goal, and a way to get more electronic circuits.

### End goal candidates
- **Spaceworthy ship**: the level is finished once a set of modules (cockpit, navigation, power, engine...) is
  welded together. Welds are already links in physics/world.rs, so checking for it is a connected-group check.
- **Power trip**: start small and inefficient, unlock improvements until a huge ship processes orders of magnitude
  more asteroid chunks.
- They combine: the power trip is the journey, the ship is the finish line. The big machine *is* the ship.

### Electronic circuit sources
| Idea | Ship goal | Power trip |
|---|---|---|
| Salvage derelicts: strip or restore, finite | Strong | Early game only |
| Fabricate at a terminal, paid with power | Neutral | Weak |
| Fabricator module, powered and tethered to cargo | Good | Strong |
| Repair burnt circuits with the welder | Good | Early game only |
| Rare asteroid veins | Weak | Good, scales with throughput |

For the power trip, circuits must scale with throughput or the late game caps out. Leaning: salvage early,
fabricator module or rare cores later.

### Physics as the challenge: smashing with force
Inertia, momentum, weight and building up speed were the fun parts of playtesting. Idea: bigger asteroids only
break when hit hard enough.
- Measure the impulse of each hit. box2d-rs has `post_solve` with `normal_impulses`, not used yet.
- Three tiers, crack / break / shatter, each with its own color or animation. Weak hits still show a dull flash,
  so the players learn they need more force. Damage should not add up across tiers, or tapping 200 times works.
- Bigger tiers give more output. A rare core with circuits only comes out on a shatter.
- Machines: pistons (prismatic joint with motor), levers and pivots (revolute joint with motor), heavy hammers,
  and engines that ram. box2d-rs has these joints; only weld and distance are used so far.
- Circuites make a machine automatic: timers, sensors, loops. Without one it is worked by hand.
- Progression: kick, then tether-throw, then piston hammer, then engine ram, then fully automated machine.
- Welds should break above a threshold too, so a badly built machine shakes itself apart.
- Risks: SPACE_DRAG 0.5 kills built-up speed (lower it, or only drag in some areas); joint chains get unstable
  when masses differ by more than about 10:1; fast bodies can pass through others unless they are bullets.
- First test, built in smash.rs (sandbox mode): a boulder 4 astronauts heavy, B drops another. Every hit on it is
  logged in astronaut pushes and flashes gray (too soft), yellow (crack), orange (break) or red (shatter into
  asteroid-a). The drag stays: it caps one astronaut at 1 push, so the high tiers take teamwork.

### Loose ends
- Item::AsteroidChunk only shows up in sandbox mode. The terminal's Log entries and the tool effect gizmos are
  placeholders.
- No `//!` header yet in camera.rs, player.rs, main.rs, physics/mod.rs, physics/world.rs (see Signpost).

## Signpost
//! Not here:
//! - Minimap following player: [`crate::camera::minimap_follow_player`] // example if its in pub crate
//! - Minimap following player: minimap_follow_player in camera.rs // otherwise
//! 


## Rendering engine
Detta fel:
2026-11-05T16:21:59.176657Z ERROR bevy_render::error_handler: Caught DeviceLost error: Unknown Unexpected error variant (driver implementation is at fault)
2026-11-05T16:21:59.176827Z ERROR bevy_render::view::window: Couldn't get swap chain texture: Validation
2026-11-05T16:21:59.178095Z ERROR bevy_render::error_handler: Quitting the application due to DeviceLost RenderError
2026-11-05T16:21:59.194094Z  WARN bevy_ecs::world::command_queue: CommandQueue has un-applied commands being dropped. Did you forget to call SystemState::apply?

Kanske pröva icke-Vulcan?
`$env:WGPU_BACKEND="dx12"; cargo run`

## TUI refactor
- Pilot kan man bara göra om cockpit, samt egen terminal, Cuck-Charir eller Ship-kategorin
- Craft item -> "Craft personal equipment", ska finnas om assembler finns, samt under Assembly eller Ship-kategorin
- Upgrade
  - Personal
    - Astronaut
    - Equipment
  - Ship module
    - Claw
    - Battery
    - Cargo inventory space
- Build ship module
- Docking
- Space Travel
- Recharge astronauts


A possible split into derelicts
The idea is that each capability gets its own module, with art that shows what it does.

Module	Takes over	First-step value
Lifeboat (start)	Battery, handcrank, small storage, starting kit, Recharge, Camera	Keeps you alive. Can't make anything.
Power plant	Generator, plus the bolt on its hull	Steady charge, but needs an ice supply
Workshop	Craft and Upgrade	Better tools, but needs metal and circuits
Shipyard	Build ship module, autobuild, frame schematics	Expanding ships, the long-term route
Silo	Large raw storage, material bars	Lifts the carry and storage limit
Comms	Distress call, maybe Camera	Risk for reward, once enemies drop loot
Nav core	Space travel, needs cockpit and engine	The end goal