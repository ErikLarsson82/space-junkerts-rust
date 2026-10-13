#[derive(Resource)]
struct PlayerSprites {
    idle: Handle<Image>,
    thrusting: Handle<Image>,
}

fn update_player_sprite(
    mut sprite: Single<&mut Sprite, With<Player>>,
    sprites: Res<PlayerSprites>,
    controller_input: Res<ControllerInput>,
) {
    let image = if controller_input.movement != Vec2::ZERO { &sprites.thrusting } else { &sprites.idle };
    if sprite.image != *image {
        sprite.image = image.clone();
    }
}
