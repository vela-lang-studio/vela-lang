use super::{Format, Session};
use std::{fs, path::Path, process::Command};

pub(super) fn check(session: &Session) {
    recompile_library(session);
    diagnostics(session);
    byte_operations(session);
    runtime_inputs(session);
    for source in [
        include_str!("../../examples/verified/alignment.xeno"),
        include_str!("../../examples/verified/byte_order.xeno"),
    ] {
        session.expect(source, b"", b"42\n");
    }
    session.expect(
        r#"fn min(x:i64,y:i64)->i64 {return x+y;}
        fn max(x:i64,y:i64)->i64 {return x-y;}
        fn clamp()->i64 {return 2;}
        fn main()->i64 {
            let math = min(1,2);
            assert math==3 && max(10,3)==7;
            let x=math // not bytes::store_u32_be()
                :: clamp(43,0,39);
            assert x==39 && math::max(10,3)==10 && math::min(10,3)==3;
            assert mem::size_of(u16)==2 && mem::align_down(47,8)==40;
            return mem::align_up(x,8)+clamp();
        }"#,
        b"",
        b"42\n",
    );
}

fn copy_package(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in src.read_dir().unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_package(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn recompile_library(session: &Session) {
    let work = session.work.path();
    copy_package(Path::new("bootstrap"), &work.join("bootstrap"));
    for dir in ["scripts", "std", "src/backends/x86_64"] {
        fs::create_dir_all(work.join(dir)).unwrap();
    }
    let script = "scripts/bootstrap-native-source.py";
    for path in [
        script,
        "std/bytes.xeno",
        "std/math.xeno",
        "std/mem.xeno",
        "src/backends/x86_64/runtime.S",
    ] {
        fs::copy(path, work.join(path)).unwrap();
    }
    // Match a missing module's byte span but make accidental loading observable.
    for module in ["std/math.xeno", "std/mem.xeno"] {
        let path = work.join(module);
        let mut invalid = fs::read(&path).unwrap();
        invalid[0] = b'?';
        fs::write(path, invalid).unwrap();
    }
    let mut modified = include_str!("../../std/bytes.xeno").to_owned();
    modified.push_str(
        r#"
// stdlib fixture with UTF-8, quotes and escapes
pub fn answer()->i64 { return helper(old(3)); }
fn helper(n:i64)->i64 {
    if n>0 {return helper(n-1);}
    io::print("行\"\\\n");
    return 42;
}
fn old(x:i64)->i64 { return x; }
pub fn alias()->i64 { return User{n:42}.n; }
"#,
    );
    fs::write(work.join("std/bytes.xeno"), modified).unwrap();
    let mut cmd = Command::new(work.join(script));
    cmd.env("PYTHONIOENCODING", "ascii");
    if let Format::C = session.format {
        cmd.arg("--c");
    }
    let packed = cmd.output().unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let rebuilt = session.run("stage2", &packed.stdout);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    session.install(&rebuilt.stdout, "variant");

    let user = br#"// math::abs(7)
        fn helper()->i64{return 9;}
        fn main()->i64{
            let names="\"math::clamp\" + mem::align_down";
            assert mem::size_of(u16)==2;
            return bytes::answer();
        }"#;
    let compiled = session.run("variant", user);
    assert!(compiled.status.success(), "{compiled:?}");
    session.install(&compiled.stdout, "answer");
    let result = session.run("answer", b"");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, "行\"\\\n42\n".as_bytes());
    for (call, offset) in [
        ("math::abs(42)", 1),
        (
            "mem::align_up(21,2)",
            2 + include_bytes!("../../std/math.xeno").len(),
        ),
    ] {
        let user = format!("fn main()->i64{{return {call};}}");
        let failed = session.run("variant", user.as_bytes());
        assert_eq!(failed.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&failed.stdout)
                .contains(&format!("#error byte {} expected fn", user.len() + offset))
        );
    }
    let invalid = "fn main()->i64{return bytes::helper(1);}";
    let denied = session.run("variant", invalid.as_bytes());
    assert_eq!(denied.status.code(), Some(1));
    let pos = invalid.find("bytes").unwrap();
    assert!(
        String::from_utf8_lossy(&denied.stdout)
            .contains(&format!("#error byte {pos} private function"))
    );

    // A library cannot implicitly use declarations from its caller.
    let user = b"struct User{n:i64} fn main()->i64{return bytes::alias();}";
    let denied = session.run("variant", user);
    assert_eq!(denied.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&denied.stdout).contains("unknown local"));

    // Adding unrelated functions to an imported module must not change the output.
    for src in [
        include_str!("../../examples/verified/packed_frame.xeno"),
        include_str!("../../examples/verified/byte_order.xeno"),
    ] {
        let before = session.run("stage2", src.as_bytes());
        let after = session.run("variant", src.as_bytes());
        assert!(before.status.success() && after.status.success());
        assert_eq!(before.stdout.len(), after.stdout.len());
        assert!(before.stdout == after.stdout);
    }
}

