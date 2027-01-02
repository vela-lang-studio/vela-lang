use xeno::compile;

fn execute(source: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let program = compile(source).map_err(|e| e.render("program.xeno", source))?;
    let mut output = Vec::new();
    program
        .run(&mut &*input, &mut output)
        .map_err(|e| e.render("program.xeno", source))?;
    Ok(output)
}

#[test]
fn byte_streams_preserve_nuls_non_utf8_and_eof() {
    let source = "fn main() {
        let mut c = io::read();
        while c >= 0 {
            io::write(c);
            c = io::read();
        }
        io::println(c);
        return;
    }";
    assert_eq!(execute(source, b"a\0\xff").unwrap(), b"a\0\xff-1\n");
    let err = execute("fn main(){io::write(256); return;}", b"").unwrap_err();
    assert!(err.contains("byte out of range"), "{err}");
}

#[test]
fn immutable_text_uses_utf8_byte_lengths_and_checked_indexing() {
    let source = r#"
        fn label() -> str { return "Xeno 船\n\"\\\0"; }
        fn main() {
            let s = label();
            io::print(s);
            io::println(text::len(s));
            io::write(text::byte(s, 0));
            return;
        }
    "#;
    assert_eq!(
        execute(source, b"").unwrap(),
        "Xeno 船\n\"\\\u{0}12\nV".as_bytes()
    );
    for i in [-1, 3] {
        let source = format!(r#"fn main()->i64 {{ return text::byte("abc", {i}); }}"#);
        assert!(execute(&source, b"").unwrap_err().contains("out of bounds"));
    }
    for invalid in [r#""a\q""#, r#""a"#, r#""\""#] {
        assert!(compile(&format!("fn main() {{ io::print({invalid}); return; }}")).is_err());
    }
}

#[test]
fn vector_access_can_be_shared_or_exclusive_for_one_call() {
    let source = "
        fn push_pair(out: &mut Vec<i64>, a: i64, b: i64) {
            vec::push(out, a);
            vec::push(&mut out, b);
            return;
        }
        fn sum(xs: &Vec<i64>) -> i64 {
            let mut i = 0;
            let mut total = 0;
            while i < vec::len(xs) {
                total = total + vec::get(xs, i);
                i = i + 1;
            }
            return total;
        }
        fn main() -> i64 {
            let mut data = vec::new();
            push_pair(&mut data, 19, 22);
            vec::set(&mut data, 0, 20);
            return sum(&data);
        }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    for op in ["vec::set(&mut xs, -1, 7);", "let bad = vec::get(&xs, 0);"] {
        let source = format!("fn main() {{ let mut xs = vec::new(); {op} return; }}");
        assert!(execute(&source, b"").unwrap_err().contains("out of bounds"));
    }
}

#[test]
fn stack_operations_and_print_use_the_original_types() {
    let source = r#"
        fn main() {
            let mut xs = vec::new();
            vec::push(&mut xs, 7);
            vec::push(&mut xs, -42);
            io::print(vec::pop(&mut xs));
            io::println("!");
            io::println(vec::len(&xs));
            return;
        }
    "#;
    assert_eq!(execute(source, b"").unwrap(), b"-42!\n1\n");
    let err = execute(
        "fn main()->i64 { let mut xs=vec::new(); return vec::pop(&mut xs); }",
        b"",
    )
    .unwrap_err();
    assert!(err.contains("empty vector"), "{err}");
}

#[test]
fn standard_min_uses_a_separate_namespace_and_each_argument_once_in_order() {
    let source = "fn min(x: i64) -> i64 { return x + 1; }
        fn read() -> i64 { let v = io::read(); io::write(v); return v; }
        fn main() -> i64 { return min(math::min(read(), read())); }";
    assert_eq!(execute(source, &[43, 41]).unwrap(), b"+)42\n");
}

#[test]
fn extrema_support_every_signed_input_and_prove_which_operand_is_returned() {
    let source = "fn range(x: i64, y: i64) -> i64
        ensures result >= x && result >= y;
        ensures result == x || result == y;
    { return math::max(x, y); }
    fn main() -> i64 ensures result == 42; {
        let low = -9223372036854775808;
        let high = 9223372036854775807;
        assert math::min(low, high) == low;
        assert range(low, high) == high;
        return math::max(42, 42);
    }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    compile(source).unwrap().verify_total().unwrap();
}

#[test]
fn abs_excludes_only_the_integer_with_no_positive_counterpart() {
    let source = "fn main() -> i64 ensures result == 42; {
        assert math::abs(0) == 0;
        assert math::abs(-9223372036854775807) == 9223372036854775807;
        return math::abs(-42);
    }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    compile(source).unwrap().verify_total().unwrap();
    let bad = "fn f(x:i64) -> i64 { return math::abs(x); }";
    let err = compile(bad).unwrap().verify().unwrap_err();
    assert!(
        err.message.contains("call precondition") && err.message.contains("x=-9223372036854775808"),
        "{err:?}"
    );
    assert_eq!(err.offset, bad.find("math::abs"));
}

