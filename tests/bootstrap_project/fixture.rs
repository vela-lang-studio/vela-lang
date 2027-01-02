use std::fs;

pub fn send(input: &mut Vec<u8>, bytes: &[u8]) {
    input.extend(u16::try_from(bytes.len()).unwrap().to_le_bytes());
    input.extend(bytes);
}

pub fn read(input: &mut Vec<u8>, path: &str, bytes: &[u8]) {
    send(input, path.as_bytes());
    send(input, bytes);
}

pub fn checksum(input: &mut Vec<u8>, manifest: &[u8], source: &[u8]) {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for bytes in [manifest, source] {
        send(input, bytes);
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    send(input, format!("{:x}", digest.finalize()).as_bytes());
}

pub fn run(source: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let loader = xeno::compile(source).unwrap_or_else(|d| panic!("{}", d.render("loader", source)));
    let mut output = Vec::new();
    if let Err(error) = loader.run(&mut &input[..], &mut output) {
        let message = String::from_utf8(output).unwrap();
        assert!(
            message.starts_with("#error project "),
            "{}\n{message}",
            error.render("loader", source)
        );
        return Err(message);
    }
    Ok(output)
}

pub fn file_sequence(root: &std::path::Path, files: &[&str]) -> Vec<u8> {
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

pub fn offline() -> (Vec<u8>, Vec<u8>) {
    let root = std::path::Path::new("examples/offline");
    let mut input = file_sequence(
        root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "scale/Xeno.toml",
            "scale/src/lib.xeno",
            "vendor/units/1.2.0/Xeno.toml",
            "vendor/units/1.2.0/src/lib.xeno",
        ],
    );
    let units = fs::read_to_string(root.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let manifest = fs::read(root.join("vendor/units/1.2.0/Xeno.toml")).unwrap();
    checksum(&mut input, &manifest, units.as_bytes());
    let scale = fs::read_to_string(root.join("scale/src/lib.xeno")).unwrap();
    let answer = fs::read_to_string(root.join("src/main.xeno")).unwrap();
    let expected = format!(
        "#!xeno-project-v1\n3\nunits {} 0\n{units}\nscale {} 1 0\n{scale}\nanswer {} 2 1 0\n{answer}\n",
        units.len(),
        scale.len(),
        answer.len()
    );
    (input, expected.into_bytes())
}

pub fn project_source() -> String {
    include_str!("../../bootstrap/project/sources")
        .lines()
        .map(|file| fs::read_to_string(format!("bootstrap/project/{file}")).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}