fn diagnostics(session: &Session) {
    for (source, reason) in [
        (
            "fn main()->i64{return math::abs();}",
            "wrong argument count",
        ),
        (
            "fn main()->i64{return math::abs(false);}",
            "argument type mismatch",
        ),
        ("fn main()->i64{return mem::abs(1);}", "unknown function"),
        (
            "fn main()->i64{return abs(-1)+math::abs(-1);}",
            "unknown function",
        ),
        (
            "fn f()->i64{return 42;} fn main()->i64{return math::f();}",
            "unknown function",
        ),
        (
            "fn main(){let a=[u8(1)]; bytes::store_u16_le(&a,u16(0));return;}",
            "expected &mut [u8], found &[u8]",
        ),
        (
            "fn main(){let mut a=[u8(1)]; bytes::store_u16_le(&mut a,bytes::load_u16_le(&a));return;}",
            "conflicting borrow",
        ),
        (
            "fn main(){let mut a=[u8(1)]; bytes::store_u16_le(&mut a,u16(a[0]));return;}",
            "conflicting borrow",
        ),
        (
            "fn main(){let a=[u16(1)]; let x=bytes::load_u16_be(&a);return;}",
            "expected &[u8], found &[u16]",
        ),
        (
            "fn main() requires math::abs(0)==0; {return;}",
            "calls are not allowed",
        ),
        (
            "fn main() ensures mem::align_up(1,2)==2; {return;}",
            "calls are not allowed",
        ),
        (
            "fn main() decreases math::min(0,1); {return;}",
            "calls are not allowed",
        ),
        (
            "fn f(a:&mut [u8]) modifies a[0..i64(bytes::load_u16_be(&a))]; {return;} fn main(){return;}",
            "calls are not allowed",
        ),
        ("fn main()->i64{return math::", "expected }"),
        ("fn main()->i64{return math::;}", "expected identifier"),
    ] {
        session.reject_at_seed_offset(source, reason);
    }
    for body in [
        "let x=math::abs(-9223372036854775808);",
        "let x=math::clamp(0,2,1);",
        "let x=mem::align_down(0,3);",
        "let x=mem::align_up(9223372036854775807,2);",
        "let a=[u8(1)]; let x=bytes::load_u16_be(&a);",
        "let mut a=[u8(1);8];bytes::store_u64_le(&mut a[1..],u64(0));",
        "let mut v=vec::new(); vec::push(&mut v,256); vec::push(&mut v,0); let x=bytes::read_u16_be(&v,0);",
        "let a=[u8(1)]; let x=math::abs(i64(bytes::load_u32_le(&a)))+mem::align_up(3,2);",
    ] {
        // Preserve the offset of the library clause even with skipped modules and no final newline.
        let source = format!("// 数据\nfn main(){{ {body} return; }}//");
        session.trap(&source, "precondition failed");
    }
}

fn byte_operations(session: &Session) {
    let mut source = String::from(
        "fn main()->i64{
        let mut v=vec::new();
        let mut i=0;
        while i<10 {vec::push(&mut v,255);i=i+1;}
        let mut a=[u8(255);10];",
    );
    for (width, value) in [
        (16, 0x802a_u64),
        (32, 0x89ab_cd2a),
        (64, 0x8877_6655_4433_222a),
    ] {
        for order in ["be", "le"] {
            let word = format!("u{width}(0x{value:x})");
            source += &format!(
                "bytes::store_u{width}_{order}(&mut a[1..],{word});
                bytes::write_u{width}_{order}(&mut v,1,{word});
                assert bytes::load_u{width}_{order}(&a[1..])=={word};
                assert bytes::read_u{width}_{order}(&v,1)=={word};"
            );
            let mut bytes = value.to_le_bytes()[..width / 8].to_vec();
            if order == "be" {
                bytes.reverse();
            }
            for (i, b) in bytes.into_iter().enumerate() {
                let at = i + 1;
                source += &format!("assert a[{at}]==u8({b}) && vec::get(&v,{at})=={b};");
            }
        }
    }
    source += "assert a[0]==u8(255) && a[9]==u8(255);
        assert vec::get(&v,0)==255 && vec::get(&v,9)==255;
        return i64(a[1]);}";
    session.expect(&source, b"", b"42\n");
}

fn runtime_inputs(session: &Session) {
    let source = "fn sample()->i64 {let x=io::read();io::write(x);return x;}
        fn main()->i64 {
            let n=math::min(sample(),sample());
            let aligned=mem::align_down(n,io::read());
            let start=io::read();
            let stop=io::read();
            let mut buf=[u8(99);4];
            bytes::store_u16_be(&mut buf[start..stop],u16(aligned));
            return i64(bytes::load_u16_be(&buf[start..]));
        }";
    let compiled = session.compile_program(source);
    for alignment in [0, 1, 3, 8, 128] {
        for start in 0..=5 {
            for stop in 0..=5 {
                let input = [43, 41, alignment, start, stop];
                let result = session.compare(source, &compiled, &input);
                if alignment.is_power_of_two() && stop <= 4 && start + 2 <= stop {
                    assert!(result.status.success(), "{input:?}");
                    assert_eq!(
                        result.stdout,
                        format!("+){}\n", 41 & !(alignment - 1)).as_bytes()
                    );
                } else {
                    assert!(!result.status.success(), "{input:?}");
                    assert_eq!(result.stdout, b"+)");
                }
            }
        }
    }
}
