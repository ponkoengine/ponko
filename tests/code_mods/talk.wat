(module
    (import "ponko" "log" (func $log (param i32 i32)))
    (import "ponko" "dt" (func $dt (result f32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "hello from a mod")
    (func (export "talk") (result f32) (call $log (i32.const 0) (i32.const 16)) (call $dt)))
