use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use vela::compile;

pub static START: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn compare(source: &str, input: &[u8]) -> usize {
    let program = compile(source).unwrap_or_else(|e| panic!("{}", e.render("input", source)));
    let mut expected = Vec::new();
    let status = program.run(&mut &input[..], &mut expected);
    let bytes = program.emit_elf().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("test");
    let stdin = dir.path().join("input");
    fs::write(&stdin, input).unwrap();
    let output = {
        let _lock = START.lock().unwrap();
        fs::write(&executable, &bytes).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        Command::new(executable)
            .stdin(fs::File::open(stdin).unwrap())
            .output()
            .unwrap()
    };
    assert_eq!(output.stdout, expected, "{source}");
    match status {
        Ok(()) => {
            assert!(output.status.success(), "{source}\n{output:?}");
            assert!(output.stderr.is_empty(), "{output:?}");
        }
        Err(d) => {
            assert_eq!(output.status.code(), Some(1), "{source}\n{output:?}");
            let reason = format!("error at byte {}: {}\n", d.offset.unwrap(), d.message);
            assert_eq!(String::from_utf8_lossy(&output.stderr), reason, "{source}");
        }
    }
    bytes.len()
}
