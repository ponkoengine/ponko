//! A custom material kept in a glTF material's `extras`: which material
//! shader draws it and the values that shader reads, so a model exported
//! with them loads drawn with its shader and values, with no code. A material's extras:
//!
//! ```json
//! "extras": {
//!   "ponko:shader": "water.wgsl",
//!   "ponko:params": [
//!     { "name": "tint", "type": "color", "value": [0.1, 0.4, 0.8, 1.0] },
//!     { "name": "speed", "type": "float", "value": 2.0 },
//!     { "name": "scroll", "type": "vec2", "value": [1.0, 0.0] }
//!   ]
//! }
//! ```
//!
//! The shader's name is relative to the glTF file. The parameters set the
//! values that the shader declares under their names. For a shader that
//! declares none they are, at most four, `material.custom[0]` to `[3]` in
//! their order:
//! a `float` is `x`, a `vec2` `xy`, a `vec3` `xyz`, and a `vec4` or a
//! `color` (red, green, blue, alpha; alpha 1 if left out) all four. The
//! rest of a value is 0. A colour is linear, as all of glTF's are.
//! Other keys of the extras are the game's own.

use glam::Vec4;
use serde_json::Value;

/// The key of the shader's name.
pub(crate) const SHADER_KEY: &str = "ponko:shader";
/// The key of the parameter list.
pub(crate) const PARAMS_KEY: &str = "ponko:params";

/// What a parameter holds: how many of its four numbers count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamKind {
    Float,
    Vec2,
    Vec3,
    Vec4,
    Color,
}

impl ParamKind {
    pub(crate) const ALL: [Self; 5] = [Self::Float, Self::Vec2, Self::Vec3, Self::Vec4, Self::Color];

    /// Its name in the file.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Vec2 => "vec2",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::Color => "color",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// How many numbers it has.
    pub(crate) fn len(self) -> usize {
        match self {
            Self::Float => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 | Self::Color => 4,
        }
    }
}

/// One value of a custom material.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Param {
    pub name: String,
    pub kind: ParamKind,
    /// The numbers past the kind's length are 0.
    pub value: Vec4,
}

/// A custom material as its extras keep it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CustomExtras {
    /// The shader's name as written (relative to the glTF file).
    pub shader: Option<String>,
    pub params: Vec<Param>,
}

impl CustomExtras {
    /// Reads them from a material's `extras`; `Ok(None)` when it has
    /// neither key.
    ///
    /// # Errors
    /// What's wrong with them.
    pub(crate) fn read(extras: &Value) -> Result<Option<Self>, String> {
        let (shader, params) = (extras.get(SHADER_KEY), extras.get(PARAMS_KEY));
        if shader.is_none() && params.is_none() {
            return Ok(None);
        }
        let shader = match shader {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(other) => return Err(format!("\"{SHADER_KEY}\" must be a file name (got {other})")),
        };
        let list = match params {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(list)) => list.as_slice(),
            Some(other) => return Err(format!("\"{PARAMS_KEY}\" must be a list (got {other})")),
        };
        if list.len() > 16 {
            return Err(format!(
                "\"{PARAMS_KEY}\" has {} values; a material has room for 16",
                list.len()
            ));
        }
        let params = list
            .iter()
            .enumerate()
            .map(|(i, p)| Param::read(p).map_err(|e| format!("\"{PARAMS_KEY}\"[{i}]: {e}")))
            .collect::<Result<_, _>>()?;
        Ok(Some(Self { shader, params }))
    }
}

/// The values as `MaterialDesc::custom` has them, for a shader that declares
/// `values`; and what is wrong with them.
pub(crate) fn custom(params: &[Param], values: &crate::render::ShaderValues) -> ([Vec4; 4], Vec<String>) {
    let mut out = [Vec4::ZERO; 4];
    let mut problems = Vec::new();
    if values.is_empty() {
        for (to, p) in out.iter_mut().zip(params) {
            *to = p.value;
        }
        if params.len() > 4 {
            problems.push(format!(
                "a shader that declares no values reads four, this has {}",
                params.len()
            ));
        }
        return (out, problems);
    }
    for p in params {
        problems.extend(values.put(&mut out, &p.name, &p.named()).err());
    }
    (out, problems)
}

impl Param {
    fn named(&self) -> crate::assets::ParamValue {
        use crate::assets::ParamValue as Value;
        use crate::render::shader_values::on_screen;
        let v = self.value;
        match self.kind {
            ParamKind::Float => Value::Number(v.x),
            ParamKind::Vec2 => Value::Two(v.truncate().truncate()),
            ParamKind::Vec3 => Value::Three(v.truncate()),
            ParamKind::Vec4 => Value::Four(v),
            ParamKind::Color => {
                let [r, g, b] = v.truncate().to_array().map(on_screen);
                Value::Color(crate::color::Color::rgba(r, g, b, v.w))
            }
        }
    }

