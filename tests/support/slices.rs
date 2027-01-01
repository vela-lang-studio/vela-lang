use vela::compile;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn executable(src: &str, direct: bool) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run");
    let p = compile(src).unwrap();
    if direct {
        std::fs::write(&path, p.emit_elf().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    } else {
        p.build_native(vela::NativeTarget::Executable, &path, &[])
            .unwrap();
    }
    std::process::Command::new(path).output().unwrap()
}

pub fn check(src: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = vec![];
        run(&p, &mut &b""[..], &mut out).unwrap();
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = executable(src, direct);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected);
    }
}

pub fn trapped(src: &str, offset: usize, why: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = vec![];
        let err = run(&p, &mut &b""[..], &mut out).unwrap_err();
        assert_eq!(err.offset, Some(offset));
        assert_eq!(err.message, why);
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = executable(src, direct);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, expected);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!(
                "{} byte {offset}: {why}\n",
                if direct { "error at" } else { "vela:" }
            )
        );
    }
}
