;; `add.wat` with the other operation.
(module
    (func (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.sub)
    (func (export "nothing")))
