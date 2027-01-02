use std::fs;
use vela::project::{self, LockMode};

// Supply file reads to an ordinary Vela program and check the requested paths.
const HOST: &str = r#"
fn fixture_bytes() -> Vec<i64> {
    let mut data = vec::new();
    let mut left = io::read() + io::read() * 256;
    assert left >= 0;
    while left > 0 {
        let b = io::read();
        assert b >= 0;
        vec::push(&mut data, b);
        left = left - 1;
    }
    return data;
}

fn fixture_expect(actual: &Vec<i64>) {
    let expected = fixture_bytes();
    assert vec::len(actual) == vec::len(&expected);
    let mut i = 0;
    while i < vec::len(actual) {
        assert vec::get(actual, i) == vec::get(&expected, i);
        i = i + 1;
    }
    return;
}

fn project_read(path: &Vec<i64>) -> Vec<i64> {
    fixture_expect(path);
    return fixture_bytes();
}

fn project_checksum(manifest: &Vec<i64>, source: &Vec<i64>) -> Vec<i64> {
    fixture_expect(manifest);
    fixture_expect(source);
    return fixture_bytes();
}

fn main() {
    let root = fixture_bytes();
    let bytes = project_bundle(&root);
    assert io::read() == -1;
    let mut i = 0;
    while i < vec::len(&bytes) {
        io::write(vec::get(&bytes, i));
        i = i + 1;
    }
    return;
}
"#;

fn loader_source() -> String {
    let project = fs::read_to_string("bootstrap/project.vela").unwrap();
    format!("{project}\n{HOST}")
}

fn send(input: &mut Vec<u8>, bytes: &[u8]) {
    input.extend(u16::try_from(bytes.len()).unwrap().to_le_bytes());
    input.extend(bytes);
}

fn read(input: &mut Vec<u8>, path: &str, bytes: &[u8]) {
    send(input, path.as_bytes());
    send(input, bytes);
}

fn checksum(input: &mut Vec<u8>, manifest: &[u8], source: &[u8]) {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for bytes in [manifest, source] {
        send(input, bytes);
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    send(input, format!("{:x}", digest.finalize()).as_bytes());
}

fn bundle(input: &[u8]) -> Result<Vec<u8>, String> {
    let source = loader_source();
    let loader =
        vela::compile(&source).unwrap_or_else(|d| panic!("{}", d.render("loader", &source)));
    let mut output = Vec::new();
    if let Err(error) = loader.run(&mut &input[..], &mut output) {
        let message = String::from_utf8(output).unwrap();
        assert!(
            message.starts_with("#error project "),
            "{}\n{message}",
            error.render("loader", &source)
        );
        return Err(message);
    }
    Ok(output)
}

#[test]
fn a_seed_locked_application_preserves_exact_source_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    project::resolve(&root.join("Vela.toml"), LockMode::Default).unwrap();
    let mut input = Vec::new();
    send(&mut input, b".");
    for file in ["Vela.lock", "Vela.toml", "src/main.vela"] {
        read(
            &mut input,
            &format!("./{file}"),
            &fs::read(root.join(file)).unwrap(),
        );
    }
    let output = bundle(&input).unwrap();
    let main = fs::read_to_string(root.join("src/main.vela")).unwrap();
    assert_eq!(
        output,
        format!("#!vela-project-v1\n1\nanswer {} 0\n{main}\n", main.len()).as_bytes()
    );
}

fn single(name: &str, version: &str) -> Vec<u8> {
    let identity = format!("name = \"{name}\"\nversion = \"{version}\"\n");
    let lock = format!("format = 1\n[[package]]\n{identity}source = \".\"\ndependencies = []\n");
    let manifest = format!("[package]\n{identity}");
    let mut input = Vec::new();
    send(&mut input, b".");
    read(&mut input, "./Vela.lock", lock.as_bytes());
    read(&mut input, "./Vela.toml", manifest.as_bytes());
    read(&mut input, "./src/main.vela", b"fn main() { return; }");
    input
}

#[test]
fn lock_names_cannot_change_frames_or_shadow_builtins() {
    for name in [
        "x 0 1", "", "a/b", "0abc", "λ", "foo-bar", "fn", "u32", "bytes", "fs", "env",
    ] {
        assert!(
            bundle(&single(name, "0.1.0"))
                .unwrap_err()
                .contains("package name"),
            "{name:?}"
        );
    }
    assert!(bundle(&single("_app42", "0.1.0")).is_ok());
}

