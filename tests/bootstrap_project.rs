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
