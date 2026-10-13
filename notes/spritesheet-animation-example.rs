#[derive(Component)]
struct Animation {
    frames: usize,
    timer: Timer,
}

// When spawning: a sheet of 4 frames in a row, each 28x44 px
let layout = layouts.add(TextureAtlasLayout::from_grid(UVec2::new(28, 44), 4, 1, None, None));
commands.spawn((
    Sprite::from_atlas_image(
        asset_server.load("4x/astronaut-walk.png"),
        TextureAtlas { layout, index: 0 },
    ),
    Animation { frames: 4, timer: Timer::from_seconds(0.1, TimerMode::Repeating) },
));

fn animate_sprites(time: Res<Time>, mut sprites: Query<(&mut Sprite, &mut Animation)>) {
    for (mut sprite, mut animation) in &mut sprites {
        if animation.timer.tick(time.delta()).just_finished()
            && let Some(atlas) = &mut sprite.texture_atlas
        {
            atlas.index = (atlas.index + 1) % animation.frames;
        }
    }
}
