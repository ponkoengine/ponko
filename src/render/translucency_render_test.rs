//! Offscreen thin translucency in material shaders
//! (`ponko_set_translucency`, mesh.wgsl): a leaf card seen from its shaded
//! side glows with the sun behind it, a card of the same material without
//! translucency (the negative control) stays dark, the sky lights the
//! shaded side through the card, and a shadow falling on the card stops the
//! light through it. `ponko_set_specular_occlusion` takes the sky's
//! reflection off a glossy surface without darkening its ambient light.
use super::regression_stage::*;
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData};

/// A card material: `custom[0].x` is the share it lets through.
const LEAF: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    ponko_set_translucency(out.albedo * material.custom[0].x);
    return out;
}";

/// Two horizontal cards 1 m up side by side, the left one translucent,
/// the right one not, lit from above; the camera under them looks up at
/// their shaded undersides. Returns the cards' centers (left, right).
fn cards(stage: &mut Stage, shade_left: bool) -> (Vec3, Vec3) {
    let (shader, _) = stage.shader("leaf.wgsl", LEAF);
    let card = |through: f32| {
        literal!(MaterialDesc {
            color: Color::rgb(0.3, 0.6, 0.15),
            roughness: 0.9,
            shader: Some(shader),
            double_sided: true,
            custom: [vec4(through, 0.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO],
            ..Default::default()
        })
    };
    let leaf = stage.mesh(&MeshData::plane(1.0), card(0.8));
    let opaque = stage.mesh(&MeshData::plane(1.0), card(0.0));
    let (left, right) = (vec3(-0.7, 1.0, 0.0), vec3(0.7, 1.0, 0.0));
    for (mesh, at) in [(leaf, left), (opaque, right)] {
        stage.ctx.world.spawn((
            Transform3D {
                position: at,
                ..Default::default()
            },
            Model::new(mesh),
        ));
    }
    if shade_left {
        // A roof high over the left card puts it in shadow.
        let roof = stage.cube(Color::rgb(0.5, 0.5, 0.5));
        stage.block(roof, vec3(-1.4, 3.0, -0.6), vec3(0.0, 3.2, 0.6));
    }
    let scene = &mut stage.ctx.scene3d;
    scene.lighting.sun_direction = vec3(0.1, -1.0, 0.05).normalize();
    scene.lighting.sun_intensity = 3.0;
    scene.lighting.shadows = true;
    scene.camera.position = vec3(0.0, -1.2, 0.01);
    scene.camera.look_at(vec3(0.0, 1.0, 0.0));
    (left, right)
}

#[test]
fn a_translucent_card_glows_with_the_sun_behind_it() {
    let Some(mut stage) = Stage::new() else { return };
    stage.ctx.scene3d.lighting.ambient_intensity = 0.0;
    let (left, right) = cards(&mut stage, false);
    let image = stage.settled(4);
    let (leaf, opaque) = (luma(stage.color_at(&image, left)), luma(stage.color_at(&image, right)));
    let errors = stage.take_errors();
    assert!(errors.is_empty(), "the GPU reported errors: {errors:#?}");
    assert!(
        leaf > opaque + 25.0,
        "the translucent card glows from behind: {leaf} vs {opaque}"
    );
    assert!(opaque < 12.0, "the opaque card's shaded side stays dark: {opaque}");
    let c = stage.color_at(&image, left);
    assert!(
        c[1] > c[0] && c[1] > c[2],
        "the light through takes the leaf's colour: {c:?}"
    );
}

#[test]
fn shadow_on_a_translucent_card_stops_the_light_through_it() {
    let Some(mut stage) = Stage::new() else { return };
    stage.ctx.scene3d.lighting.ambient_intensity = 0.0;
    let (left, right) = cards(&mut stage, true);
    let image = stage.settled(4);
    let (leaf, opaque) = (luma(stage.color_at(&image, left)), luma(stage.color_at(&image, right)));
    assert!(
        leaf < opaque + 8.0,
        "a shaded leaf lets no sun through: {leaf} vs {opaque}"
    );
}

#[test]
fn the_sky_lights_a_translucent_cards_shaded_side() {
    let Some(mut stage) = Stage::new() else { return };
    let (left, right) = cards(&mut stage, false);
    let scene = &mut stage.ctx.scene3d;
    scene.lighting.sun_intensity = 0.0;
    scene.sky.atmosphere = false;
    // A bright sky above, a black ground: the undersides see only the
    // ground, unless the light comes through.
    scene.sky.sky_color = Color::rgb(0.8, 0.9, 1.0);
    scene.sky.ground_color = Color::BLACK;
    scene.lighting.ambient_intensity = 1.0;
    let image = stage.settled(4);
    let (leaf, opaque) = (luma(stage.color_at(&image, left)), luma(stage.color_at(&image, right)));
    assert!(
        leaf > opaque + 6.0,
        "the sky shines through the leaf: {leaf} vs {opaque}"
    );
}

/// The same two cards without a shader, by `MaterialDesc::light_through`,
/// with a lamp over each that casts shadows and, if `between`, a board
/// between the left card and its lamp.
fn lamps(between: bool) -> Option<(f32, f32)> {
    let mut stage = Stage::new()?;
    let card = |through: f32| {
        MaterialDesc::color(Color::rgb(0.3, 0.6, 0.15))
            .with_roughness(0.9)
            .with_double_sided(true)
            .with_light_through(through)
    };
    let leaf = stage.mesh(&MeshData::plane(1.0), card(0.5));
    let opaque = stage.mesh(&MeshData::plane(1.0), card(0.0));
    let (left, right) = (vec3(-0.7, 1.0, 0.0), vec3(0.7, 1.0, 0.0));
    for (mesh, at) in [(leaf, left), (opaque, right)] {
        stage.ctx.world.spawn((Transform3D::at(at), Model::new(mesh)));
        let lamp = crate::d3::PointLight {
            intensity: 8.0,
            shadows: true,
            ..Default::default()
        };
        stage.ctx.world.spawn((Transform3D::at(at + vec3(0.0, 1.5, 0.0)), lamp));
    }
    if between {
        let board = stage.cube(Color::rgb(0.5, 0.5, 0.5));
        stage.block(board, vec3(-1.6, 1.7, -0.9), vec3(0.9, 1.8, 0.9));
    }
    let scene = &mut stage.ctx.scene3d;
    scene.lighting.sun_intensity = 0.0;
    scene.lighting.ambient_intensity = 0.0;
    scene.lighting.shadows = true;
    scene.camera.position = vec3(0.0, -1.2, 0.01);
    scene.camera.look_at(vec3(0.0, 1.0, 0.0));
    let image = stage.settled(4);
    let light = [left, right].map(|at| luma(stage.color_at(&image, at)));
    stage.finish();
    Some((light[0], light[1]))
}

#[test]
fn a_lamp_shines_through_a_leaf_unless_something_is_between() {
    let Some((leaf, opaque)) = lamps(false) else { return };
    assert!(leaf > opaque + 20.0, "the leaf glows: {leaf} vs {opaque}");
    assert!(opaque < 8.0, "what is thick does not: {opaque}");
    let (leaf, _) = lamps(true).expect("it ran above");
    assert!(leaf < 8.0, "a board between them stops the light: {leaf}");
}

/// A glossy floor tile whose `surface` keeps `custom[0].x` of the reflected
/// sky; the camera looks at it at a grazing angle.
const GLOSS: &str = "
fn surface(s: Surface) -> Surface {
    ponko_set_specular_occlusion(material.custom[0].x);
    return s;
}";

#[test]
fn specular_occlusion_takes_the_reflection_off_and_leaves_the_ambient_light() {
    let Some(mut stage) = Stage::new() else { return };
    let (shader, _) = stage.shader("gloss.wgsl", GLOSS);
    let tile = |visible: f32| {
        literal!(MaterialDesc {
            color: Color::rgb(0.05, 0.05, 0.05),
            roughness: 0.1,
            shader: Some(shader),
            custom: [vec4(visible, 0.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO],
            ..Default::default()
        })
    };
    let seen = stage.mesh(&MeshData::plane(2.0), tile(1.0));
    let hidden = stage.mesh(&MeshData::plane(2.0), tile(0.0));
    let (left, right) = (vec3(-1.1, 0.0, 0.0), vec3(1.1, 0.0, 0.0));
    for (mesh, at) in [(seen, left), (hidden, right)] {
        stage.ctx.world.spawn((
            Transform3D {
                position: at,
                ..Default::default()
            },
            Model::new(mesh),
        ));
    }
    let scene = &mut stage.ctx.scene3d;
    scene.lighting.sun_intensity = 0.0;
    scene.sky.atmosphere = false;
    scene.sky.sky_color = Color::rgb(0.9, 0.9, 1.0);
    scene.sky.ground_color = Color::rgb(0.2, 0.2, 0.2);
    scene.lighting.ambient_intensity = 1.0;
    scene.camera.position = vec3(0.0, 0.6, 4.0);
    scene.camera.look_at(vec3(0.0, 0.0, 0.0));
    let image = stage.settled(4);
    let (shiny, dull) = (luma(stage.color_at(&image, left)), luma(stage.color_at(&image, right)));
    let errors = stage.take_errors();
    assert!(errors.is_empty(), "the GPU reported errors: {errors:#?}");
    assert!(
        shiny > dull + 15.0,
        "the sky's reflection is gone where occluded: {shiny} vs {dull}"
    );
    assert!(dull > 0.5, "the ambient light still lights the dark tile: {dull}");
}
