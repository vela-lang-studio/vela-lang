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
