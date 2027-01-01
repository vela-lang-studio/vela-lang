#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

fn compare(source: &str, input: &[u8]) -> usize {
    let program =
        vela::compile(source).unwrap_or_else(|err| panic!("{}", err.render("test", source)));
    let bytes = program.emit_elf().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("program");
    let stdin = dir.path().join("input");
    fs::write(&stdin, input).unwrap();
    static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let output = {
        let _guard = SPAWN.lock().unwrap();
        fs::write(&path, &bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Command::new(path)
            .stdin(fs::File::open(stdin).unwrap())
            .output()
            .unwrap()
    };
    let mut expected = Vec::new();
    let result = program.run(&mut &input[..], &mut expected);
    assert_eq!(output.stdout, expected, "{source}");
    let error = match result {
        Ok(()) => {
            assert!(output.status.success(), "{output:?}");
            String::new()
        }
        Err(e) => {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            format!("error at byte {}: {}\n", e.offset.unwrap(), e.message)
        }
    };
    assert_eq!(output.stderr, error.as_bytes(), "{source}");
    bytes.len()
}

#[test]
fn comparing_a_local_to_a_small_bound_costs_no_more_than_a_boolean_test() {
    let size = |cond: &str, x: u8| {
        compare(
            &format!(
                "fn main()->i64 {{
            let i=io::read();
            while {cond} {{return 11;}}
            return 22;
        }}"
            ),
            &[x],
        )
    };
    let limit = size("true", 0);
    for n in [1, 127, 128, 1_000_000, 2_147_483_647] {
        for x in [0, 1, 127, 128, 255] {
            let bytes = size(&format!("i < {n}"), x);
            assert!(
                bytes <= limit,
                "bound {n} used {bytes} bytes, budget {limit}"
            );
        }
    }
    for bound in [2_147_483_648, 4_294_967_295, u64::MAX] {
        compare(
            &format!(
                "fn main()->i64 {{
                let x=u64(1)<<63;
                if x < u64({bound}) {{return 1;}}
                return 0;
            }}"
            ),
            &[],
        );
    }
}