    fn read(p: &Value) -> Result<Self, String> {
        let name = p["name"].as_str().unwrap_or("").to_string();
        let kind_name = p["type"]
            .as_str()
            .ok_or("\"type\" must be float, vec2, vec3, vec4 or color")?;
        let kind = ParamKind::from_name(kind_name)
            .ok_or_else(|| format!("\"type\" must be float, vec2, vec3, vec4 or color (got \"{kind_name}\")"))?;
        let numbers: Vec<f32> = match &p["value"] {
            Value::Number(n) => vec![n.as_f64().unwrap_or(0.0) as f32],
            Value::Array(list) => list
                .iter()
                .map(|v| v.as_f64().map(|x| x as f32).ok_or("\"value\" must hold numbers"))
                .collect::<Result<_, _>>()?,
            other => return Err(format!("\"value\" must be a number or a list of numbers (got {other})")),
        };
        // A colour may leave its alpha out.
        let fits = numbers.len() == kind.len() || (kind == ParamKind::Color && numbers.len() == 3);
        if !fits {
            return Err(format!(
                "a {} value has {} numbers (got {})",
                kind.name(),
                kind.len(),
                numbers.len()
            ));
        }
        let mut value = Vec4::ZERO;
        for (i, x) in numbers.into_iter().enumerate() {
            value[i] = x;
        }
        if kind == ParamKind::Color && p["value"].as_array().is_some_and(|l| l.len() == 3) {
            value.w = 1.0;
        }
        Ok(Self { name, kind, value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn custom_values_are_read_from_the_extras_with_name_type_and_value() {
        let read = CustomExtras::read(&json!({
            "game": "its own",
            SHADER_KEY: "water.wgsl",
            PARAMS_KEY: [
                { "name": "tint", "type": "color", "value": [0.1, 0.4, 0.8] },
                { "name": "speed", "type": "float", "value": 2.5 },
                { "name": "scroll", "type": "vec2", "value": [1.0, -0.25] },
                { "name": "wave", "type": "vec3", "value": [3.0, 4.0, 5.0] },
            ],
        }))
        .unwrap()
        .unwrap();
        assert_eq!(read.shader.as_deref(), Some("water.wgsl"));
        assert_eq!(
            (read.params[1].name.as_str(), read.params[1].kind),
            ("speed", ParamKind::Float)
        );
        let (custom, _) = custom(&read.params, &Default::default());
        assert_eq!(
            custom[0],
            Vec4::new(0.1, 0.4, 0.8, 1.0),
            "a colour without alpha is opaque"
        );
        assert_eq!(custom[1], Vec4::new(2.5, 0.0, 0.0, 0.0));
        assert_eq!(custom[2], Vec4::new(1.0, -0.25, 0.0, 0.0));
        assert_eq!(custom[3], Vec4::new(3.0, 4.0, 5.0, 0.0));
        assert_eq!(CustomExtras::read(&json!({ "game": "its own" })).unwrap(), None);
    }

    #[test]
    fn a_shader_that_declares_its_values_gets_them_by_name() {
        let values = crate::render::ShaderValues::read(
            "var<private> speed: f32 = 1.0; // value\nvar<private> tint: vec3f = vec3f(1.0); // value color",
        )
        .unwrap();
        let param = |name: &str, kind, value| Param {
            name: name.into(),
            kind,
            value,
        };
        let params = [
            param("tint", ParamKind::Color, Vec4::new(0.25, 0.5, 1.0, 1.0)),
            param("speed", ParamKind::Float, Vec4::new(3.0, 0.0, 0.0, 0.0)),
            param("spede", ParamKind::Float, Vec4::ZERO),
        ];
        let (numbers, problems) = custom(&params, &values);
        let tint = numbers[0] + Vec4::new(1.0, 1.0, 1.0, 1.0);
        assert!((tint - Vec4::new(0.25, 0.5, 1.0, 3.0)).length() < 1e-4, "{tint}");
        assert!(problems[0].contains("did you mean `speed`"), "{problems:?}");
    }

    #[test]
    fn extras_that_dont_fit_say_what_is_wrong() {
        let read = |params: Value| CustomExtras::read(&json!({ PARAMS_KEY: params })).unwrap_err();
        assert!(read(json!([{ "type": "vec2", "value": [1] }])).contains("2 numbers"));
        assert!(read(json!([{ "type": "mat4", "value": 1 }])).contains("mat4"));
        assert!(read(Value::Array(vec![json!({ "type": "float", "value": 1 }); 17])).contains("16"));
        assert!(
            CustomExtras::read(&json!({ SHADER_KEY: 3 }))
                .unwrap_err()
                .contains("file name")
        );
        let rgb = CustomExtras::read(&json!({ PARAMS_KEY: [{ "type": "color", "value": [1, 0, 0] }] }));
        assert_eq!(rgb.unwrap().unwrap().params[0].value, Vec4::new(1.0, 0.0, 0.0, 1.0));
    }
}
