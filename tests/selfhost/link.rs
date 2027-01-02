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

#[test]
fn consistent_target_checks_precede_archiving_or_linking() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    fs::write(dir.join("main.xeno"), "fn main()->i64{return 42;}").unwrap();
    success(run(
        dir,
        &driver,
        &["build", "main.xeno", "--emit", "obj", "-o", "app.o"],
    ));
    let mut object = fs::read(dir.join("app.o")).unwrap();
    for (field, value) in [
        (4, 1),
        (5, 2),
        (6, 0),
        (7, 9),
        (8, 1),
        (18, 183),
        (20, 0),
        (52, 32),
    ] {
        let before = object[field];
        object[field] = value;
        fs::write(dir.join("alien.o"), &object).unwrap();
        for mode in ["static", "exe"] {
            let out = run(
                dir,
                &driver,
                &["link", "alien.o", "--emit", mode, "-o", "alien"],
            );
            assert!(!out.status.success(), "accepted {field}={value} as {mode}");
            assert!(!dir.join("alien").exists());
        }
        object[field] = before;
    }
    object[7] = 3;
    fs::write(dir.join("gnu.o"), &object).unwrap();
    success(run(
        dir,
        &driver,
        &["link", "gnu.o", "--emit", "exe", "-o", "gnu"],
    ));
    assert_eq!(success(run(dir, &dir.join("gnu"), &[])), b"42\n");
}

#[test]
fn each_dynamic_library_uses_its_own_search_path_and_rejects_shadowed_names() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for subdir in ["bundle/bin", "bundle/api", "bundle/base"] {
        fs::create_dir_all(dir.join(subdir)).unwrap();
    }
    let base = "bundle/base/libbase.so.1";
    let api = "bundle/api/libapi.so";
    let app = "bundle/bin/app";
    fs::write(
        dir.join("base.xeno"),
        r#"pub extern "C" fn base()->i64{return 21;}"#,
    )
    .unwrap();
    fs::write(
        dir.join("api.xeno"),
        r#"extern "C" fn base()->i64;pub extern "C" fn twice()->i64{return 2*base();}"#,
    )
    .unwrap();
    fs::write(
        dir.join("app.xeno"),
        r#"extern "C" fn twice()->i64;fn main()->i64{return twice();}"#,
    )
    .unwrap();
    success(run(
        dir,
        &driver,
        &["build", "base.xeno", "--emit", "shared", "-o", base],
    ));
    success(run(
        dir,
        &driver,
        &[
            "build",
            "api.xeno",
            "--emit",
            "shared",
            "--allow-ffi",
            "--link",
            base,
            "-o",
            api,
        ],
    ));
    let original = fs::read(dir.join(base)).unwrap();
    for field in [7, 8] {
        let mut foreign = original.clone();
        foreign[field] = 9;
        fs::write(dir.join(base), foreign).unwrap();
        let rejected = run(
            dir,
            &driver,
            &[
                "build",
                "api.xeno",
                "--emit",
                "shared",
                "--allow-ffi",
                "--link",
                base,
                "-o",
                "bad.so",
            ],
        );
        assert!(
            !rejected.status.success(),
            "accepted incompatible dynamic ABI at {field}"
        );
        assert!(!dir.join("bad.so").exists());
    }
    fs::write(dir.join(base), &original).unwrap();
    let shadow = dir.join("bundle/api/libbase.so.1");
    symlink("../missing", &shadow).unwrap();
    let out = run(
        dir,
        &driver,
        &[
            "build",
            "app.xeno",
            "--allow-ffi",
            "--link",
            api,
            "--link",
            base,
            "-o",
            app,
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("shadowed library"));
    assert!(!dir.join(app).exists());
    fs::remove_file(&shadow).unwrap();
    success(run(
        dir,
        &driver,
        &["build", "app.xeno", "--allow-ffi", "--link", api, "-o", app],
    ));
    fs::rename(dir.join("bundle"), dir.join("moved")).unwrap();
    assert_eq!(success(run(dir, &dir.join("moved/bin/app"), &[])), b"42\n");
}
