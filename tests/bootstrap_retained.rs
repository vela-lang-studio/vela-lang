#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};
use tempfile::TempDir;

#[path = "support/child.rs"]
mod child;

fn checked(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn run(dir: &Path, exe: &Path, args: &[&str]) -> Output {
    let scratch = exe.parent().unwrap();
    child::output(
        Command::new(exe)
            .current_dir(dir)
            .args(args)
            .env_clear()
            .env("PATH", "/nonexistent")
            .env("LEAN_NUM_THREADS", "1")
            .env("TMPDIR", scratch)
            .env("XENO_CACHE_DIR", scratch.join("cache")),
    )
}

fn toolchain() -> Vec<u8> {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = dir.join("driver");
    let source = checked(child::output(
        Command::new("scripts/bootstrap-native-source.py").arg("--driver"),
    ));
    fs::write(dir.join("driver.xeno"), source).unwrap();
    checked(child::output(
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(dir)
            .args(["build", "driver.xeno", "-o", "driver"]),
    ));
    let project = dir.join("tools");
    checked(run(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &driver,
        &["bootstrap", "-o", project.to_str().unwrap()],
    ));
    checked(run(
        dir,
        &driver,
        &["build", "tools", "--locked", "--offline", "-o", "xeno"],
    ));
    fs::read(dir.join("xeno")).unwrap()
}

struct Session(TempDir);

impl Session {
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn new(source: &str) -> Self {
        static XENO: OnceLock<Vec<u8>> = OnceLock::new();
        let s = Self(tempfile::tempdir().unwrap());
        fs::write(s.path("xeno"), XENO.get_or_init(toolchain)).unwrap();
        fs::set_permissions(s.path("xeno"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(s.path("client.xeno"), source).unwrap();
        s.ok(&[
            "build",
            "client.xeno",
            "--allow-ffi",
            "--emit",
            "obj",
            "-o",
            "client.o",
        ]);
        s
    }

    fn ok(&self, args: &[&str]) -> Vec<u8> {
        checked(run(self.0.path(), &self.path("xeno"), args))
    }

    fn link(&self, output: &str, inputs: &[&str]) {
        let mut args = vec!["link", "--emit", "exe", "-o", output];
        args.extend_from_slice(inputs);
        self.ok(&args);
    }

    fn execute(&self, name: &str) -> Vec<u8> {
        checked(run(self.0.path(), &self.path(name), &[]))
    }

    fn compile_c(&self, name: &str, source: &str) {
        let input = format!("{name}.c");
        let object = format!("{name}.o");
        fs::write(self.path(&input), source).unwrap();
        checked(child::output(
            Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
                .current_dir(self.0.path())
                .args([
                    "-std=c11",
                    "-O2",
                    "-ffreestanding",
                    "-fno-stack-protector",
                    "-fno-asynchronous-unwind-tables",
                    "-c",
                    &input,
                    "-o",
                    &object,
                ]),
        ));
    }

    fn issue(&self) {
        static OBJECT: OnceLock<Vec<u8>> = OnceLock::new();
        for name in ["successor.xeno", "successor.lean"] {
            fs::copy(Path::new("proof/examples").join(name), self.path(name)).unwrap();
        }
        let bytes = OBJECT.get_or_init(|| {
            self.ok(&[
                "build",
                "successor.xeno",
                "--proof",
                "successor.lean",
                "--lean",
                lean().to_str().unwrap(),
                "--emit",
                "certified-obj",
                "-o",
                "issued.o",
            ]);
            fs::read(self.path("issued.o")).unwrap()
        });
        fs::write(self.path("successor.o"), bytes).unwrap();
    }

    fn verify(&self, image: &str) -> Output {
        run(
            self.0.path(),
            &self.path("xeno"),
            &[
                "verify",
                "successor.xeno",
                "--object",
                "successor.o",
                "--linked",
                image,
                "--proof",
                "successor.lean",
                "--lean",
                lean().to_str().unwrap(),
            ],
        )
    }

    fn confirm(&self, name: &str) {
        let object = fs::read(self.path("successor.o")).unwrap();
        let image = fs::read(self.path(name)).unwrap();
        assert_eq!(xeno::check_linked_function(&object, &image).unwrap(), 121);
        let digest = Sha256::digest(&image);
        let report = checked(self.verify(name));
        let summary =
            format!("matched 121 linked function bytes\nlinked image sha256 {digest:x}\n");
        assert!(report.ends_with(summary.as_bytes()), "{report:?}");
    }

    fn reject(&self, command: &[&str], reason: &str) {
        let mut args = command.to_vec();
        args.extend(["-o", "bad"]);
        let out = run(self.0.path(), &self.path("xeno"), &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(reason),
            "{args:?}: {out:?}"
        );
        assert!(!self.path("bad").exists(), "{args:?}");
    }

    fn reject_snapshot(&self, image: &[u8], reason: &str) {
        let object = fs::read(self.path("successor.o")).unwrap();
        assert!(xeno::check_linked_function(&object, image).is_err());
        fs::write(self.path("changed"), image).unwrap();
        let rejected = self.verify("changed");
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert_eq!(
            String::from_utf8_lossy(&rejected.stdout),
            format!("#error link {reason}\n")
        );
    }
}

#[test]
fn retention_changes_only_section_metadata_and_the_unloaded_tail() {
    let s = Session::new("fn main() -> i64 { return 42; }");
    s.ok(&["build", "client.xeno", "-o", "built"]);
    s.link("plain", &["client.o"]);
    let plain = fs::read(s.path("plain")).unwrap();
    assert_eq!(plain, fs::read(s.path("built")).unwrap());
    assert_eq!(s.execute("plain"), b"42\n");
    s.link("kept", &["--keep-symbols", "client.o"]);
    assert_eq!(s.execute("kept"), b"42\n");
    let kept = fs::read(s.path("kept")).unwrap();
    assert_eq!(&plain[..40], &kept[..40]);
    assert_eq!(&plain[48..58], &kept[48..58]);
    assert_eq!(&plain[64..], &kept[64..plain.len()]);
    assert!(kept.len() > plain.len());
    assert_eq!(&plain[58..64], &[0; 6]);
    assert_eq!(&kept[58..64], &[64, 0, 5, 0, 4, 0]);
    let collision = run(
        s.0.path(),
        &s.path("xeno"),
        &[
            "link",
            "--emit",
            "exe",
            "--keep-symbols",
            "client.o",
            "-o",
            "plain",
        ],
    );
    assert_eq!(collision.status.code(), Some(1));
    assert_eq!(collision.stdout, b"#error project cannot create output\n");
    assert_eq!(fs::read(s.path("plain")).unwrap(), plain);
}

const CLIENT: &str = r#"
extern "C" fn successor(x: i64) -> i64;
fn main() -> i64 { return successor(41); }
"#;

fn lean() -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("lean"))
        .find(|path| path.is_file())
        .expect("missing Lean")
}

#[test]
fn rechecks_a_certified_function_in_a_native_xeno_client() {
    let s = Session::new(CLIENT);
    s.issue();
    s.link("plain", &["client.o", "successor.o"]);
    assert_eq!(s.execute("plain"), b"42\n");
    let rejected = s.verify("plain");
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        rejected.stdout,
        b"#error link expected a linked ELF section table\n"
    );

    s.ok(&[
        "link",
        "--keep-symbols",
        "--emit",
        "exe",
        "-o",
        "kept",
        "--",
        "client.o",
        "successor.o",
    ]);
    assert_eq!(s.execute("kept"), b"42\n");
    s.confirm("kept");
}

