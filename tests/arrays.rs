#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "support/native_run.rs"]
mod native_run;

use xeno::compile;

#[test]
fn fixed_integer_arrays_have_an_inline_layout() {
    for (width, types) in [
        (1, ["i8", "u8"]),
        (2, ["i16", "u16"]),
        (4, ["i32", "u32"]),
        (8, ["i64", "u64"]),
    ] {
        for ty in types {
            let source = format!(
                "struct Frame {{ tag: u8, data: [{ty}; 5], tail:u8 }}
                fn main()->i64 {{
                    assert mem::size_of([{ty}; 5]) == {width} * 5;
                    assert mem::align_of([{ty}; 5]) == {width};
                    assert mem::offset_of(Frame, data) == {width};
                    assert mem::offset_of(Frame, tail) == {width} * 6;
                    assert mem::size_of(Frame) == {width} * 7;
                    return 42;
                }}"
            );
            let program = compile(&source).unwrap();
            let mut out = Vec::new();
            program.run(&mut &b""[..], &mut out).unwrap();
            assert_eq!(out, b"42\n");
            program.verify_total().unwrap();
        }
    }
}

#[test]
fn c_headers_expose_native_arrays_and_reject_stale_element_types_or_lengths() {
    let source = r#"pub struct Packet { id:u32, bytes:[u8; 3] }
        pub extern "C" fn echo_packet(packet:Packet) -> Packet {
            return packet;
        }"#;
    let dir = tempfile::tempdir().unwrap();
    let header = compile(source).unwrap().c_header();
    for alternative in ["u8; 3", "u8; 4", "i8; 3"] {
        let next = compile(&source.replace("u8; 3", alternative))
            .unwrap()
            .c_header();
        let caller = format!(
            "{header}\n{next}\n_Static_assert(sizeof(struct Packet)==8, \"packet size\");\nint get(struct Packet p) {{return p.bytes[1];}}"
        );
        std::fs::write(dir.path().join("probe.c"), caller).unwrap();
        let out = std::process::Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(dir.path())
            .args(["-std=c11", "-pedantic-errors", "-fsyntax-only", "probe.c"])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), alternative == "u8; 3", "{errors}");
        if !out.status.success() {
            assert!(errors.contains("Packet.bytes type"), "{errors}");
        }
    }
}

#[test]
fn fixed_array_shape_is_part_of_the_type() {
    for (from, to) in [("u8; 2", "u8; 3"), ("u8; 2", "i8; 2"), ("u32; 2", "u64; 1")] {
        let bad = format!("fn copy(a:[{from}])->[{to}]{{ return a; }}");
        let err = compile(&bad).unwrap_err();
        assert_eq!(err.message, format!("expected [{to}], found [{from}]"));
    }
    for ty in [
        "[u8;0]",
        "[u16;32769]",
        "[i64;0x7fff_ffff_ffff_ffff]",
        "[u8;-1]",
        "[u16;n]",
        "[bool;4]",
        "[Vec<i64>;4]",
        "[[u8;2];2]",
    ] {
        let src = format!("fn f(a:{ty}) {{ return; }}");
        assert!(compile(&src).is_err(), "{src}");
    }
    for ty in ["[u8;65_536]", "[i16;0x8000]", "[i64;0b10000000000000]"] {
        compile(&format!("fn f(a:{ty})->{ty} {{ return a; }}")).unwrap();
    }
    for src in [
        r#"extern "C" fn f(a:[u8;6]);"#,
        r#"extern "C" fn f()->[u8;6];"#,
    ] {
        assert!(compile(src).unwrap_err().message.contains("C ABI"));
    }
}

const SAMPLE: &str = "fn make(seed: u16)->[u16; 3]
    ensures result.len() == 3;
    ensures result[0] == seed && result[2] == seed;
    ensures mem::size_of([u16; 3]) == 6;
{
    return [seed; 3];
}
fn main()->i64 ensures result == 42; {
    let pair = [i16(-1), i16(2)];
    let a:[u16; 3] = make(u16(40));
    assert pair[0] == i16(-1);
    return i64(a[2]) + i64(pair[1]);
}";

