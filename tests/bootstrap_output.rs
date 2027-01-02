#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
    sync::OnceLock,
};

fn ok(result: Output) -> Vec<u8> {
    assert!(result.status.success(), "{result:?}");
    result.stdout
}

// Exercise the packaged driver's source selection and public output API
// independently of which formats are exposed by its command parser.
fn probe() -> Command {
    use std::os::{fd::AsRawFd, unix::fs::PermissionsExt};
    static IMAGE: OnceLock<fs::File> = OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        let packed = ok(Command::new("scripts/bootstrap-native-source.py")
            .arg("--driver")
            .output()
            .unwrap());
        let source = String::from_utf8(packed).unwrap();
        let native = include_str!("../bootstrap/cli/native.xeno");
        let (functions, _) = native.split_once("fn main()").unwrap();
        let probe = include_str!("bootstrap_output/probe.xeno");
        assert!(source.contains(native));
        let source = source.replace(native, &format!("{functions}{probe}"));
        let bytes = xeno::compile(&source)
            .unwrap_or_else(|e| panic!("{}", e.render("probe.xeno", &source)))
            .emit_elf()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("probe");
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::File::open(path).unwrap()
    });
    Command::new(format!("/proc/self/fd/{}", image.as_raw_fd()))
}

fn run(dir: &Path, args: &[&str]) -> Output {
    probe()
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/nonexistent")
        .arg("check")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn single_files_use_the_last_stem_in_the_working_directory() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    fs::create_dir(dir.join("nested")).unwrap();
    for (file, expected) in [
        ("nested/程序.part.xeno", "./.xeno/程序.part"),
        ("nested/-flag.xeno", "./.xeno/-flag"),
        ("nested/.dotfile", "./.xeno/.dotfile"),
        ("nested/plain", "./.xeno/plain"),
        ("nested/trailing.", "./.xeno/trailing"),
    ] {
        fs::write(dir.join(file), "fn main() { return; }").unwrap();
        assert_eq!(ok(run(dir, &[file, "0"])), expected.as_bytes());
    }
    assert!(!dir.join(".xeno").exists());
}

#[test]
fn formats_match_the_seed_target_names() {
    use xeno::ArtifactFormat::{C, Header, Native, Wasm};
    use xeno::NativeTarget::{Executable, Freestanding, Object, Shared, Static};
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    fs::write(dir.join("unit.xeno"), "fn main() { return; }").unwrap();
    for (id, format) in [
        ("0", Native(Executable)),
        ("1", Native(Object)),
        ("2", Header { library: false }),
        ("3", Native(Static)),
        ("4", Native(Shared)),
        ("5", Wasm),
        ("6", Native(Object)),
        ("7", C),
        ("8", Native(Freestanding)),
        ("9", Native(Executable)),
    ] {
        let expected = Path::new("./.xeno").join(format.file_name("unit".as_ref()));
        assert_eq!(
            ok(run(dir, &["unit.xeno", id])),
            expected.as_os_str().as_encoded_bytes()
        );
    }
    let result = run(dir, &["unit.xeno", ":"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("unknown output format"),
        "{result:?}"
    );
}

#[test]
fn project_names_and_header_suffixes_follow_the_selected_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    for (folder, package) in [("other", "helper"), ("with space", "stdint")] {
        let root = dir.join(folder);
        fs::create_dir_all(root.join("src")).unwrap();
        let deps = if folder == "other" {
            ""
        } else {
            "[dependencies]\nhelper = { path = '../other' }\n"
        };
        fs::write(
            root.join("Xeno.toml"),
            format!("[package]\nname = '{package}'\nversion = '1.0.0'\n{deps}"),
        )
        .unwrap();
        fs::write(
            root.join("src/lib.xeno"),
            "pub fn answer() -> i64 { return 42; }",
        )
        .unwrap();
    }
    assert_eq!(
        ok(run(dir, &["with space", "2"])),
        b"with space/.xeno/stdint.xeno.h"
    );
    assert_eq!(
        ok(run(dir, &["with space/Xeno.toml", "4"])),
        b"with space/.xeno/libstdint.so"
    );
    fs::write(
        dir.join("with space/src/main.xeno"),
        "fn main() { return; }",
    )
    .unwrap();
    assert_eq!(
        ok(run(dir, &["with space/", "2"])),
        b"with space/.xeno/stdint.h"
    );
    assert_eq!(
        ok(run(dir, &["with space", "2", "--lib"])),
        b"with space/.xeno/stdint.xeno.h"
    );
    assert_eq!(
        ok(run(&dir.join("with space"), &["Xeno.toml", "1"])),
        b"./.xeno/stdint.o"
    );
    assert!(!dir.join("with space/.xeno").exists());
}

