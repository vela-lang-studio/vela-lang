use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn interpreter(dir: &Path) -> Command {
    let exe = dir.join("interpreter");
    fs::write(&exe, super::interpreter().emit_elf().unwrap()).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    Command::new(exe)
}

#[test]
fn copying_a_complete_file_fits_the_guest_heap_up_to_256_kib() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input");
    let output = dir.path().join("output");
    let mut vm = interpreter(dir.path());
    vm.args([&input, &output]);
    let bytes: Vec<_> = (0..=255_u8).cycle().take(262145).collect();
    for len in [0, 131073, 262144, 262145] {
        fs::write(&input, &bytes[..len]).unwrap();
        let copy = vm
            .stdin(fs::File::open("examples/copy.xeno").unwrap())
            .output()
            .unwrap();
        if len <= 262144 {
            assert!(copy.status.success(), "{copy:?}");
            assert_eq!(copy.stdout, format!("{len}\n").as_bytes());
            assert!(copy.stderr.is_empty());
            assert_eq!(fs::read(&output).unwrap(), &bytes[..len]);
            fs::remove_file(&output).unwrap();
        } else {
            let at = include_str!("../../examples/copy.xeno")
                .find("fs::read")
                .unwrap();
            assert_eq!(copy.status.code(), Some(1), "{copy:?}");
            assert_eq!(
                copy.stdout,
                format!("\n#error byte {at} interpreter heap limit exceeded\n").as_bytes()
            );
            assert!(!output.exists());
        }
    }
}

#[test]
fn replacing_a_reused_buffer_still_charges_every_byte_before_the_next_operation() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input");
    let source = dir.path().join("guest");
    fs::write(&input, vec![255; 262144]).unwrap();
    fs::set_permissions(&input, fs::Permissions::from_mode(0o600)).unwrap();
    let mut vm = interpreter(dir.path());
    vm.arg(&input);
    for read in ["fs::read", "fs::read_private"] {
        let guest = format!(
            "fn main(){{
            let file=env::arg(0);
            let mut data=vec::new(u8);
            let mut i=0;
            while i<15 {{
                assert fs::read(&file,&mut data);
                assert vec::get(&data,0)==u8(255);
                vec::set(&mut data,0,u8(42));
                i=i+1;
            }}
            assert !{read}(&file,&mut data);
            assert vec::len(&data)==262144;
            io::print(i64(vec::get(&data,0)));
            let next=env::arg(0);
            return;
        }}"
        );
        fs::write(&source, &guest).unwrap();
        let out = vm.stdin(fs::File::open(&source).unwrap()).output().unwrap();
        let (prefix, at) = if read == "fs::read" {
            ("", guest.rfind(read).unwrap())
        } else {
            ("42", guest.rfind("env::arg").unwrap())
        };
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("{prefix}\n#error byte {at} interpreter work limit exceeded\n").as_bytes()
        );
    }
}
