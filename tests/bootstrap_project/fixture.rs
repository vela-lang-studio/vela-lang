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

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub fn generations(loader: &str, cases: &[(&[u8], i32, &[u8])]) {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let run = |name: &str, bytes: &[u8]| {
        let input = dir.join("stdin");
        fs::write(&input, bytes).unwrap();
        Command::new(dir.join(name))
            .env("PATH", "/nonexistent")
            .stdin(Stdio::from(fs::File::open(input).unwrap()))
            .output()
            .unwrap()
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

pub fn project_source() -> String {
    include_str!("../../bootstrap/project/sources")
        .lines()
        .map(|file| fs::read_to_string(format!("bootstrap/project/{file}")).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}
