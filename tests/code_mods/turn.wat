;; Sets the rotation of the entity it is given to half a radian.
(module
    (import "ponko" "set_field" (func $set (param i64 i32 i32 f64) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "Transform2D.rotation")
    (func (export "turn") (param i64) (result i32)
        local.get 0 i32.const 0 i32.const 20 f64.const 0.5 call $set))
