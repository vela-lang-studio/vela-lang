#[path = "../support/child.rs"]
mod child;
use std::fs;

pub fn generations(loader: &str, cases: &[(&[u8], i32, &[u8])]) {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let run = |name: &str, bytes: &[u8]| {
        let input = dir.join("stdin");
        fs::write(&input, bytes).unwrap();
        child::output(
            Command::new(dir.join(name))
                .env("PATH", "/nonexistent")
                .stdin(Stdio::from(fs::File::open(input).unwrap())),
        )
    };
    for c in [false, true] {
        let mut pack = Command::new("scripts/bootstrap-native-source.py");
        if c {
            pack.arg("--c");
        }
        let packed = pack.output().unwrap();
        assert!(packed.status.success(), "{packed:?}");
        let source = String::from_utf8(packed.stdout).unwrap();
        let program =
            xeno::compile(&source).unwrap_or_else(|e| panic!("{}", e.render("compiler", &source)));
        let stage1 = dir.join("stage1");
        fs::write(&stage1, program.emit_elf().unwrap()).unwrap();
        fs::set_permissions(&stage1, fs::Permissions::from_mode(0o700)).unwrap();
        let compile = |compiler: &str, source: &str, target: &str| {
            let generated = run(compiler, source.as_bytes());
            assert!(generated.status.success(), "{generated:?}");
            let binary = dir.join(target);
            if c {
                let file = dir.join("generated.c");
                fs::write(&file, generated.stdout).unwrap();
                let out = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
                    .args(["-std=c11", "-Isrc/backends/c"])
                    .arg(file)
                    .arg("-o")
                    .arg(&binary)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{out:?}");
            } else {
                assert!(generated.stdout.starts_with(b"\x7fELF"));
                fs::write(&binary, generated.stdout).unwrap();
                fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
            }
        };
        compile("stage1", &source, "stage2");
        compile("stage2", loader, "loader");
        for &(input, status, expected) in cases {
            let actual = run("loader", input);
            assert_eq!(actual.status.code(), Some(status), "{actual:?}");
            assert_eq!(actual.stdout, expected);
        }
    }
}
