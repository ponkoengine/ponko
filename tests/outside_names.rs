//! A level or a prefab may come from another player: the files it names lie in
//! the game's own folders. The game's code opens any file it likes.

mod common;
use common::TempAsset;
use ponko::prelude::*;

const CRAB: &[u8] = include_bytes!("../assets/crab.png");

fn prefab(image: &str) -> String {
    let image = serde_json::to_string(image).unwrap();
    format!(
        r#"{{ "format": "ponko-prefab", "version": 2, "entities": [
            {{ "entity": 0, "components": {{ "Transform2D": {{}}, "Sprite": {{ "texture": {image} }} }} }} ] }}"#
    )
}

fn size_of(ctx: &mut Ctx, prefab: &str) -> Vec2 {
    let e = ctx.spawn_prefab(prefab, Vec2::ZERO).expect("a stand-in for its image");
    let texture = ctx.world.get::<Sprite>(e).unwrap().texture;
    ctx.gfx.texture_size(texture)
}

#[test]
fn a_prefab_shows_only_images_of_the_game() {
    let folder = std::env::temp_dir().join(format!("ponko-outside-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let image = path("other.png");
    std::fs::write(&image, CRAB).unwrap();
    let climbs = format!("{}{image}", "../".repeat(30).trim_end_matches('/'));

    let own = TempAsset::with_contents("own.json", &prefab("crab.png"));
    let named = [&image, &climbs].map(|name| TempAsset::with_contents("outside.json", &prefab(name)));
    let including = TempAsset::with_contents(
        "including.json",
        &format!(
            r#"{{ "format": "ponko-prefab", "version": 2, "entities": [
                {{ "entity": 0, "components": {{ "Transform2D": {{}} }} }},
                {{ "entity": 1, "prefab": {}, "components": {{}} }} ] }}"#,
            serde_json::to_string(&path("prefab.json")).unwrap()
        ),
    );
    // Beside its image, and naming it by its whole path.
    let there = path("prefab.json");
    std::fs::write(&there, prefab(&image)).unwrap();

    Game::new("outside", 64, 64).run_headless_with(1, move |ctx| {
        let crab = size_of(ctx, own.name());
        for file in &named {
            assert_ne!(size_of(ctx, file.name()), crab, "{}", file.read());
        }
        let refused = ctx.spawn_prefab(including.name(), Vec2::ZERO).unwrap_err();
        assert!(refused.to_string().contains("outside of the game"), "{refused}");
        // The game's code may, and then a prefab there has its image.
        assert_eq!(size_of(ctx, &there), crab);
    });
    let _ = std::fs::remove_dir_all(&folder);
}
