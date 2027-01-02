use super::{Format, Session};
use std::{fs, process::Command};

pub(super) fn check(session: &Session) {
    recompile_library(session);
    for source in [
        include_str!("../../examples/verified/alignment.vela"),
        include_str!("../../examples/verified/byte_order.vela"),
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

fn recompile_library(session: &Session) {
    let work = session.work.path();
    for dir in ["bootstrap", "scripts", "std", "src/fast"] {
        fs::create_dir_all(work.join(dir)).unwrap();
    }
    let script = "scripts/bootstrap-native-source.py";
    for path in [
        script,
        "bootstrap/velac.vela",
        "bootstrap/x86_64.vela",
        "std/bytes.vela",
        "std/math.vela",
        "std/mem.vela",
        "src/fast/runtime.S",
    ] {
        fs::copy(path, work.join(path)).unwrap();
    }
    let mut modified = include_str!("../../std/bytes.vela").to_owned();
    modified.push_str(
        r#"
// stdlib fixture with UTF-8, quotes and escapes
pub fn answer()->i64 { return helper(); }
fn helper()->i64 { io::print("行\"\\\n"); return 42; }
"#,
    );
    fs::write(work.join("std/bytes.vela"), modified).unwrap();
    let mut cmd = Command::new(work.join(script));
    if let Format::C = session.format {
        cmd.arg("--c");
    }
    let packed = cmd.output().unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let rebuilt = session.run("stage2", &packed.stdout);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    session.install(&rebuilt.stdout, "variant");

    let user = b"fn helper()->i64{return 9;} fn main()->i64{return bytes::answer();}";
    let compiled = session.run("variant", user);
    assert!(compiled.status.success(), "{compiled:?}");
    session.install(&compiled.stdout, "answer");
    let result = session.run("answer", b"");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, "行\"\\\n42\n".as_bytes());
    let invalid = "fn main()->i64{return bytes::helper();}";
    let denied = session.run("variant", invalid.as_bytes());
    assert_eq!(denied.status.code(), Some(1));
    let pos = invalid.find("bytes").unwrap();
    assert!(
        String::from_utf8_lossy(&denied.stdout)
            .contains(&format!("#error byte {pos} private function"))
    );

    // Adding unrelated functions to an imported module must not change the output.
    let src = include_bytes!("../../examples/verified/packed_frame.vela");
    let before = session.run("stage2", src);
    let after = session.run("variant", src);
    assert!(before.status.success() && after.status.success());
    assert_eq!(before.stdout.len(), after.stdout.len());
    assert!(before.stdout == after.stdout);
}