#[test]
fn keeps_the_option_local_to_static_applications() {
    let s = Session::new("fn main() -> i64 { return 42; }");
    let help = String::from_utf8(s.ok(&["--help"])).unwrap();
    assert!(help.contains("xeno link --emit exe --keep-symbols"));
    for mode in ["static", "shared"] {
        s.reject(
            &["link", "--emit", mode, "client.o", "--keep-symbols"],
            "--keep-symbols requires --emit exe",
        );
    }
    s.reject(
        &[
            "link",
            "--keep-symbols",
            "--emit",
            "exe",
            "--keep-symbols",
            "client.o",
        ],
        "duplicate --keep-symbols",
    );
    s.reject(
        &["build", "client.xeno", "--keep-symbols"],
        "unsupported option",
    );
    fs::rename(s.path("client.o"), s.path("--keep-symbols.o")).unwrap();
    s.link("plain", &["--", "--keep-symbols.o"]);
    assert_eq!(&fs::read(s.path("plain")).unwrap()[58..64], &[0; 6]);
}

#[test]
fn retained_symbols_follow_archive_selection_and_keep_bss_out_of_the_file_mapping() {
    let s = Session::new(CLIENT);
    s.issue();
    s.compile_c(
        "count",
        r#"
#include <stdint.h>
extern int64_t successor(int64_t);
volatile int64_t retained_count[1024];
int main(void) {
    if (retained_count[0] || retained_count[1023]) return 1;
    retained_count[1023] = successor(41);
    return retained_count[1023] != 42;
}
"#,
    );
    // The unused member also defines main, so extracting it would fail.
    s.ok(&[
        "link",
        "--emit",
        "static",
        "client.o",
        "successor.o",
        "-o",
        "math.a",
    ]);
    s.link("archived", &["count.o", "math.a", "--keep-symbols"]);
    s.link("direct", &["count.o", "successor.o", "--keep-symbols"]);
    let mut archive = fs::read(s.path("archived")).unwrap();
    assert_eq!(archive, fs::read(s.path("direct")).unwrap());
    assert!(s.execute("archived").is_empty());
    s.confirm("archived");
    let list = checked(child::output(
        Command::new("nm")
            .args(["--format=posix", "-S", "--defined-only"])
            .arg(s.path("archived")),
    ));
    let symbols = String::from_utf8(list).unwrap();
    let load = 64 + 56;
    let base = word(&archive, load + 16);
    assert_eq!(word(&archive, load + 32), 0);
    assert_eq!(word(&archive, load + 40), 8192);
    assert!(
        symbols.contains(&format!("retained_count B {base:x} 2000")),
        "{symbols}"
    );
    assert!(symbols.contains("successor T "), "{symbols}");
    archive[load + 40] ^= 1;
    s.reject_snapshot(&archive, "invalid retained ELF layout");
}