#[test]
fn literal_elements_and_repeat_initializers_produce_indexable_values() {
    let program = compile(SAMPLE).unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}

#[test]
fn array_proofs_pack_in_address_order_and_bounds_use_the_full_signed_index() {
    let proof = compile(SAMPLE).unwrap().verify_total().unwrap();
    assert!(proof.scope().contains("array"));
    assert!(proof.smt2.contains("(set-logic QF_BV)"));
    let source = "struct Frame { tag:u8, data:[i16; 3] }
        fn at(frame:Frame, i:i64) -> i16
            requires 0 <= i && i < frame.data.len();
            ensures result == old(frame.data[i]);
        { return frame.data[i]; }";
    compile(source).unwrap().verify_total().unwrap();
    for n in [-1, 3, 1i64 << 32, i64::MAX] {
        let bad = source.replace("0 <= i && i < frame.data.len()", &format!("i == {n}"));
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert_eq!(err.offset, bad.find("[i]"));
        assert!(err.message.contains("array index out of bounds"), "{err:?}");
        assert!(err.message.contains("frame.data[2]="), "{err:?}");
        assert!(
            err.message.contains(&format!("index={n}, length=3")),
            "{err:?}"
        );
    }
}

const INPUT: &str = "fn pair(x:i64)->[i64;2] { return [x, x]; }
fn main()->i64 {
    let a = [io::read(); 3];
    assert pair(io::read()).len() == 2;
    let b = [io::read(), io::read()];
    return a[2] + b[0] * 2 + b[1];
}";

