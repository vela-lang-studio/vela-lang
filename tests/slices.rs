use vela::compile;

const SAMPLE: &str = "fn last(xs:&[u16])->u16
    requires xs.len() > 0;
    ensures result == xs[xs.len()-1];
    { return xs[xs.len()-1]; }

fn forward(data:&[u16])->u16
    requires data.len()>0;
    ensures result==old(data[data.len()-1]);
    { return last(data); }

struct Payload { words:[u16;3], more:i64 }
struct Frame { tag:u8, payload:Payload }
fn main()->i64 ensures result==42; {
    let a=[u16(40)];
    let packet=Frame{tag:u8(1),payload:Payload{more:-1,words:[u16(7),u16(9),u16(2)]}};
    return i64(forward(&a))+i64(last(&packet.payload.words));
}";

#[test]
fn a_slice_parameter_accepts_different_lengths_and_nested_arrays() {
    let p = compile(SAMPLE).unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = Vec::new();
        run(&p, &mut &b""[..], &mut out).unwrap();
        assert_eq!(out, b"42\n");
    }
    p.verify_total().unwrap();
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn executable(src: &str, direct: bool) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run");
    let p = compile(src).unwrap();
    if direct {
        std::fs::write(&path, p.emit_elf().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    } else {
        p.build_native(vela::NativeTarget::Executable, &path, &[])
            .unwrap();
    }
    std::process::Command::new(path).output().unwrap()
}

fn check(src: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = vec![];
        run(&p, &mut &b""[..], &mut out).unwrap();
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = executable(src, direct);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected);
    }
}

#[test]
fn native_slice_descriptors_remain_distinct_across_calls_and_keep_element_width() {
    check(SAMPLE, b"42\n");
    for (ty, value) in [
        ("i8", "-128"),
        ("u8", "255"),
        ("i16", "-32768"),
        ("u16", "65535"),
        ("i32", "-2147483648"),
        ("u32", "4294967295"),
        ("i64", "-9223372036854775808"),
        ("u64", "0xffffffffffffffff"),
    ] {
        let src = format!(
            "fn read(a:&[{ty}],b:&[{ty}],j:i64)->{ty}
                requires a.len()>0 && 0<=j && j<b.len();
                ensures result==b[j];
            {{
                let x=a[0];
                return b[j];
            }}
            fn main()->i64 {{
                let a=[{ty}(0)];
                let b=[{ty}(1),{ty}({value})];
                assert read(&a,&b,1)=={ty}({value});
                assert read(&b,&a,0)=={ty}(0);
                return 42;
            }}"
        );
        compile(&src).unwrap().verify_total().unwrap();
        check(&src, b"42\n");
    }
}

#[test]
fn half_open_slices_can_be_empty_and_forward_a_smaller_region() {
    let src = "fn size(a:&[u8])->i64 ensures result==a.len(); {return a.len();}
    fn head(a:&[u8])->u8 requires a.len()>0; ensures result==a[0]; {return a[0];}
    fn pick(a:&[u8], i:i64)->u8
        requires 0<=i && i<a.len();
        ensures result==a[i];
    {
        assert size(&a[..i])==i;
        assert size(&a[i..i])==0;
        return head(&a[i..]);
    }
    fn main()->i64 ensures result==42; {
        let a=[u8(20),u8(21),u8(42),u8(8)];
        assert size(&a[..])==4;
        assert size(&a[4..4])==0;
        return i64(pick(&a[1..3],1));
    }";
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
}

fn trapped(src: &str, offset: usize, why: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = vec![];
        let err = run(&p, &mut &b""[..], &mut out).unwrap_err();
        assert_eq!(err.offset, Some(offset));
        assert_eq!(err.message, why);
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = executable(src, direct);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, expected);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!(
                "{} byte {offset}: {why}\n",
                if direct { "error at" } else { "vela:" }
            )
        );
    }
}

