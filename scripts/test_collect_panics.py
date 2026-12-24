#!/usr/bin/env python3
"""Tests of the panic check's scanner (no Rust build required)."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("collect_panics", Path(__file__).with_name("collect-panics.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def bare(text):
    return [code for _, code in check.bare(text)]


class ScannerTests(unittest.TestCase):
    def test_a_panic_without_a_message_is_found(self):
        text = "fn f() { x.unwrap(); assert!(a, ); assert_eq!(a, f(b, c)); panic!(); todo!() }"
        self.assertEqual(bare(text), [".unwrap()", "assert!(a, )", "assert_eq!(a, f(b, c))", "panic!()", "todo!()"])

    def test_a_message_is_enough(self):
        text = 'fn f() { x.expect("set above"); assert!(a, "why"); assert_eq!(a, b, "{c}; d"); panic!("{e}"); }'
        self.assertEqual(bare(text), [])

    def test_literals_and_comments_are_no_panics(self):
        text = """// x.unwrap()
const S: &str = r#"unwrap() " x.unwrap()"#;
/* assert!(false); */
const C: char = '"';
fn f() { assert!(x != ","); }
"""
        self.assertEqual(bare(text), ['assert!(x != ",")'])

    def test_debug_and_compile_time_asserts_may_be_bare(self):
        self.assertEqual(bare("const _: () = assert!(A < B);\nconst _: () = {\n    assert!(A < B);\n};"), [])
        self.assertEqual(bare("fn f() { debug_assert!(a); debug_assert_eq!(a, b); }"), [])

    def test_tests_are_left_out_and_code_after_them_is_not(self):
        text = "#[cfg(test)] mod tests { fn t() { assert!(false); } }\nfn f() { x.unwrap(); }"
        self.assertEqual(bare(text), [".unwrap()"])
        text = "struct S { #[cfg(test)]\n field: usize,\n}\nimpl S { fn f() { assert!(false); } }"
        self.assertEqual(bare(text), ["assert!(false)"])

    def test_the_line_is_the_panics(self):
        self.assertEqual(list(check.bare("fn f() {\n\n    x.unwrap();\n}")), [(3, ".unwrap()")])


if __name__ == "__main__":
    unittest.main()