#[test]
fn a_matching_but_invalid_locked_version_is_rejected() {
    for version in [
        "1.0",
        "01.2.3",
        "1.0.0/x",
        "1.0.0-",
        "1.0.0-rc.00",
        "1.0.0+ab.",
        "1.0.0+",
        "18446744073709551616.0.0",
        "1.2.3-0.abc+012",
        "18446744073709551615.0.0",
    ] {
        let actual = bundle(&single("demo", version));
        assert_eq!(
            actual.is_ok(),
            semver::Version::parse(version).is_ok(),
            "{version}: {actual:?}"
        );
        if let Err(reason) = actual {
            assert!(reason.contains("version"), "{reason}");
        }
    }
}

fn file_sequence(root: &std::path::Path, files: &[&str]) -> Vec<u8> {
    let mut input = Vec::new();
    send(&mut input, b".");
    for file in files {
        read(
            &mut input,
            &format!("./{file}"),
            &fs::read(root.join(file)).unwrap(),
        );
    }
    input
}

#[test]
fn a_path_library_precedes_its_consumer_and_preserves_non_ascii_source_without_a_final_lf() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    project::init_library(&root.join("units"), "units").unwrap();
    let lib = "// 数值\r\npub fn value() -> i64 { return 42; }";
    let main = "fn main() -> i64 { return units::value(); }\n";
    fs::write(root.join("units/src/lib.vela"), lib).unwrap();
    fs::write(root.join("src/main.vela"), main).unwrap();
    project::edit_dependency(
        &root.join("Vela.toml"),
        "units",
        project::DependencyEdit::Path {
            dir: std::path::Path::new("units"),
            version: None,
        },
    )
    .unwrap();
    let input = file_sequence(
        root,
        &[
            "Vela.lock",
            "Vela.toml",
            "src/main.vela",
            "units/Vela.toml",
            "units/src/lib.vela",
        ],
    );
    let output = bundle(&input).unwrap();
    assert_eq!(
        output,
        format!(
            "#!vela-project-v1\n2\nunits {} 0\n{lib}\nanswer {} 1 0\n{main}\n",
            lib.len(),
            main.len()
        )
        .as_bytes()
    );
}

#[test]
fn shared_sibling_library_paths_resolve_from_the_declaring_package() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    project::init(&root, "answer").unwrap();
    for name in ["units", "maths"] {
        project::init_library(&tmp.path().join(name), name).unwrap();
    }
    for (dir, child) in [("maths", "units"), ("app", "units"), ("app", "maths")] {
        project::edit_dependency(
            &tmp.path().join(dir).join("Vela.toml"),
            child,
            project::DependencyEdit::Path {
                dir: std::path::Path::new(&format!("../{child}")),
                version: None,
            },
        )
        .unwrap();
    }
    let input = file_sequence(
        &root,
        &[
            "Vela.lock",
            "Vela.toml",
            "src/main.vela",
            "../maths/Vela.toml",
            "../maths/src/lib.vela",
            "../units/Vela.toml",
            "../units/src/lib.vela",
        ],
    );
    let output = bundle(&input).unwrap();
    let lib = fs::read_to_string(tmp.path().join("units/src/lib.vela")).unwrap();
    let main = fs::read_to_string(root.join("src/main.vela")).unwrap();
    assert_eq!(output, format!("#!vela-project-v1\n3\nunits {} 0\n{lib}\nmaths {} 1 0\n{lib}\nanswer {} 2 1 0\n{main}\n",lib.len(),lib.len(),main.len()).as_bytes());
}

#[test]
fn pinned_vendor_contents_are_checked_before_any_bundle_bytes_are_emitted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "demo").unwrap();
    let vendor = "vendor/units/1.2.0";
    let units = root.join(vendor);
    fs::create_dir_all(units.join("src")).unwrap();
    for file in ["Vela.toml", "src/lib.vela"] {
        fs::copy(
            std::path::Path::new("examples/offline")
                .join(vendor)
                .join(file),
            units.join(file),
        )
        .unwrap();
    }
    project::edit_dependency(
        &root.join("Vela.toml"),
        "units",
        project::DependencyEdit::Vendor("=1.2.0"),
    )
    .unwrap();
    for changed in [false, true] {
        if changed {
            fs::write(
                units.join("src/lib.vela"),
                "pub fn base() -> i64 { return 15; }",
            )
            .unwrap();
        }
        let mut input = file_sequence(
            root,
            &[
                "Vela.lock",
                "Vela.toml",
                "src/main.vela",
                "vendor/units/1.2.0/Vela.toml",
                "vendor/units/1.2.0/src/lib.vela",
            ],
        );
        let manifest = fs::read(units.join("Vela.toml")).unwrap();
        let source = fs::read(units.join("src/lib.vela")).unwrap();
        checksum(&mut input, &manifest, &source);
        if changed {
            assert!(bundle(&input).unwrap_err().contains("checksum mismatch"));
        } else {
            let output = String::from_utf8(bundle(&input).unwrap()).unwrap();
            assert!(output.starts_with("#!vela-project-v1\n2\nunits "));
            assert!(output.contains(" 1 0\nfn main()"));
        }
    }
}

