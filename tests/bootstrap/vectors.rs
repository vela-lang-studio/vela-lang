use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/owned_bytes.vela"),
        b"",
        b"42\n",
    );
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if let super::Format::Elf = session.format {
        packed_storage(session);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn packed_storage(session: &Session) {
    // Each payload fits in one MiB including the header. Even one step
    // wider would double the final mapping and exceed the limit.
    for (ty, count) in [("u8", 1_000_000), ("i16", 500_000), ("u32", 250_000)] {
        let src = format!(
            "fn main()->i64 {{
                let mut v=vec::new({ty});
                let mut i=0;
                while i<{count} {{vec::push(&mut v,{ty}(i & 255));i=i+1;}}
                while i>0 {{
                    i=i-1;
                    assert vec::pop(&mut v)=={ty}(i & 255);
                }}
                return vec::len(&v);
            }}"
        );
        session.compile_program(&src);
        let out = std::process::Command::new("prlimit")
            .env_clear()
            .args(["--as=1800000", "--"])
            .arg(session.work.path().join("program"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{ty} {out:?}");
        assert_eq!(out.stdout, b"0\n");
    }
}
