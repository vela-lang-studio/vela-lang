#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};

fn ok(result: Output) -> Vec<u8> {
    assert!(result.status.success(), "{result:?}");
    result.stdout
}

// Exercise the packaged driver's source selection and public output API
// independently of which formats are exposed by its command parser.
fn probe() -> &'static Path {
    static PROBE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    &PROBE
        .get_or_init(|| {
            let d = tempfile::tempdir().unwrap();
            let packed = ok(Command::new("scripts/bootstrap-native-source.py")
                .arg("--driver")
                .output()
                .unwrap());
            let source = String::from_utf8(packed).unwrap();
            let entry = r#"fn main() {
            let mut links = vec::new();
            let mut options = driver_options_for(&mut links, 2);
            let format = env::arg(2);
            options.emit = i64(vec::get(&format, 0)) - 48;
            let mut publish = false;
            if env::count() > 3 {
                let flag = driver_arg(3);
                if driver_is(&flag, "--lib") { options.library = 1; }
                if driver_is(&flag, "-o") { options.output = 4; }
                if driver_is(&flag, "--link") { vec::push(&mut links, 4); }
                if driver_is(&flag, "--proof") { options.evidence.proof = 4; }
                publish = driver_is(&flag, "--publish");
                if publish && env::count() > 4 { options.output = 4; }
            }
            let mut entry = vec::new();
            let mut name = vec::new();
            let input = driver_build_source(options, &mut entry, &mut name);
            let path = driver_build_path(&name, options, &entry, &links);
            if publish {
                let mut data = vec::new(u8);
                if artifact_executable(options.emit) {
                    let image = compile_image(input);
                    data = host_bytes(&image, image_start(&image));
                } else {
                    data = native_object(input, false, false, false);
                }
                driver_publish_build(&path, &data, options);
            }
            let mut i = 0;
            while i < vec::len(&path) {
                io::write(i64(vec::get(&path, i)));
                i = i + 1;
            }
            return;
        }"#;
            let source = source.replace("fn main() {\n    driver_main();\n    return;\n}", entry);
            fs::write(d.path().join("probe.xeno"), source).unwrap();
            ok(Command::new(env!("CARGO_BIN_EXE_xeno"))
                .current_dir(d.path())
                .args(["build", "probe.xeno", "-o", "probe"])
                .output()
                .unwrap());
            let path = d.path().join("probe");
            (d, path)
        })
        .1
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(probe())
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
    let result = Command::new(probe())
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