fn offline() -> (Vec<u8>, Vec<u8>) {
    let root = std::path::Path::new("examples/offline");
    let mut input = file_sequence(
        root,
        &[
            "Vela.lock",
            "Vela.toml",
            "src/main.vela",
            "scale/Vela.toml",
            "scale/src/lib.vela",
            "vendor/units/1.2.0/Vela.toml",
            "vendor/units/1.2.0/src/lib.vela",
        ],
    );
    let units = fs::read_to_string(root.join("vendor/units/1.2.0/src/lib.vela")).unwrap();
    let manifest = fs::read(root.join("vendor/units/1.2.0/Vela.toml")).unwrap();
    checksum(&mut input, &manifest, units.as_bytes());
    let scale = fs::read_to_string(root.join("scale/src/lib.vela")).unwrap();
    let answer = fs::read_to_string(root.join("src/main.vela")).unwrap();
    let expected = format!(
        "#!vela-project-v1\n3\nunits {} 0\n{units}\nscale {} 1 0\n{scale}\nanswer {} 2 1 0\n{answer}\n",
        units.len(),
        scale.len(),
        answer.len()
    );
    (input, expected.into_bytes())
}

#[test]
fn offline_example_satisfies_all_incoming_requirements_in_seed_order() {
    let (input, expected) = offline();
    assert_eq!(bundle(&input).unwrap(), expected);
}

fn constrained(version: &str, requirement: &str) -> Vec<u8> {
    let lib = format!("name = \"units\"\nversion = \"{version}\"\n");
    let root = "name = \"app\"\nversion = \"1.0.0\"\n";
    let lock = format!(
        "format = 1\n[[package]]\n{lib}source = \"path:units\"\ndependencies = []\n[[package]]\n{root}source = \".\"\ndependencies = [\"units\"]\n"
    );
    let manifest = format!(
        "[package]\n{root}[dependencies]\nunits = {{version = \"{requirement}\", path = \"units\"}}"
    );
    let mut input = Vec::new();
    send(&mut input, b".");
    read(&mut input, "./Vela.lock", lock.as_bytes());
    read(&mut input, "./Vela.toml", manifest.as_bytes());
    read(&mut input, "./src/main.vela", b"fn main() { return; }");
    read(
        &mut input,
        "./units/Vela.toml",
        format!("[package]\n{lib}").as_bytes(),
    );
    read(
        &mut input,
        "./units/src/lib.vela",
        b"pub fn nop() { return; }",
    );
    input
}

fn compare_requirements(versions: &[&str], requirements: &[&str]) {
    for version in versions {
        let pinned = semver::Version::parse(version).unwrap();
        for req in requirements {
            let expected = semver::VersionReq::parse(req).is_ok_and(|r| r.matches(&pinned));
            let actual = bundle(&constrained(version, req));
            assert_eq!(actual.is_ok(), expected, "{version} {req:?}: {actual:?}");
        }
    }
}

#[test]
fn wildcard_and_partial_requirements_match_the_seed() {
    compare_requirements(
        &["0.0.1", "0.2.3", "1.0.0", "1.2.3", "1.3.0+meta", "2.0.0"],
        &[
            "*",
            "x",
            "X",
            "1.*",
            "1.*.*",
            "=1.2.x",
            ">=1.2.*, <2",
            "~1.2",
            "^0",
            "^0.2",
            "^0.0.1",
            "1.2",
            "1.2.*",
            "^1.2.*",
            "<=1.2",
            " > 1.0, < 2 ",
            "=1.2.3+foo",
            "",
            ">=1,",
            "1.*.2",
            "01",
            "1.2.3.4",
            "1 || 2",
            ">=*",
            "*, >=1",
            "1.2.*-beta",
        ],
    );
}

#[test]
fn prerelease_identifiers_follow_semantic_order_and_require_an_opted_in_core() {
    compare_requirements(
        &[
            "1.2.3-alpha",
            "1.2.3-alpha.1",
            "1.2.3-beta.2",
            "1.2.3-beta.10+dev",
            "1.2.3-beta.a",
            "1.2.3-rc",
            "1.2.3",
            "1.2.4-alpha.1",
            "1.3.0",
            "2.0.0",
        ],
        &[
            "*",
            "1",
            "=1.2.3-beta.10",
            "~1.2.3-alpha.1",
            "^1.2.3-beta.2",
            ">1.2.3-beta.9, <2",
            ">=1.2.3-alpha, <1.2.3",
            "<=1.2.3-rc+z",
            "<1.2.3-beta.3",
            ">=1.2.3-alpha, <=1.2",
            ">=1.2.3-alpha, =1.2",
            ">=1.2.3-alpha, >=1.2",
            ">=1.2.3-alpha, ^1.2",
            "1.2-alpha",
        ],
    );
}