fn refused(result: Output, expected: &str) {
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains(expected),
        "{result:?}"
    );
}

#[test]
fn explicit_names_are_preserved_and_sensitive_destinations_rejected() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    fs::write(dir.join("code.xeno"), "fn main() { return; }").unwrap();
    let file = "nested/explicit name";
    assert_eq!(
        ok(run(dir, &["code.xeno", "4", "-o", file])),
        file.as_bytes()
    );
    for name in [
        "Xeno.toml",
        "Xeno.lock",
        "Vela.toml",
        "Vela.lock",
        ".xeno",
        "src.xeno",
        "alias.vela",
        "term.lean",
        ".",
        "..",
        "trailing/",
    ] {
        refused(
            run(dir, &["code.xeno", "1", "-o", name]),
            "protected output path",
        );
    }
    for name in [
        "Xeno.toml.xeno",
        "Vela.lock.xeno",
        "..xeno",
        "...xeno",
        "evidence.lean.xeno",
        ".xeno",
    ] {
        fs::write(dir.join(name), "fn main() { return; }").unwrap();
        refused(run(dir, &[name, "0"]), "protected output path");
    }
    let invalid = std::ffi::OsStr::from_bytes(b"invalid\xff");
    let result = probe()
        .current_dir(dir)
        .arg("check")
        .arg(invalid)
        .arg("0")
        .output()
        .unwrap();
    refused(result, "UTF-8 argument");
}

#[test]
fn normalized_input_aliases_cannot_become_default_outputs() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    fs::create_dir_all(dir.join(".xeno/sub")).unwrap();
    let existing = dir.join(".xeno/answer");
    fs::write(&existing, "fn main() { return; }").unwrap();
    fs::write(dir.join("answer.xeno"), "fn main() { return; }").unwrap();
    let collision = "output would replace an input";
    refused(run(dir, &[".xeno/sub/../answer", "0"]), collision);
    refused(
        run(
            dir,
            &["answer.xeno", "0", "--link", existing.to_str().unwrap()],
        ),
        collision,
    );
    refused(
        run(
            dir,
            &["answer.xeno", "6", "--proof", "./.xeno//sub/../answer.o"],
        ),
        collision,
    );
    assert_eq!(
        ok(run(dir, &["answer.xeno", "0", "--link", "./answer"])),
        b"./.xeno/answer"
    );
}

#[test]
fn default_publication_replaces_whole_images_but_explicit_outputs_stay_exclusive() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let source = dir.join("unit.xeno");
    let image = dir.join(".xeno/unit");
    let exe = ["unit.xeno", "0", "--publish"];
    let named = ["unit.xeno", "0", "--publish", "explicit"];
    fs::write(&source, "fn main() -> i64 { return 31; }").unwrap();
    ok(run(dir, &exe));
    assert_eq!(ok(Command::new(&image).output().unwrap()), b"31\n");
    ok(run(dir, &named));
    let first = fs::File::open(&image).unwrap();
    let old = fs::read(&image).unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&source, "fn main() -> i64 { return 42; }").unwrap();
    ok(run(dir, &exe));
    assert_eq!(ok(Command::new(&image).output().unwrap()), b"42\n");
    assert_ne!(
        first.metadata().unwrap().ino(),
        fs::metadata(&image).unwrap().ino()
    );
    let mut previous = Vec::new();
    std::io::Read::read_to_end(&mut &first, &mut previous).unwrap();
    assert_eq!(previous, old);
    refused(run(dir, &named), "cannot create output");
    assert_eq!(fs::read(dir.join("explicit")).unwrap(), old);
    let obj = dir.join(".xeno/unit.o");
    fs::copy(&image, &obj).unwrap();
    ok(run(dir, &["unit.xeno", "1", "--publish"]));
    assert_eq!(fs::metadata(&obj).unwrap().mode() & 0o777, 0o600);
    assert!(fs::read(obj).unwrap().starts_with(b"\x7fELF"));
    assert_eq!(fs::read_dir(dir.join(".xeno")).unwrap().count(), 2);
}

