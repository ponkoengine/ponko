;; Sets the rotation of the entity it is given twice, and adds the answers.
(module
    (import "ponko" "set_field" (func $set (param i64 i32 i32 f64) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "Transform2D.rotation")
    (func (export "turn") (param i64 f64) (result i32)
        local.get 0 i32.const 0 i32.const 20 local.get 1 call $set
        local.get 0 i32.const 0 i32.const 20 local.get 1 call $set
        i32.add))
