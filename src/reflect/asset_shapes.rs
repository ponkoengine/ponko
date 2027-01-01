//! The shapes that a type can't say itself: a material and a collision mesh
//! are named by their file where the type holds a handle or reads more than
//! one form.
#[cfg(feature = "physics3d")]
use super::shape::shape_of;
#[cfg(any(feature = "3d", feature = "physics3d"))]
use ponko_reflect::schema::{FieldNotes, ValueSchema};

/// Where a material is from (`MaterialJson`): one of these.
#[cfg(feature = "3d")]
fn material_forms() -> [Vec<(&'static str, ValueSchema)>; 3] {
    let file = |help: &str, asset: &str| ValueSchema::String.with(FieldNotes::new().help(help).asset(asset));
    let name = FieldNotes::new().help("The material's name in that model, or its number there.");
    [
        vec![("file", file("A material file.", "material"))],
        vec![("texture", file("An image to cover the model with.", "image"))],
        vec![
            ("mesh", file("A model that has the material.", "model")),
            ("material", name_or_number().with(name)),
        ],
    ]
}

/// `MaterialRef`.
#[cfg(feature = "3d")]
fn name_or_number() -> ValueSchema {
    ValueSchema::any_of([ValueSchema::String, ValueSchema::Unsigned])
}

#[cfg(feature = "3d")]
pub(super) fn model_material() -> ValueSchema {
    ValueSchema::any_of(material_forms().map(ValueSchema::strict_object))
}

#[cfg(feature = "3d")]
pub(super) fn model_materials() -> ValueSchema {
    let part = FieldNotes::new()
        .help("Which part of the model: the name its material has in the model's file, or its number, counted from 0.");
    let forms = material_forms().map(|mut form| {
        form.insert(0, ("part", name_or_number().with(part.clone())));
        ValueSchema::strict_object(form)
    });
    ValueSchema::strict_object([(
        "parts",
        ValueSchema::array(ValueSchema::any_of(forms))
            .with(FieldNotes::new().help("The parts of the model that get another material.")),
    )])
}

/// A collider's own shape, with the mesh ones naming a file.
#[cfg(feature = "physics3d")]
pub(super) fn collider3d() -> ValueSchema {
    let mut collider = shape_of::<crate::d3::Collider>();
    if let Some(shape) = collider.field_mut("shape") {
        for (variant, mesh) in [("Mesh", None), ("ScaledMesh", Some("mesh"))] {
            let at = shape.field_mut(variant);
            let at = match mesh {
                Some(mesh) => at.and_then(|v| v.field_mut(mesh)),
                None => at,
            };
            if let Some(at) = at {
                *at = mesh_file();
            }
        }
    }
    collider
}

/// A collision mesh named by its file: `{"file": "rock.glb", "scale": [1,
/// 1, 1], "convex": false}`, scale and convex optional.
#[cfg(feature = "physics3d")]
fn mesh_file() -> ValueSchema {
    ValueSchema::object([
        (
            "file",
            ValueSchema::String.with(FieldNotes::new().help("The model file.").asset("model")),
        ),
        (
            "scale",
            ValueSchema::optional(ValueSchema::Vec3).with(FieldNotes::new().help("How much bigger than the file.")),
        ),
        (
            "convex",
            ValueSchema::optional(ValueSchema::Bool)
                .with(FieldNotes::new().help("Use its hull, which can move; a mesh as it is can't.")),
        ),
    ])
}

#[cfg(test)]
pub(in crate::reflect) mod tests {
    use super::super::shape::shape_of;
    #[cfg(feature = "physics3d")]
    use super::collider3d;
    #[cfg(feature = "3d")]
    use super::{model_material, model_materials};
    use ponko_reflect::schema::ValueSchema::{self, *};
    use serde_json::{Value, json};

    /// Panics unless `value` has exactly the shape `schema` describes: every
    /// field present (an optional one may be left out) and of its type, no
    /// field more.
    pub(in crate::reflect) fn validate(schema: &ValueSchema, value: &Value) {
        match schema {
            Object(fields) | StrictObject(fields) => {
                let object = value.as_object().unwrap_or_else(|| panic!("object: {value}"));
                for key in object.keys() {
                    assert!(fields.iter().any(|(n, _)| n == key), "field drift: `{key}` in {value}");
                }
                for (name, shape) in fields {
                    match object.get(name) {
                        Some(field) => validate(shape, field),
                        None => assert!(may_be_left_out(shape), "no `{name}` in {value}"),
                    }
                }
            }
            Tuple(items) => {
                let values = value.as_array().expect("tuple");
                assert_eq!(items.len(), values.len(), "tuple length: {value}");
                for (s, v) in items.iter().zip(values) {
                    validate(s, v);
                }
            }
            Array(item) => {
                for v in value.as_array().expect("array") {
                    validate(item, v);
                }
            }
            Optional(item) => {
                if !value.is_null() {
                    validate(item, value);
                }
            }
            Number => assert!(value.is_number(), "number: {value}"),
            Integer => assert!(value.is_i64(), "integer: {value}"),
            Unsigned | Entity => assert!(value.is_u64(), "unsigned: {value}"),
            Bool => assert!(value.is_boolean(), "bool: {value}"),
            String => assert!(value.is_string(), "string: {value}"),
            ColorCode => assert!(
                value.as_str().is_some_and(|s| s.parse::<crate::color::Color>().is_ok()),
                "color code: {value}"
            ),
            CollisionLayer => assert!(value.is_string() || value.is_object(), "collision layer: {value}"),
            Enum(names) => assert!(names.iter().any(|s| value == s), "{value} not in {names:?}"),
            Vec2 => validate(&Tuple(vec![Number; 2]), value),
            Vec3 => validate(&Tuple(vec![Number; 3]), value),
            Color => validate(
                &ValueSchema::object([("r", Number), ("g", Number), ("b", Number), ("a", Number)]),
                value,
            ),
            Null => assert!(value.is_null()),
            AnyOf(options) => {
                let selected = options
                    .iter()
                    .find(|s| match s.shape() {
                        Object(fields) | StrictObject(fields) => value
                            .as_object()
                            .is_some_and(|o| fields.iter().all(|(n, s)| o.contains_key(n) || may_be_left_out(s))),
                        Enum(names) => names.iter().any(|n| value == n),
                        String => value.is_string(),
                        Unsigned => value.is_u64(),
                        _ => false,
                    })
                    .unwrap_or_else(|| panic!("{value} matches none of {options:?}"));
                validate(selected, value);
            }
            Map(shape) => {
                let object = value.as_object().unwrap_or_else(|| panic!("map: {value}"));
                object.values().for_each(|v| validate(shape, v));
            }
            Noted(shape, _) => validate(shape, value),
            Opaque => panic!("the engine's own types describe every field: {value}"),
            other => panic!("a shape this check doesn't know: {other:?}"),
        }
    }

    fn may_be_left_out(shape: &ValueSchema) -> bool {
        match shape {
            Optional(_) => true,
            Noted(shape, notes) => notes.optional || may_be_left_out(shape),
            _ => false,
        }
    }

    /// Whether `schema` has an `Optional` (anywhere inside it) that `value`
    /// fills in, so both sides of every optional field get checked.
    fn fills_an_optional(schema: &ValueSchema, value: &Value) -> bool {
        match (schema.shape(), value) {
            (Optional(_), v) => !v.is_null(),
            (Object(fields) | StrictObject(fields), Value::Object(o)) => fields
                .iter()
                .any(|(n, s)| o.get(n).is_some_and(|v| fills_an_optional(s, v))),
            (Array(item), Value::Array(values)) => values.iter().any(|v| fills_an_optional(item, v)),
            (AnyOf(options), v) => options.iter().any(|s| fills_an_optional(s, v)),
            _ => false,
        }
    }

    fn json_of(value: impl serde::Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    #[test]
    fn every_shape_matches_what_is_saved() {
        macro_rules! check {
            ($t:ty, $value:expr) => {
                validate(&shape_of::<$t>(), &json_of($value));
            };
        }
        use super::super::sprite::SpriteJson;
        validate(&shape_of::<SpriteJson>(), &json_of(SpriteJson::default()));
        let filled = SpriteJson {
            texture: Some("hero.png".into()),
            region: Some(crate::camera::Rect {
                min: glam::Vec2::ZERO,
                max: glam::Vec2::ONE,
            }),
            flip_x: true,
            flip_y: true,
            ..SpriteJson::default()
        };
        assert!(json_of(&filled)["flip_x"] == true, "a flip is saved when set");
        assert!(json_of(SpriteJson::default()).get("flip_x").is_none(), "and only then");
        assert!(fills_an_optional(&shape_of::<SpriteJson>(), &json_of(&filled)));
        validate(&shape_of::<SpriteJson>(), &json_of(filled));
        #[cfg(feature = "3d")]
        {
            use super::super::lod::{LodGroupJson, LodLevelJson, LodRendererJson, LodShadowJson};
            use super::super::material::{MaterialJson, MaterialRef, ModelMaterialsJson, PartMaterialJson};
            use super::super::model::{ModelJson, ShadowMeshJson};
            validate(&shape_of::<ModelJson>(), &json_of(ModelJson::default()));
            let model_with_mesh = ModelJson {
                mesh: Some("rock.glb".into()),
                ..ModelJson::default()
            };
            validate(&shape_of::<ModelJson>(), &json_of(model_with_mesh));
            validate(&shape_of::<ShadowMeshJson>(), &json_of(ShadowMeshJson::default()));
            let shadow_with_mesh = ShadowMeshJson {
                mesh: Some("rock_low.glb".into()),
            };
            validate(&shape_of::<ShadowMeshJson>(), &json_of(shadow_with_mesh));

            let renderer = |mesh: Option<&str>| LodRendererJson {
                mesh: mesh.map(Into::into),
                ..LodRendererJson::default()
            };
            validate(&shape_of::<LodGroupJson>(), &json_of(LodGroupJson::default()));
            let group = LodGroupJson {
                levels: vec![
                    LodLevelJson {
                        screen_height: 0.5,
                        renderers: vec![renderer(Some("tree.glb")), renderer(None)],
                        ..LodLevelJson::default()
                    },
                    LodLevelJson {
                        screen_height: 0.1,
                        fade_width: 0.05,
                        renderers: vec![renderer(Some("tree_low.glb"))],
                        shadow: LodShadowJson::Casters(vec![renderer(Some("tree_card.glb"))]),
                    },
                ],
                ..LodGroupJson::default()
            };
            let group = json_of(group);
            assert_eq!(group["levels"][0]["shadow"], "Same");
            assert!(group["levels"][1]["shadow"]["Casters"].is_array());
            validate(&shape_of::<LodGroupJson>(), &group);

            let of_a_model = |material| MaterialJson {
                mesh: Some("rocks.glb".into()),
                material: Some(material),
                ..MaterialJson::default()
            };
            let materials = || {
                [
                    of_a_model(MaterialRef::Name("Wet".into())),
                    of_a_model(MaterialRef::Index(2)),
                    MaterialJson {
                        texture: Some("bricks.png".into()),
                        ..MaterialJson::default()
                    },
                    MaterialJson {
                        file: Some("materials/stone.json".into()),
                        ..MaterialJson::default()
                    },
                ]
            };
            for material in materials() {
                validate(&model_material(), &json_of(material));
            }
            let part = |(i, m): (usize, MaterialJson)| PartMaterialJson {
                part: if i == 0 {
                    MaterialRef::Name("Glass".into())
                } else {
                    MaterialRef::Index(i)
                },
                file: m.file,
                mesh: m.mesh,
                material: m.material,
                texture: m.texture,
            };
            let parts = ModelMaterialsJson {
                parts: materials().into_iter().enumerate().map(part).collect(),
            };
            validate(&model_materials(), &json_of(parts));
        }
        check!(crate::d2::Transform, crate::d2::Transform::default());
        check!(
            crate::attach::Attached,
            crate::attach::Attached::to(ponko_ecs::Entity::from_bits(0))
        );
        check!(crate::light2d::PointLight2D, crate::light2d::PointLight2D::default());
        check!(crate::light2d::SpotLight2D, crate::light2d::SpotLight2D::default());
        check!(
            crate::light2d::DirectionalLight2D,
            crate::light2d::DirectionalLight2D::default()
        );
        check!(
            crate::light2d::Occluder2D,
            crate::light2d::Occluder2D::rect(glam::vec2(4.0, 2.0))
        );
        let e = ponko_ecs::Entity::from_bits;
        check!(
            crate::scene::PrefabParts,
            crate::scene::PrefabParts(vec![e(1), e(2 | 3 << 32)])
        );
        check!(crate::hierarchy::Children, crate::hierarchy::Children::default());
        #[cfg(feature = "3d")]
        {
            check!(crate::anim::SkinOf, crate::anim::SkinOf(e(4)));
            check!(crate::attach::Attached3D, crate::attach::Attached3D::to(e(4)));
            check!(crate::anim::AttachToJoint, crate::anim::AttachToJoint::new(e(4), 2));
        }
        #[cfg(feature = "physics3d")]
        {
            use crate::collision::{JointDrive, JointMotion};
            use crate::d3::{Joint, JointAxis};
            check!(Joint, Joint::ball(e(1), e(2)));
            check!(
                Joint,
                Joint::ball(e(1), e(2))
                    .motion(JointAxis::AngularX, JointMotion::Limited(-0.5, 0.5))
                    .drive(JointAxis::AngularX, JointDrive::velocity(2.0, 10.0))
                    .swing_cone(0.5)
            );
        }
        #[cfg(feature = "3d")]
        {
            check!(crate::d3::Transform, crate::d3::Transform::default());
            check!(crate::d3::PointLight, crate::d3::PointLight::default());
            check!(crate::d3::SpotLight, crate::d3::SpotLight::default());
            check!(crate::d3::Decal, crate::d3::Decal::default());
            check!(crate::render::ReceivesDecals, crate::render::ReceivesDecals::default());
            check!(crate::render::LodHysteresis, crate::render::LodHysteresis::default());
            check!(crate::render::LodFadeTime, crate::render::LodFadeTime::default());
            check!(crate::render::ShadowOnly, crate::render::ShadowOnly);
            check!(crate::d3::HeldItem, crate::d3::HeldItem::default());
            check!(
                crate::three::held_item::HeldLayers,
                crate::three::held_item::HeldLayers::default()
            );
            check!(crate::blocks::BlockMap, {
                let mut map = crate::blocks::BlockMap::default().with_set("kits/castle.glb");
                map.set(glam::IVec3::ONE, Some(crate::blocks::Block::new("wall").turned(1)));
                map
            });
            check!(
                crate::three::TerrainFile,
                crate::three::TerrainFile::new("terrain/hill.json")
            );
            check!(
                crate::three::Grass,
                crate::three::Grass::default().on_layer("grass").picture("flowers.png")
            );
            check!(crate::three::PushesGrass, crate::three::PushesGrass::default());
            check!(
                crate::three::ScatterFile,
                crate::three::ScatterFile::new("scatter/forest.json")
            );
        }
        check!(crate::camera::RenderLayers, crate::camera::RenderLayers::layer(1));
        check!(crate::camera::CameraTarget, crate::camera::CameraTarget);
        check!(crate::d2::CameraArea, crate::d2::CameraArea::default().with_glide(0.5));
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        let kinds = [
            crate::collision::BodyKind::Dynamic,
            crate::collision::BodyKind::Fixed,
            crate::collision::BodyKind::Kinematic,
        ];
        #[cfg(feature = "physics")]
        {
            for kind in kinds {
                check!(
                    crate::d2::RigidBody,
                    crate::d2::RigidBody {
                        kind,
                        ..Default::default()
                    }
                );
            }
            use crate::d2::Collider;
            use crate::physics::MAX_POLYGON_POINTS;
            let v = glam::Vec2::new;
            let most: Vec<_> = (0..MAX_POLYGON_POINTS)
                .map(|i| v((i as f32).cos(), (i as f32).sin()))
                .collect();
            for collider in [
                Collider::circle(1.0),
                Collider::rect(v(2.0, 1.0)),
                Collider::capsule(2.0, 0.5),
                Collider::polygon(&[v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)]),
                Collider::polygon(&most),
            ] {
                check!(Collider, collider);
            }
            let polygon = json_of(Collider::polygon(&most));
            assert_eq!(
                polygon["shape"]["Polygon"]["points"].as_array().unwrap().len(),
                MAX_POLYGON_POINTS
            );
            check!(crate::d2::Velocity, crate::d2::Velocity::default());
        }
        #[cfg(feature = "physics3d")]
        {
            for kind in kinds {
                check!(
                    crate::d3::RigidBody,
                    crate::d3::RigidBody {
                        kind,
                        ..Default::default()
                    }
                );
            }
            let body = crate::d3::RigidBody {
                mass: Some(2.0),
                center_of_mass: Some(glam::Vec3::Y),
                ..Default::default()
            };
            assert!(fills_an_optional(&shape_of::<crate::d3::RigidBody>(), &json_of(body)));
            check!(crate::d3::RigidBody, body);
            use crate::d3::Collider as Collider3D;
            use crate::handle::Handle;
            use crate::physics3d_impl::CollisionMesh;
            for collider in [
                Collider3D::sphere(1.0),
                Collider3D::cuboid(glam::Vec3::ONE),
                Collider3D::capsule(2.0, 0.5),
                Collider3D::cylinder(2.0, 0.5),
            ] {
                check!(Collider3D, collider);
            }
            // A mesh made from a file is saved as that file's description;
            // one made in code has no file to name, so it isn't saved.
            let mut world = ponko_ecs::World::new();
            let made = Collider3D::mesh(CollisionMesh { id: 0 });
            assert!(super::super::collider3d::collider_json(&world, &made).is_none());
            let mut files = super::super::ColliderFiles::default();
            let file = json!({ "file": "rock.glb", "scale": [1.0, 2.0, 1.0], "convex": true });
            files.by_mesh.insert(CollisionMesh::NONE, file.clone());
            world.insert_resource(files);
            assert!(super::super::collider3d::collider_json(&world, &made).is_none());
            let saved = super::super::collider3d::collider_json(&world, &Collider3D::mesh(CollisionMesh::NONE))
                .unwrap()
                .unwrap();
            assert_eq!(saved["shape"]["Mesh"], file);
            validate(&collider3d(), &saved);
            // A scene may leave scale and convex out: only the file is required.
            let schema = collider3d().to_json_schema();
            let options = schema["properties"]["shape"]["anyOf"].as_array().unwrap();
            let mesh = options.iter().find(|o| o["properties"].get("Mesh").is_some()).unwrap();
            assert_eq!(mesh["properties"]["Mesh"]["required"], json!(["file"]), "{mesh}");
            // A scaled mesh of a file: the file's description and its scale.
            let scale = glam::Vec3::new(-1.0, 2.0, 1.0);
            let scaled = Collider3D::scaled_mesh(CollisionMesh::NONE, scale);
            let saved = super::super::collider3d::collider_json(&world, &scaled)
                .unwrap()
                .unwrap();
            assert_eq!(
                saved["shape"],
                json!({ "ScaledMesh": { "mesh": file, "scale": [-1.0, 2.0, 1.0] } })
            );
            validate(&collider3d(), &saved);
            let made_scaled = Collider3D::scaled_mesh(CollisionMesh { id: 0 }, scale);
            assert!(super::super::collider3d::collider_json(&world, &made_scaled).is_none());
            check!(crate::d3::Velocity, crate::d3::Velocity::default());
            check!(crate::d3::Character, crate::d3::Character::default());
            let vehicle = json_of(crate::d3::Vehicle::default());
            assert_eq!(
                vehicle["wheels"].as_array().unwrap().len(),
                crate::d3::Vehicle::MAX_WHEELS
            );
            check!(crate::d3::Vehicle, crate::d3::Vehicle::default());
            check!(
                crate::physics3d_impl::ColliderFocus,
                crate::physics3d_impl::ColliderFocus::default()
            );
            check!(
                crate::physics3d_impl::TerrainCollider,
                crate::physics3d_impl::TerrainCollider::new(CollisionMesh { id: 3 }).friction(0.2)
            );
        }
    }

    #[test]
    fn the_checker_rejects_drift() {
        let schema = ValueSchema::object([("a", Number)]);
        assert!(std::panic::catch_unwind(|| validate(&schema, &json!({ "a": 1, "b": 2 }))).is_err());
        assert!(std::panic::catch_unwind(|| validate(&schema, &json!({ "a": "1" }))).is_err());
        let polygon = Tuple(vec![Vec2; 2]);
        assert!(std::panic::catch_unwind(|| validate(&polygon, &json!([[0, 0], [1, 1], [2, 2]]))).is_err());
        let choice = ValueSchema::any_of([ValueSchema::strict_object([("Circle", Number)])]);
        assert!(std::panic::catch_unwind(|| validate(&choice, &json!({ "Square": 1 }))).is_err());
    }
}
