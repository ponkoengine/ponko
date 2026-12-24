;; Grows its memory a page at a time until growing fails; returns the
;; pages it got.
(module (memory 1)
    (func (export "hoard") (result i32)
        (block $done (loop $l
            (br_if $done (i32.eq (memory.grow (i32.const 1)) (i32.const -1)))
            br $l))
        memory.size))