fn word(data: &[u8], at: usize) -> usize {
    usize::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

#[test]
fn accepts_only_the_static_layout_with_an_unambiguous_function_mapping() {
    let s = Session::new(CLIENT);
    s.issue();
    s.link("app", &["--keep-symbols", "client.o", "successor.o"]);
    let image = fs::read(s.path("app")).unwrap();
    let sections = word(&image, 40);
    let strings = word(&image, sections + 4 * 64 + 24);
    let stack = 64 + 56;
    let reason = "invalid retained ELF layout";
    for at in [
        24,
        48,
        62,
        64 + 4,
        stack,
        stack + 4,
        strings + 1,
        sections + 64 + 8,
    ] {
        let mut changed = image.clone();
        changed[at] ^= 1;
        s.reject_snapshot(&changed, reason);
    }

    let mut other_abi = image.clone();
    other_abi[7] = 3;
    s.reject_snapshot(&other_abi, reason);

    let mut alias = image.clone();
    alias.copy_within(64..64 + 56, stack);
    s.reject_snapshot(&alias, reason);

    let mut longer = image.clone();
    longer.push(0);
    s.reject_snapshot(&longer, reason);

    let object = fs::read(s.path("successor.o")).unwrap();
    let start = image
        .windows(121)
        .position(|window| window == &object[64..64 + 121])
        .unwrap();
    let mut changed = image;
    changed[start + 120] ^= 1;
    s.reject_snapshot(&changed, "linked function bytes differ 'successor'");
}

#[test]
fn a_dynamic_link_cannot_use_the_static_layout() {
    let s = Session::new(CLIENT);
    s.issue();
    s.ok(&["link", "--emit", "shared", "successor.o", "-o", "libinc.so"]);
    s.reject(
        &[
            "link",
            "--emit",
            "exe",
            "--keep-symbols",
            "client.o",
            "libinc.so",
        ],
        "--keep-symbols requires a static executable",
    );
    s.link("dynamic", &["client.o", "libinc.so"]);
    assert_eq!(s.execute("dynamic"), b"42\n");
    let mut image = fs::read(s.path("dynamic")).unwrap();
    let table = word(&image, 40) + 2 * 64;
    assert_eq!(image[table + 4], 11);
    image[table + 4] = 2;
    s.reject_snapshot(&image, "invalid retained ELF layout");
}

#[test]
fn the_retained_definition_follows_strong_over_weak_resolution() {
    let s = Session::new(CLIENT);
    s.issue();
    s.compile_c(
        "weak",
        r#"
#include <stdint.h>
__attribute__((weak)) int64_t successor(int64_t x) { return x - 1; }
"#,
    );
    s.link("weak", &["--keep-symbols", "client.o", "weak.o"]);
    assert_eq!(s.execute("weak"), b"40\n");
    s.reject_snapshot(
        &fs::read(s.path("weak")).unwrap(),
        "expected a defined strong ELF function",
    );

    s.link(
        "strong",
        &["--keep-symbols", "client.o", "weak.o", "successor.o"],
    );
    assert_eq!(s.execute("strong"), b"42\n");
    s.confirm("strong");
}
