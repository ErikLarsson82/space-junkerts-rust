# space-junkerts-rust

## Rendering
Arbetshypotesen är att jag renderar fullskärm 2560x1440, men många assets är 1280x720 och dubblerade i storlek samt pixel perfect-placerade (exempelvis bakgrund eller ram, samt UI-element).

## TODO


### Bonus
- Rendera TUI

## Frågor

## Render tech
Spelet är tänkt att köras på min TV med upplösning 2560x1440 i fullskärm. Jag kommer att rendera statiska grafiska element med en 1x-bild zoomad i kod med nearest neighbor på en grid så alla pixlar linjerar. Dessutom kommer mixels att renderas, 4x-bilder renderade med flyttal i position och rotation, med 1:1 skala i kod med linjär filtering.

## Physics
Zoom in and out with right stick.
Use D on keyboard to toggle debug rendering of scene and ship. Ship renders an image and uses box2d body.

## Signpost
//! Not here:
//! - Minimap following player: [`crate::camera::minimap_follow_player`] // example if its in pub crate
//! - Minimap following player: minimap_follow_player in camera.rs // otherwise
//! 