#[test]
fn standard_precondition_errors_resolve_to_the_embedded_source() {
    let source = "fn main() -> i64 { return math::abs(-9223372036854775808); }";
    let err = execute(source, b"").unwrap_err();
    assert!(
        err.starts_with("std/math.xeno:")
            && err.contains("precondition failed")
            && err.contains("requires x !="),
        "{err}"
    );
}

#[test]
fn clamp_obeys_the_closed_interval_and_requires_ordered_bounds() {
    let source = "fn bounded(x:i64, low:i64, high:i64) -> i64
            requires low <= high;
            ensures low <= result && result <= high;
            ensures x >= low || result == low;
            ensures x <= high || result == high;
            ensures x < low || x > high || result == x;
        { return math::clamp(x, low, high); }
        fn main() -> i64 ensures result == 42; {
            assert bounded(3, -1, 2) == 2;
            assert bounded(0, 5, 5) == 5;
            return bounded(42, 0, 100);
        }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    compile(source).unwrap().verify_total().unwrap();
    let bad = "fn main() -> i64 { return math::clamp(1, 20, 10); }";
    assert!(
        execute(bad, b"")
            .unwrap_err()
            .contains("precondition failed")
    );
    let err = compile(bad).unwrap().verify().unwrap_err();
    assert_eq!(err.offset, bad.find("math::clamp"));
    assert!(err.message.contains("call precondition"), "{err:?}");
}

#[test]
fn power_of_two_alignment_never_wraps_or_rounds_the_wrong_way() {
    let source = "fn block(n:i64) -> i64
        requires n>=0 && n<=9223372036854771712;
        ensures result >= n;
        ensures result - n < 4096;
        ensures result & 4095 == 0;
    { return mem::align_up(n, 4096); }
    fn main() -> i64 {
        assert block(1) == 4096;
        assert block(0) == 0;
        assert block(4096) == 4096;
        assert block(9223372036854771712) == 9223372036854771712;
        assert mem::align_up(9223372036854775807, 1) == 9223372036854775807;
        return mem::align_up(41, 2);
    }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    compile(source).unwrap().verify_total().unwrap();
    for args in ["-1, 2", "0, 0", "1, 3", "1, -8", "9223372036854775807, 2"] {
        let src = format!("fn main() -> i64 {{ return mem::align_up({args}); }}");
        assert!(
            execute(&src, b"")
                .unwrap_err()
                .contains("precondition failed")
        );
        let err = compile(&src).unwrap().verify().unwrap_err();
        assert_eq!(err.offset, src.find("mem::align_up"));
        assert!(err.message.contains("call precondition"), "{err:?}");
    }
}

#[test]
fn aligned_ranges_fit_around_a_payload_without_affecting_neighboring_pages() {
    let source = "fn main() -> i64 ensures result == 42; {
        assert mem::align_down(9223372036854775807, 4096) == 9223372036854771712;
        assert mem::align_down(0, 1) == 0;
        assert mem::align_down(42, 8) == 40;
        assert mem::align_down(48, 8) == 48;
        return mem::align_down(43, 2);
    }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    compile(source).unwrap().verify_total().unwrap();
}

#[test]
fn only_referenced_standard_bodies_join_the_user_program() {
    let source = "fn spare() -> i64 { return 1; }
        fn main() -> i64 { return math::max(42, 41); }";
    let proof = compile(source).unwrap().verify_total().unwrap();
    assert!(proof.smt2.contains("; spare\n") && proof.smt2.contains("; max\n"));
    assert!(!proof.smt2.contains("; min\n") && !proof.smt2.contains("; abs\n"));
    let bad = source.replace("return 1;", "assert false; return 1;");
    assert!(
        compile(&bad)
            .unwrap()
            .verify()
            .unwrap_err()
            .message
            .contains("spare")
    );
    let composed = "fn main() -> i64 { return math::clamp(42, 1, 50); }";
    let proof = compile(composed).unwrap().verify_total().unwrap();
    for item in ["min", "max", "clamp"] {
        assert_eq!(proof.smt2.matches(&format!("; {item}\n")).count(), 1);
    }
    assert!(!proof.smt2.contains("; abs\n"));
    assert_eq!(execute(composed, b"").unwrap(), b"42\n");
}

#[test]
fn certificates_report_the_unsupported_call_in_a_single_function_using_the_library() {
    let source = r#"pub extern "C" fn page(n:i64) -> i64 { return mem::align_down(n, 4096); }"#;
    let err = xeno::certify(source, None).unwrap_err();
    assert!(
        err.message.contains("unsupported certified expression"),
        "{err:?}"
    );
    assert_eq!(err.offset, source.find("mem::"));
}
