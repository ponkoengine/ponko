(module
    (import "ponko" "cast_ray" (func $ray (param f32 f32 f32 f32 f32) (result f32)))
    ;; crawl(x, y, heading) -> the heading to move with
    (func (export "crawl") (param $x f32) (param $y f32) (param $h f32) (result f32)
      (local $wall i32) (local $floor i32)
      (local.set $wall (f32.ge (call $ray (local.get $x) (f32.add (local.get $y) (f32.const 4))
                                          (local.get $h) (f32.const 0) (f32.const 8)) (f32.const 0)))
      (local.set $floor (f32.ge (call $ray (f32.add (local.get $x) (f32.mul (local.get $h) (f32.const 7)))
                                           (f32.add (local.get $y) (f32.const 4))
                                           (f32.const 0) (f32.const 1) (f32.const 8)) (f32.const 0)))
      (if (result f32) (i32.or (local.get $wall) (i32.eqz (local.get $floor)))
        (then (f32.neg (local.get $h)))
        (else (local.get $h)))))
