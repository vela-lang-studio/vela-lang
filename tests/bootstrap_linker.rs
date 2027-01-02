#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "bootstrap_linker/abi.rs"]
mod abi;
#[path = "bootstrap_linker/archive.rs"]
mod archive;
#[path = "bootstrap_linker/programs.rs"]
mod programs;
#[path = "bootstrap_linker/shared.rs"]
mod shared;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn ok(cmd: &mut Command) -> Vec<u8> {
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{cmd:?}: {result:?}");
    result.stdout
}

fn cc() -> Command {
    Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
}

const ENTRY: &str = r#"
fn main() {
    let mut files=vec::new(u8);
    let mut i=0;
    while i<env::count() {
        let path=env::arg(i);
        let mut data=vec::new(u8);
        assert fs::read(&path,&mut data);
        link_add(&mut files,&path,&data);
        i=i+1;
    }
    let output=link_archive(&files);
    let mut j=0;
    while j<vec::len(&output) {
        io::write(i64(vec::get(&output,j)));
        j=j+1;
    }
    return;
}"#;

const IMAGE_ENTRY: &str = r#"
fn main() {
    let mode=env::arg(0);
    let output=env::arg(1);
    let mut files=vec::new(u8);
    let mut i=2;
    while i<env::count() {
        let path=env::arg(i);
        let mut data=vec::new(u8);
        assert fs::read(&path,&mut data);
        link_add(&mut files,&path,&data);
        i=i+1;
    }
    if vec::get(&mode,0)==u8(98) {
        let built=link_build(&files,&output,true);
        assert fs::create(&output,&built,true);
        return;
    }
    let image=link_image(&files,&output,vec::get(&mode,0)==u8(115));
    assert fs::create(&output,&image,true);
    return;
}"#;

struct Session(TempDir);

impl Session {
    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }

    fn bootstrap() -> Self {
        let s = Self(tempfile::tempdir().unwrap());
        let source = ok(&mut Command::new("scripts/bootstrap-native-source.py"));
        fs::write(s.path("compiler.xeno"), source).unwrap();
        ok(Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(s.0.path())
            .args(["build", "compiler.xeno", "-o", "stage1"]));
        let mut program = String::new();
        for file in fs::read_to_string("bootstrap/linker/sources")
            .unwrap()
            .lines()
        {
            program.push_str(&fs::read_to_string(format!("bootstrap/linker/{file}")).unwrap());
            program.push('\n');
        }
        program.push_str(ENTRY);
        fs::write(s.path("link.xeno"), program).unwrap();
        s.install("link");
        s
    }

    fn install(&self, name: &str) {
        let source = fs::File::open(self.path(&format!("{name}.xeno"))).unwrap();
        let exe = ok(Command::new(self.path("stage1"))
            .env("PATH", "/nonexistent")
            .stdin(Stdio::from(source)));
        fs::write(self.path(name), exe).unwrap();
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn install_entry(&self, name: &str, entry: &str) {
        let source = fs::read_to_string(self.path("link.xeno")).unwrap();
        fs::write(
            self.path(&format!("{name}.xeno")),
            source.replace(ENTRY, entry),
        )
        .unwrap();
        self.install(name);
    }

    fn xeno_object(&self, file: &str, source: &str) {
        if !self.path("driver").exists() {
            let driver = ok(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
            fs::write(self.path("driver.xeno"), driver).unwrap();
            self.install("driver");
        }
        fs::write(self.path("unit.xeno"), source).unwrap();
        ok(Command::new(self.path("driver"))
            .current_dir(self.0.path())
            .env("PATH", "/nonexistent")
            .args([
                "build",
                "unit.xeno",
                "--emit",
                "obj",
                "--allow-ffi",
                "-o",
                file,
            ]));
    }

    fn run(&self, names: &[&str]) -> Output {
        Command::new(self.path("link"))
            .current_dir(self.0.path())
            .env("PATH", "/nonexistent")
            .args(names)
            .output()
            .unwrap()
    }

    fn reject(&self, names: &[&str], reason: &str) {
        let failed = self.run(names);
        assert_eq!(failed.status.code(), Some(1), "{names:?}");
        let diagnostic = String::from_utf8_lossy(&failed.stdout);
        assert!(
            diagnostic.starts_with("#error link ") && diagnostic.contains(reason),
            "{diagnostic}"
        );
    }

    fn link_image(&self, kind: &str, output: &str, inputs: &[&str]) -> Output {
        if !self.path("image").exists() {
            self.install_entry("image", IMAGE_ENTRY);
        }
        Command::new(self.path("image"))
            .current_dir(self.0.path())
            .env_clear()
            .env("PATH", "/nonexistent")
            .args([kind, output])
            .args(inputs)
            .output()
            .unwrap()
    }

    fn reject_image(&self, kind: &str, inputs: &[&str], reason: &str) {
        let failed = self.link_image(kind, "rejected", inputs);
        assert_eq!(failed.status.code(), Some(1), "{inputs:?} {failed:?}");
        let message = String::from_utf8_lossy(&failed.stdout);
        assert!(
            message.starts_with("#error link ") && message.contains(reason),
            "{inputs:?} {message}"
        );
        assert!(!self.path("rejected").exists());
    }

    fn c_object(&self, file: &str, source: &str) {
        fs::write(self.path("unit.c"), source).unwrap();
        ok(cc()
            .current_dir(self.0.path())
            .args(["-fPIC", "-c", "unit.c", "-o", file]));
    }
}
