//! Compare the same 3D scene and UI in SDR and HDR.
//! Run with `cargo run -p ponko --features 3d --example hdr_display`.

use ponko::{
    d3::Transform,
    prelude::*,
    render::{HdrOutput, MaterialDesc, MeshData, Model},
    ui::UiLayout,
};

fn setup(ctx: &mut Ctx) {
    if let Some(gpu) = ctx.gfx.gpu_capabilities() {
        println!("Adapter: {:?}", gpu.adapter);
    }
    ctx.gfx.clear(Color::BLACK);
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.post.bloom = 0.0;
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 4.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);

    // Keep these patches independent of scene lighting so that only the
    // output mode and its highlight curve change between comparisons.
    for (x, level) in [(-0.95, 0.18), (0.95, 8.0)] {
        let material = ctx
            .gfx
            .create_material(MaterialDesc::color(Color::BLACK).with_emissive(Color::rgb(level, level, level)));
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(0.95), material);
        ctx.world.spawn((Transform::at(vec3(x, 0.0, 0.0)), Model::new(mesh)));
    }

    // The white reference takes the normal retained UI path.
    let white = ctx
        .ui
        .root()
        .layout(UiLayout::anchored(0.08, 0.1, 0.14, 0.15))
        .background(Color::WHITE)
        .border_width(0.0)
        .id();
    ctx.ui.push_modeless(white);
}

fn controls(ctx: &mut Ctx) {
    let mut hdr = ctx.gfx.hdr_output();
    if ctx.input.key_pressed(Key::H) {
        hdr.enabled = !hdr.enabled;
    }
    for (key, peak) in [(Key::Num0, 0.0), (Key::Num1, 400.0), (Key::Num2, 1000.0)] {
        if ctx.input.key_pressed(key) {
            hdr.peak_nits = peak;
        }
    }
    if hdr != ctx.gfx.hdr_output() {
        ctx.gfx.set_hdr_output(hdr);
    }
    if ctx.time.frame() % 120 == 1 {
        println!("{:?}", ctx.gfx.hdr_status());
    }
    if ctx.input.key_pressed(Key::S) {
        ctx.gfx.save_screenshot("hdr-display-sdr.png");
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}

fn main() {
    println!("White UI at the top left, 3D mid-tone on the left, 3D highlight on the right.");
    println!("H toggles HDR. 0 sets automatic peak, 1 sets 400 nits, 2 sets 1000 nits.");
    println!("Backtick opens the inspector. S saves an SDR screenshot. Escape quits.");
    let hdr = if std::env::args().any(|arg| arg == "--hdr") {
        HdrOutput::on()
    } else {
        HdrOutput::default()
    };
    Game::new("Ponko HDR comparison", 800, 450)
        .hdr_output(hdr)
        .setup(setup)
        .system(controls)
        .run();
}