#[test]
fn a_rejected_build_cannot_touch_an_alias_or_leave_a_partial_output() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    fs::write(dir.join("unit.xeno"), "fn main() { return; }").unwrap();
    let sensitive = dir.join("keep");
    fs::write(&sensitive, b"original").unwrap();
    let out = dir.join(".xeno");
    let image = out.join("unit");
    let exe = ["unit.xeno", "0", "--publish"];
    symlink(dir, &out).unwrap();
    refused(run(dir, &exe), "cannot lock ");
    assert!(!dir.join("unit").exists());
    refused(
        run(dir, &["unit.xeno", "0", "--publish", ".xeno/explicit"]),
        "cannot create output",
    );
    assert!(!dir.join("explicit").exists());
    fs::remove_file(&out).unwrap();
    fs::create_dir(&out).unwrap();
    symlink(&sensitive, &image).unwrap();
    refused(run(dir, &exe), "cannot publish output");
    assert!(image.is_symlink());
    fs::remove_file(&image).unwrap();
    fs::hard_link(&sensitive, &image).unwrap();
    refused(run(dir, &exe), "cannot publish output");
    assert_eq!(fs::read(&sensitive).unwrap(), b"original");
    assert_eq!(fs::read(&image).unwrap(), b"original");
    fs::remove_file(&image).unwrap();
    fs::write(&image, b"read only").unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o444)).unwrap();
    refused(run(dir, &exe), "cannot publish output");
    assert_eq!(fs::read(&image).unwrap(), b"read only");
    let long = "x".repeat(255);
    fs::write(dir.join(&long), "fn main() { return; }").unwrap();
    refused(
        run(dir, &[&long, "1", "--publish"]),
        &format!("cannot publish output ./.xeno/{long}.o"),
    );
    assert_eq!(fs::read_dir(out).unwrap().count(), 1);
}

#[test]
fn concurrent_rebuilds_publish_a_complete_image_without_truncating_the_previous_one() {
    use std::process::Stdio;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let product = dir.join(".xeno/answer");
    fs::write(dir.join("bad.xeno"), "fn main() { return").unwrap();
    refused(run(dir, &["bad.xeno", "0", "--publish"]), "#error byte ");
    assert!(!dir.join(".xeno").exists());
    let mut builds = Vec::new();
    let mut expected = Vec::new();
    for name in ["31", "42"] {
        let file = format!("{name}/answer.xeno");
        fs::create_dir(dir.join(name)).unwrap();
        fs::write(
            dir.join(&file),
            format!("fn main()->i64 {{ return {name}; }}"),
        )
        .unwrap();
        ok(run(
            dir,
            &[&file, "0", "--publish", &format!("expected-{name}")],
        ));
        expected.push(fs::read(dir.join(format!("expected-{name}"))).unwrap());
        builds.push(file);
    }
    let start = |file: &str| {
        probe()
            .current_dir(dir)
            .env_clear()
            .args(["check", file, "0", "--publish"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    for _ in 0..3 {
        let peers = [start(&builds[0]), start(&builds[1])];
        for child in peers {
            ok(child.wait_with_output().unwrap());
        }
        assert!(expected.contains(&fs::read(&product).unwrap()));
        assert_eq!(fs::read_dir(dir.join(".xeno")).unwrap().count(), 1);
    }
}
