use super::{Command, Session, cc, fs, ok};

#[test]
fn standalone_executables_call_xeno_with_c_records_arrays_and_borrowed_buffers() {
    let s = Session::bootstrap();
    for sample in ["records", "arrays", "buffers", "vector_window"] {
        let object = format!("{sample}.o");
        s.xeno_object(
            &object,
            &fs::read_to_string(format!("examples/ffi/{sample}.xeno")).unwrap(),
        );
        ok(Command::new(s.path("driver"))
            .current_dir(s.0.path())
            .env_clear()
            .args([
                "build",
                "unit.xeno",
                "--emit",
                "header",
                "--allow-ffi",
                "-o",
                &format!("{sample}.h"),
            ]));
        ok(cc()
            .args([
                "-fPIC",
                "-ffreestanding",
                "-fno-stack-protector",
                "-std=c11",
                "-O2",
                "-c",
                &format!("examples/ffi/{sample}.c"),
                "-I",
            ])
            .arg(s.0.path())
            .arg("-o")
            .arg(s.path("client.o")));
        let result = s.link_image("exe", sample, &["client.o", &object]);
        assert!(result.status.success(), "{sample}: {result:?}");
        ok(Command::new(s.path(sample)).env_clear());
    }
}

#[test]
fn separate_writable_pages_are_zeroed_for_both_link_modes() {
    let s = Session::bootstrap();
    s.c_object(
        "state.o",
        r#"
        _Alignas(4096) static volatile long values[513];
        long step(void) { values[512]+=21; return values[0]+values[512]; }
    "#,
    );
    s.c_object(
        "main.o",
        "long step(void); int main(void){return step()!=21 || step()!=42;}",
    );
    let library = s.link_image("shared", "libstate.so", &["state.o"]);
    assert!(library.status.success(), "{library:?}");
    for (app, dep) in [("direct", "state.o"), ("dynamic", "libstate.so")] {
        let built = s.link_image("exe", app, &["main.o", dep]);
        assert!(built.status.success(), "{built:?}");
        for _ in 0..2 {
            ok(Command::new(s.path(app)).env_clear());
        }
    }
    for path in ["direct", "libstate.so"] {
        let headers =
            String::from_utf8(ok(Command::new("readelf").arg("-lW").arg(s.path(path)))).unwrap();
        assert!(
            headers.contains("RW ") && !headers.contains("RWE"),
            "{headers}"
        );
    }
}