#[test]
fn range_bounds_use_full_width_and_both_endpoints_are_evaluated_once() {
    let code = "fn mark(n:i64,c:i64)->i64 {io::write(c);return n;}
        fn length(xs:&[u32])->i64 {io::write(67);return xs.len();}
        fn main()->i64 {let a=[u32(5);3];return length(&a[mark(1,65)..mark(3,66)])+40;}";
    check(code, b"ABC42\n");
    for (lo, hi) in [
        (-1, 3),
        (2, 1),
        (0, -1),
        (0, 4),
        (1i64 << 32, 1i64 << 32),
        (0, i64::MAX),
    ] {
        let src = code
            .replace("1,65", &format!("{lo},65"))
            .replace("3,66", &format!("{hi},66"));
        trapped(
            &src,
            src.rfind("[mark").unwrap(),
            "slice out of bounds",
            b"AB",
        );
        let pure = format!("fn f(xs:&[u8])->i64 {{return (&xs[{lo}..{hi}]).len();}}");
        let err = compile(&pure).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("slice out of bounds"), "{err:?}");
        assert_eq!(err.offset, pure.rfind('['));
    }
}

#[test]
fn reading_a_slice_is_restricted_to_that_slice_even_if_the_owner_is_larger() {
    for i in [-1, 1, 1i64 << 32, i64::MAX] {
        let src = format!(
            "fn at(xs:&[i64])->i64 {{return xs[{i}];}}
            fn main()->i64 {{let a=[19,42,1];return at(&a[1..2]);}}"
        );
        trapped(
            &src,
            src.find(&format!("[{i}]")).unwrap(),
            "array index out of bounds",
            b"",
        );
        let err = compile(&src).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("array index out of bounds"), "{err:?}");
    }
}

#[test]
fn slices_do_not_escape_their_call_or_change_the_element_type() {
    for (src, why) in [
        ("fn f(x:&[i8])->&[i8] {return x;}", "escape"),
        ("fn f() {let a=[0];let y=&a;return;}", "cannot be stored"),
        ("fn f(x:&[i8]) {let y=x;return;}", "cannot be stored"),
        ("struct Hidden { data:&[u8] } fn f(){return;}", "field"),
        (
            "fn f(x:&[u8]) {x[0]=u8(1);return;}",
            "expected a fixed array",
        ),
        (
            "fn f(x:&[i8]){return;} fn g(){let a=[u8(1)];f(&a);return;}",
            "expected &[i8], found &[u8]",
        ),
        (
            "fn f(x:&[i8]){return;} fn g(){let a=[i8(1)];f(&a[0]);return;}",
            "expected '..'",
        ),
        (
            "fn f(x:&[i8]){return;} fn g(){let a=[i8(1)];f(&a[false..]);return;}",
            "expected i64",
        ),
        (
            "fn f(x:&[i8]){return;} fn g(){let a=[i8(1)];f(&a[..u8(1)]);return;}",
            "expected i64",
        ),
        (r#"extern "C" fn outside(a:&[u8]);"#, "C ABI"),
    ] {
        let err = compile(src).unwrap_err();
        assert!(err.message.contains(why), "{src}: {err:?}");
    }
}

#[test]
fn loads_from_tight_bytes_check_width_and_order_at_the_start_of_a_slice() {
    let src = r#"fn main()->i64 ensures result==42; {
        let payload=[u8(1),u8(0x80),u8(0x2a),u8(0),u8(0xff),u8(8),u8(7),u8(6),u8(5),u8(2)];
        assert bytes::load_u16_be(&payload[1..])==u16(0x802a);
        assert bytes::load_u16_le(&payload[1..3])==u16(0x2a80);
        assert bytes::load_u32_be(&payload[1..5])==u32(0x802a00ff);
        assert bytes::load_u32_le(&payload[1..])==u32(0xff002a80);
        assert bytes::load_u64_be(&payload[1..9])==u64(0x802a00ff08070605);
        assert bytes::load_u64_le(&payload[1..])==u64(0x05060708ff002a80);
        return 42;
    }"#;
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
}

#[test]
fn slice_preconditions_use_the_lengths_of_constructible_owners() {
    for (ty, limit) in [("u8", 65536), ("i16", 32768), ("u32", 16384), ("u64", 8192)] {
        let src = format!("fn max(a:&[{ty}]) requires a.len()>{limit}; {{return;}}");
        let error = compile(&src).unwrap().verify_total().unwrap_err();
        assert!(
            error.message.contains("inconsistent preconditions"),
            "{error:?}"
        );
        let src = format!(
            "fn max(a:&[{ty}]) requires a.len()=={limit}; {{return;}}
             fn any(a:&[{ty}]) {{ assert 0<=a.len() && a.len()<={limit};return; }}"
        );
        compile(&src).unwrap().verify_total().unwrap();
    }
    let src = "fn vector(v:&Vec<i64>) requires vec::len(v)>65536; {return;}";
    compile(src).unwrap().verify_total().unwrap();
}
