//! Fixed-camera render workload. Run with --features render --bin instances.
#[allow(unused_imports)]
use ponko::d3::Transform as Transform3D;
use ponko::prelude::*;
#[allow(unused_imports)]
use ponko::render::{InstanceBatchOptions, InstanceLevel, MaterialDesc, MeshData, Model};

fn main() {
    Game::new("Instance streaming benchmark", 1280, 720)
        .setup(|ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 20.0, 30.0);
            ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -150.0));
            ctx.scene3d.camera.far = 1000.0;
            ctx.scene3d.lighting.shadow_distance = 300.0;
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let mesh = ctx.gfx.create_mesh(&MeshData::cube(0.3), material);
            for region in 0..300 {
                let origin = vec3((region % 20) as f32 * 32.0 - 320.0, 0.0, -(region / 20) as f32 * 32.0);
                let transforms: Vec<_> = (0..1000)
                    .map(|i| Mat4::from_translation(origin + vec3((i % 32) as f32, 0.0, (i / 32) as f32)))
                    .collect();
                let options = InstanceBatchOptions::default()
                    .with_max_distance(500.0)
                    .with_cast_shadows(region % 3 == 0);
                if std::env::var_os("PONKO_INSTANCE_MODELS").is_some() {
                    for matrix in &transforms {
                        ctx.world
                            .spawn((Transform3D::at(matrix.w_axis.truncate()), Model::new(mesh)));
                    }
                } else if std::env::var_os("PONKO_INSTANCE_LEGACY").is_some() {
                    ctx.gfx.create_instance_batch(mesh, &transforms, options);
                } else {
                    let levels = [(0.0, 50.0), (50.0, 150.0), (150.0, 300.0), (300.0, 500.0)].map(
                        |(min_distance, max_distance)| InstanceLevel {
                            mesh,
                            min_distance,
                            max_distance,
                            camera: true,
                            shadows: max_distance <= 300.0,
                        },
                    );
                    ctx.gfx.create_instance_batch_levels(&levels, &transforms, &[], options);
                }
            }
        })
        .run();
}
