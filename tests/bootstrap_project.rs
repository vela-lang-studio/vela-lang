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
