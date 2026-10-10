# space-junkerts-rust

## Rendering
Arbetshypotesen är att jag renderar fullskärm 2560x1440, men många assets är 1280x720 och dubblerade i storlek samt pixel perfect-placerade (exempelvis bakgrund eller ram, samt UI-element).

## TODO
- Rendera bakgrund dubblat
- Rendera UI-element dubblat
- Rendera sprites i originalstorlek med en "rimlig fast kamerayta där fysikobjekt inte kan lämna skärmen"
- Rendera två olika fysikvärldar, och ett sätt att byta mellan dessa
- Rendera spelar-UI, antingen egna världar eller ett TUI

### Bonus
- Läs in JSON
- Läs in JS för att slippa compile
- Testa box2d rust
- Rendera TUI
- Koppla på kontroller

## Frågor
- Vad ska jag köra för scaling mode?
- Hur hantera andra aspect ratios?
- Vad är enklast?


## Render tech
Spelet är tänkt att köras på min TV med upplösning 2560x1440 i fullskärm. Jag kommer att rendera statiska grafiska element med en 1x-bild zoomad i kod med nearest neighbor på en grid så alla pixlar linjerar. Dessutom kommer mixels att renderas, 4x-bilder renderade med flyttal i position och rotation, med 1:1 skala i kod med linjär filtering.

## Physics
Zoom in and out with right stick.
Use D on keyboard to toggle debug rendering of scene and ship. Ship renders an image and uses box2d body.