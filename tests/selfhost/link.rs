use super::{compile_driver, run, success};
use std::{fs, path::Path, process::Command};

fn compile_c(dir: &Path, args: &[&str]) {
    let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    success(
        Command::new(cc)
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap(),
    );
}

#[test]
fn every_application_build_matches_linking_its_retained_object() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    fs::write(
        dir.join("main.xeno"),
        "fn main()->i64 { return env::count()+40; }",
    )
    .unwrap();
    success(run(dir, &driver, &["build", "main.xeno", "-o", "app"]));
    success(run(
        dir,
        &driver,
        &["build", "main.xeno", "--emit", "obj", "-o", "main.o"],
    ));
    success(run(
        dir,
        &driver,
        &["link", "--emit", "exe", "-o", "relinked", "--", "main.o"],
    ));
    assert_eq!(
        fs::read(dir.join("app")).unwrap(),
        fs::read(dir.join("relinked")).unwrap()
    );
    assert_eq!(
        success(run(dir, &dir.join("app"), &["one", "two"])),
        b"42\n"
    );
    success(run(
        dir,
        &driver,
        &[
            "build",
            "compiler.xeno",
            "--emit",
            "obj",
            "-o",
            "compiler.o",
        ],
    ));
    success(run(
        dir,
        &driver,
        &["link", "compiler.o", "--emit", "exe", "-o", "compiler"],
    ));
    assert!(fs::read(&driver).unwrap() == fs::read(dir.join("compiler")).unwrap());
}

#[test]
fn one_native_object_supports_archive_shared_and_both_directions_of_the_c_abi() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    success(run(
        dir,
        &driver,
        &["init", "--lib", "math", "--name", "calc"],
    ));
    fs::write(
        dir.join("math/src/lib.xeno"),
        include_str!("../../examples/ffi/math.xeno"),
    )
    .unwrap();
    fs::write(dir.join("client.c"),"#include <stdint.h>\nextern int64_t v_add(int64_t,int64_t);\nint main(void){return v_add(20,22)!=42;}").unwrap();
    let call = "extern \"C\" fn v_add(x:i64,y:i64)->i64; fn main()->i64{return v_add(20,22);}";
    fs::write(dir.join("client.xeno"), call).unwrap();
    success(run(
        dir,
        &driver,
        &[
            "build",
            "math",
            "--lib",
            "--locked",
            "--emit",
            "obj",
            "-o",
            "program.o",
        ],
    ));
    success(run(
        dir,
        &driver,
        &[
            "build",
            "client.xeno",
            "--emit",
            "obj",
            "--allow-ffi",
            "-o",
            "client.o",
        ],
    ));
    fs::create_dir(dir.join("lib")).unwrap();
    for (format, ext) in [("static", "a"), ("shared", "so")] {
        let library = format!("lib/libmath.{ext}");
        let alt = format!("libmath.{ext}");
        success(run(
            dir,
            &driver,
            &["link", "--emit", format, "program.o", "-o", &library],
        ));
        success(run(
            dir,
            &driver,
            &["build", "math", "--emit", format, "--locked", "-o", &alt],
        ));
        assert_eq!(
            fs::read(dir.join(&library)).unwrap(),
            fs::read(dir.join(alt)).unwrap()
        );
        let c = format!("client-c-{ext}");
        compile_c(
            dir,
            &["client.c", &library, "-Wl,-rpath,$ORIGIN/lib", "-o", &c],
        );
        success(run(dir, &dir.join(c), &[]));
        let app = format!("app-{ext}");
        let from_source = format!("built-{ext}");
        success(run(
            dir,
            &driver,
            &["link", "client.o", &library, "--emit", "exe", "-o", &app],
        ));
        success(run(
            dir,
            &driver,
            &[
                "build",
                "client.xeno",
                "--allow-ffi",
                "--link",
                &library,
                "-o",
                &from_source,
            ],
        ));
        for exe in [app, from_source] {
            assert_eq!(success(run(dir, &dir.join(exe), &[])), b"42\n");
        }
    }
    fs::write(
        dir.join("host.c"),
        "long v_add(long a,long b) {return a+b;}",
    )
    .unwrap();
    compile_c(dir, &["-O2", "-fPIC", "-c", "host.c", "-o", "host.o"]);
    success(run(
        dir,
        &driver,
        &[
            "build",
            "client.xeno",
            "--link",
            "host.o",
            "--allow-ffi",
            "-o",
            "from-c",
        ],
    ));
    assert_eq!(success(run(dir, &dir.join("from-c"), &[])), b"42\n");
    fs::rename(dir.join("libmath.so"), dir.join("old.so")).unwrap();
    fs::create_dir(dir.join("moved")).unwrap();
    fs::rename(dir.join("app-so"), dir.join("moved/app")).unwrap();
    fs::rename(dir.join("lib"), dir.join("moved/lib")).unwrap();
    assert_eq!(success(run(dir, &dir.join("moved/app"), &[])), b"42\n");
}

#[test]
fn linking_rejects_invalid_inputs_and_unapproved_build_dependencies_before_publication() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    fs::write(dir.join("main.xeno"), "fn main()->i64{return 42;}").unwrap();
    fs::write(dir.join("bad.o"), b"bad").unwrap();
    success(run(
        dir,
        &driver,
        &["build", "main.xeno", "--emit", "obj", "-o", "main.o"],
    ));
    let prior = fs::read(dir.join("main.o")).unwrap();
    for args in [
        &["link", "main.o", "-o", "bad"][..],
        &["link", "--emit", "exe", "-o", "bad"],
        &[
            "link", "--emit", "exe", "--emit", "static", "main.o", "-o", "bad",
        ],
        &["link", "--emit", "shared", "main.o", "-o", "bad"],
        &["link", "--emit", "exe", "bad.o", "-o", "bad"],
        &["link", "--emit", "static", "bad.o", "-o", "bad"],
        &["link", "--emit", "exe", "main.o", "-o", "main.o"],
        &["link", "--emit", "exe", "main.o", "-o", "proof.lean"],
        &["build", "main.xeno", "--link", "main.o", "-o", "bad"],
        &[
            "build",
            "main.xeno",
            "--allow-ffi",
            "--emit",
            "obj",
            "--link",
            "main.o",
            "-o",
            "bad",
        ],
        &["build", "main.xeno", "--emit", "static", "-o", "bad"],
        &["build", "main.xeno", "--emit", "shared", "-o", "bad"],
    ] {
        assert!(!run(dir, &driver, args).status.success(), "{args:?}");
        assert!(!dir.join("bad").exists());
    }
    assert_eq!(fs::read(dir.join("main.o")).unwrap(), prior);
    assert!(!dir.join("proof.lean").exists());
}
