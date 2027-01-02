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

#[test]
fn short_and_empty_replacements_hide_old_bytes_across_push_and_pop() {
    let dir = tempfile::tempdir().unwrap();
    let large = dir.path().join("large");
    let small = dir.path().join("small");
    let empty = dir.path().join("empty");
    let source = dir.path().join("guest");
    fs::write(&large, vec![255; 262144]).unwrap();
    fs::write(&small, [0, 42]).unwrap();
    fs::write(&empty, []).unwrap();
    fs::set_permissions(&small, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(
        &source,
        "fn main()->i64 {
            let large=env::arg(0);
            let small=env::arg(1);
            let empty=env::arg(2);
            let mut data=vec::new(u8);
            assert fs::read(&large,&mut data);
            assert vec::len(&data)==262144;
            assert fs::read_private(&small,&mut data);
            assert vec::len(&data)==2;
            vec::push(&mut data,u8(17));
            assert vec::pop(&mut data)==u8(17);
            assert vec::pop(&mut data)==u8(42);
            assert fs::read(&empty,&mut data);
            assert vec::len(&data)==0;
            vec::push(&mut data,u8(59));
            return i64(vec::pop(&mut data));
        }",
    )
    .unwrap();
    let out = interpreter(dir.path())
        .args([large, small, empty])
        .stdin(fs::File::open(source).unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty());
    assert_eq!(out.stdout, b"59\n");
}
