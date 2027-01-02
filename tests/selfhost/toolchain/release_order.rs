use super::{Command, Path, executable, fs, run, success, tools};
use std::process::Output;

fn release(dir: &Path, driver: &Path, cc: &Path, inputs: &[&str]) -> Output {
    fs::write(
        dir.join("app.xeno"),
        r#"extern "C" fn c_entry()->i64; fn main()->i64{return c_entry();}"#,
    )
    .unwrap();
    let mut args = vec![
        "build",
        "app.xeno",
        "--release",
        "--allow-ffi",
        "--cc",
        cc.to_str().unwrap(),
    ];
    for name in inputs {
        args.extend(["--link", name]);
    }
    run(dir, driver, &args)
}

fn archive(dir: &Path, cc: &Path, library: &str, sources: &[&str]) {
    let mut ar = Command::new("ar");
    ar.current_dir(dir).args(["rcs", library]);
    for (i, source) in sources.iter().enumerate() {
        let object = format!("member{i}.o");
        fs::write(dir.join("member.c"), source).unwrap();
        success(
            Command::new(cc)
                .current_dir(dir)
                .args(["-c", "member.c", "-o", &object])
                .output()
                .unwrap(),
        );
        ar.arg(object);
    }
    success(ar.output().unwrap());
}

#[test]
fn an_archive_before_a_c_source_contributes_only_already_needed_members() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    archive(
        dir,
        &cc,
        "first, host=1.a",
        &[
            "long later(void); long c_entry(void){return 19+later();}",
            "long missing(void); long dead(void){return missing();}",
        ],
    );
    fs::write(dir.join("later.c"), "long later(void){return 23;}").unwrap();
    success(release(dir, &driver, &cc, &["first, host=1.a", "later.c"]));
    assert_eq!(success(run(dir, &dir.join(".xeno/app"), &[])), b"42\n");
}

#[test]
fn interleaved_inputs_keep_weak_definitions_and_constructors_in_order() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    archive(
        dir,
        &cc,
        "first.a",
        &["long later(void); __attribute__((weak)) long c_entry(void){return later();}"],
    );
    fs::write(
        dir.join("middle.c"),
        "
        long n, step(void);
        __attribute__((constructor)) static void first(void){n=4;}
        __attribute__((weak)) long c_entry(void){return 17;}
        long later(void){return step();}",
    )
    .unwrap();
    archive(
        dir,
        &cc,
        "second.a",
        &["extern long n; long tail(void);
         __attribute__((constructor)) static void second(void){n*=10;}
         long step(void){return n+tail();}"],
    );
    fs::write(dir.join("end.c"), "long tail(void){return 2;}").unwrap();
    let build = |inputs: &[&str]| release(dir, &driver, &cc, inputs);
    success(build(&["first.a", "middle.c", "second.a", "end.c"]));
    let exe = dir.join(".xeno/app");
    assert_eq!(success(run(dir, &exe, &[])), b"42\n");
    let before = fs::read(&exe).unwrap();
    let rejected = build(&["first.a", "second.a", "middle.c", "end.c"]);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("C linker failed"));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("step"));
    assert_eq!(fs::read(exe).unwrap(), before);
}

#[test]
fn archive_selection_observes_the_host_startup_objects() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    // Some startup files already define data_start. Only a normal host link
    // can tell whether the second member and its constructor should be loaded.
    archive(
        dir,
        &cc,
        "startup.a",
        &[
            "extern unsigned char data_start; void *volatile marker=&data_start;
             long value=42; long c_entry(void){return value;}",
            "unsigned char data_start; extern long value;
             __attribute__((constructor)) static void set(void){value=17;}",
        ],
    );
    fs::write(dir.join("after.c"), "int tail;").unwrap();
    success(release(dir, &driver, &cc, &["startup.a", "after.c"]));
    success(run(
        dir,
        &driver,
        &[
            "build",
            "app.xeno",
            "--emit",
            "c",
            "--allow-ffi",
            "-o",
            "program.c",
        ],
    ));
    success(
        Command::new(cc)
            .current_dir(dir)
            .args([
                "-std=c11",
                "-O3",
                "program.c",
                "startup.a",
                "after.c",
                "-o",
                "reference",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(
        success(run(dir, &dir.join(".xeno/app"), &[])),
        success(run(dir, &dir.join("reference"), &[]))
    );
}

#[test]
fn a_shortage_of_handles_is_reported_separately_from_a_linker_exit() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    archive(dir, &cc, "first.a", &["long c_entry(void){return 42;}"]);
    fs::write(dir.join("end.c"), "static int local;").unwrap();
    success(
        Command::new(&cc)
            .current_dir(dir)
            .args(["-c", "end.c", "-o", "local.o"])
            .output()
            .unwrap(),
    );
    success(release(dir, &driver, &cc, &["first.a", "end.c"]));
    let mut limited = Command::new("prlimit");
    limited
        .current_dir(dir)
        .args(["--nofile=20:20", "--"])
        .arg(driver)
        .args(["build", "app.xeno", "--release", "--cc"])
        .arg(&cc)
        .args(["--allow-ffi", "--link", "first.a"]);
    for _ in 0..24 {
        limited.args(["--link", "local.o"]);
    }
    let result = limited.args(["--link", "end.c"]).output().unwrap();
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stdout).contains("C linker failed (host errno 24"),
        "{result:?}"
    );
    assert_eq!(success(run(dir, &dir.join(".xeno/app"), &[])), b"42\n");
}