#[test]
fn jit_and_interpreter_agree_on_array_effect_order_and_full_width_bounds() {
    for run in [xeno::Program::run, xeno::Program::run_jit] {
        for src in [SAMPLE, INPUT] {
            let mut out = vec![];
            run(&compile(src).unwrap(), &mut &[10u8, 5, 12, 8][..], &mut out).unwrap();
            assert_eq!(out, b"42\n");
        }
        for i in [-1, 2, 1i64 << 32, i64::MAX] {
            let src = INPUT.replace("b[1]", &format!("b[{i}]"));
            let err = run(
                &compile(&src).unwrap(),
                &mut &[10u8, 5, 12, 8][..],
                &mut vec![],
            )
            .unwrap_err();
            assert_eq!(err.offset, src.rfind('['));
            assert_eq!(err.message, "array index out of bounds");
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod native {
    use super::*;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        process::{Command, Output},
    };

    fn execute(source: &str, direct: bool) -> Output {
        native_run::execute(&compile(source).unwrap(), direct, &[10, 5, 12, 8])
    }

    fn values_and_errors(direct: bool) {
        for source in [SAMPLE, INPUT] {
            let out = execute(source, direct);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(out.stdout, b"42\n");
        }
        for i in [-1, 3, 1i64 << 32, i64::MAX] {
            let src = SAMPLE.replace("a[2]", &format!("a[{i}]"));
            let out = execute(&src, direct);
            let pos = src.find(&format!("[{i}]")).unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains(&format!("byte {pos}: array index out of bounds")),
                "{out:?}"
            );
        }
    }

    #[test]
    fn optimized_arrays_keep_integer_widths_and_caller_owned_storage() {
        values_and_errors(false);
    }

    #[test]
    fn direct_arrays_keep_integer_widths_and_caller_owned_storage() {
        values_and_errors(true);
    }

    fn all_paths(src: &str) {
        let program = compile(src).unwrap();
        program.verify_total().unwrap();
        for run in [xeno::Program::run, xeno::Program::run_jit] {
            let mut out = Vec::new();
            run(&program, &mut &b""[..], &mut out).unwrap();
            assert_eq!(out, b"42\n");
        }
        for direct in [true, false] {
            let out = execute(src, direct);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(out.stdout, b"42\n");
        }
    }

    #[test]
    fn direct_arrays_reuse_temporaries_after_each_statement_but_not_between_arguments() {
        let source = format!(
            "fn combine(a:[u8;65536], b:[u8;65536])->i64
                ensures result==i64(old(a)[0])+i64(old(b)[65535]);
                {{return i64(a[0])+i64(b[65535]);}}
             fn make(n:u8)->[u8;65536] {{return [n;65536];}}
             fn main()->i64 {{
                let mut a=[u8(0);65536];
                {}
                return combine(make(a[0]),make(u8(2)));
             }}",
            "a=[u8(40);65536];".repeat(128)
        );
        run_with_small_stack(&source);
    }

    #[test]
    fn a_write_to_an_unrelated_array_does_not_force_a_copy_of_each_read_only_argument() {
        let params = (0..16)
            .map(|i| format!("a{i}:[u8;65536],"))
            .collect::<String>();
        let args = "a,".repeat(16);
        run_with_small_stack(&format!(
            "fn read({params} b:&mut [u8])->i64 {{
                b[0]=u8(2);
                return i64(a15[0])+i64(b[0]);
            }}
            fn main()->i64 {{
                let mut a=[u8(40);65536];
                let mut b=[u8(1)];
                return read({args} &mut b);
            }}"
        ));
    }

    fn run_with_small_stack(source: &str) {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("run");
        fs::write(&exe, compile(source).unwrap().emit_elf().unwrap()).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let out = Command::new("sh")
            .args(["-c", r#"ulimit -c 0 && ulimit -S -s 1024 && exec "$0""#])
            .arg(exe)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }

    #[test]
    fn native_indexing_of_inline_fields_keeps_only_the_selected_integer() {
        let src = format!(
            "struct P{{a:[i64;8192]}} fn main()->i64 {{
                let p=P{{a:[io::read();8192]}};
                return {}0{};
            }}",
            "p.a[".repeat(100),
            "]".repeat(100)
        );
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("run");
        compile(&src)
            .unwrap()
            .build_native(xeno::NativeTarget::Executable, &exe, &[])
            .unwrap();
        let out = Command::new("sh")
            .args([
                "-c",
                r#"ulimit -c 0 && ulimit -S -s 1024 && printf '*' | "$0""#,
            ])
            .arg(exe)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }

    #[test]
    fn a_network_field_round_trips_while_unrelated_octets_stay_unchanged() {
        let src = fs::read_to_string("examples/verified/inline_frame.xeno").unwrap();
        all_paths(&src);
        let bad = src.replace("    return next;", "    next.data[0] = u8(0); return next;");
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("postcondition"), "{err:?}");
    }

    #[test]
    fn assignment_checks_the_index_before_evaluating_the_right_hand_side() {
        let code = "fn tap(c:i64,x:i64)->i64 {io::write(c);return x;}
            fn main()->i64 {
                let mut a = [11,12];
                a[tap(65,1)] = tap(66,a[1]+30);
                return a[1];
            }";
        for i in [1, -1, 2, 1i64 << 32, i64::MAX] {
            let src = code.replace("65,1", &format!("65,{i}"));
            let p = compile(&src).unwrap();
            let offset = src.find("[tap").unwrap();
            let expected: &[u8] = if i == 1 { b"AB42\n" } else { b"A" };
            for run in [xeno::Program::run, xeno::Program::run_jit] {
                let mut out = vec![];
                let result = run(&p, &mut &b""[..], &mut out);
                assert_eq!(result.is_ok(), i == 1, "{result:?}");
                if let Err(err) = result {
                    assert_eq!(err.message, "array index out of bounds");
                    assert_eq!(err.offset, Some(offset));
                }
                assert_eq!(out, expected);
            }
            for direct in [true, false] {
                let out = execute(&src, direct);
                assert_eq!(out.status.code(), Some(i32::from(i != 1)), "{out:?}");
                if i != 1 {
                    assert!(
                        String::from_utf8_lossy(&out.stderr)
                            .contains(&format!("byte {offset}: array index out of bounds")),
                        "{out:?}"
                    );
                }
                assert_eq!(out.stdout, expected);
            }
        }
    }

    #[test]
    fn indexed_assignment_preserves_other_elements_and_nested_copies() {
        all_paths(
            "struct Block { tag:u16, bytes:[u8;4] }
            struct Outer { block:Block, tail:i64 }
            fn replace(xs:[u8;4], i:i64, v:u8, j:i64)->[u8;4]
                requires 0 <= i && i < xs.len();
                requires 0 <= j && j < xs.len();
                ensures result[i] == v;
                ensures i == j || result[j] == xs[j];
                ensures i == 1 || result[1] == xs[1];
            {
                let mut next = xs;
                next[i] = v;
                return next;
            }
            fn main()->i64 ensures result==42; {
                let orig = [u8(0),u8(1),u8(2),u8(3)];
                let changed = replace(orig, 2, u8(40), 3);
                let mut p=Outer {block:Block {tag:u16(7), bytes:changed}, tail:-2};
                let q=p;
                p.block.bytes[i64(p.block.bytes[1])] = p.block.bytes[2];
                assert changed[1] == u8(1) && q.block.bytes[1] == u8(1);
                assert p.block.tag == u16(7) && p.tail == -2;
                assert orig[2] == u8(2) && p.block.bytes[3] == u8(3);
                return i64(p.block.bytes[1])+i64(orig[2]);
            }",
        );
    }

    #[test]
    fn whole_field_array_assignment_cannot_change_an_earlier_copy() {
        all_paths(
            "struct Block { tag:u16, bytes:[u8;3] }
            struct Outer { block:Block, tail:i64 }
            fn main()->i64 ensures result==42; {
                let mut packet=Outer {block:Block {tag:u16(40), bytes:[u8(1);3]}, tail:-2};
                let prev=packet;
                let saved=packet.block.bytes;
                packet.block.bytes=[u8(10),u8(20),u8(2)];
                assert saved[1]==u8(1);
                assert prev.block.bytes[1]==u8(1);
                assert packet.block.bytes[1]==u8(20);
                assert packet.tail == -2;
                return i64(packet.block.tag)+i64(packet.block.bytes[2]);
            }",
        );
    }
}

