use xeno::compile;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "native_run.rs"]
mod native_run;

pub fn check(src: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [xeno::Program::run, xeno::Program::run_jit] {
        let mut out = vec![];
        run(&p, &mut &b""[..], &mut out).unwrap();
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = native_run::execute(&p, direct, b"");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected);
    }
}

pub fn trapped(src: &str, offset: usize, why: &str, expected: &[u8]) {
    let p = compile(src).unwrap();
    for run in [xeno::Program::run, xeno::Program::run_jit] {
        let mut out = vec![];
        let err = run(&p, &mut &b""[..], &mut out).unwrap_err();
        assert_eq!(err.offset, Some(offset));
        assert_eq!(err.message, why);
        assert_eq!(out, expected);
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for direct in [true, false] {
        let out = native_run::execute(&p, direct, b"");
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, expected);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!(
                "{} byte {offset}: {why}\n",
                if direct { "error at" } else { "xeno:" }
            )
        );
    }
}