#[test]
fn an_index_cannot_bypass_move_mutability_or_call_checks() {
    for (src, expected) in [
        ("fn bad(a:[i64;1]) { a[0]=0;return; }", "immutable"),
        (
            "fn bad() { let mut a=[0];a[u8(0)]=0;return; }",
            "expected i64",
        ),
        (
            "fn bad() { let mut a=[u8(0)];a[0]=0;return; }",
            "expected u8",
        ),
        (
            "fn bad() { let mut a=0;a[0]=0;return; }",
            "expected a fixed array",
        ),
        (
            "fn take(v:Vec<i64>)->i64 {return vec::len(&v);}
          fn bad() { let x=vec::new();let mut a=[0];a[take(x)]=vec::len(&x);return; }",
            "moved",
        ),
        (
            "fn bad() { let mut v=vec::new();let mut a=[0];let b=v;a[vec::len(&v)]=0;return; }",
            "moved",
        ),
    ] {
        let err = compile(src).unwrap_err();
        assert!(err.message.contains(expected), "{src}: {err:?}");
    }
    let src = "fn repeat()->i64 {let mut a=[0];a[repeat()]=0;return a[0];}";
    let err = compile(src).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("missing decreases"), "{err:?}");
}

#[test]
fn stores_are_obligations_at_the_index_even_if_the_right_hand_side_would_fail() {
    let src = "fn f(i:i64) requires i == 4294967296; {
        let mut a=[0;3];
        a[i]=1/0;
        return;
    }";
    let err = compile(src).unwrap().verify_total().unwrap_err();
    assert_eq!(err.offset, src.find("[i]"));
    assert!(
        err.message.contains("array index out of bounds")
            && err.message.contains("index=4294967296, length=3"),
        "{err:?}"
    );
    let src = r#"pub extern "C" fn peek(i:i64)->i64 { let a=[1,2];return a[i]; }"#;
    let err = xeno::certify(src, None).unwrap_err();
    assert!(err.message.contains("unsupported"), "{err:?}");
}

#[test]
fn constant_addresses_need_no_array_wide_shifts_in_a_proof() {
    let src = "fn f(a:[u8;32])->u8 ensures result==u8(42); {
        let mut b=a;
        b[31]=u8(42);
        assert a[0]==b[0];
        return b[31];
    }";
    let proof = compile(src).unwrap().verify_total().unwrap();
    assert!(!proof.smt2.contains("bvshl") && !proof.smt2.contains("bvlshr"));
}
