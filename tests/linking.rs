#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn xeno(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xeno"));
    cmd.current_dir(dir)
        .env("XENO_CACHE_DIR", dir.join(".cache"));
    cmd
}

fn ok(cmd: &mut Command) -> Output {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn release_compiles_then_links_and_never_sends_sources_to_the_linker() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn plus(a:i64,b:i64)->i64;
        fn main()->i64 { return plus(20,22); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("impl.c"),
        "int64_t plus(int64_t a, int64_t b) { return a+b; }",
    )
    .unwrap();
    let driver = dir.join("checked-cc");
    fs::write(
        &driver,
        r#"#!/bin/sh
case " $* " in
  *" -c "*) echo compile >> steps ;;
  *".c "*) echo "unexpected source at link time" >&2; exit 13 ;;
  *".o "*) echo link >> steps ;;
  *) exit 14 ;;
esac
exec cc "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    ok(xeno(dir).env("CC", &driver).args([
        "build",
        "app.xeno",
        "--release",
        "--allow-ffi",
        "--link",
        "impl.c",
        "-o",
        "app",
    ]));
    assert_eq!(ok(&mut Command::new(dir.join("app"))).stdout, b"42\n");
    let steps = fs::read_to_string(dir.join("steps")).unwrap();
    assert!(
        steps.starts_with("compile\n") && steps.ends_with("link\n"),
        "{steps}"
    );
}

fn cc(dir: &Path) -> Command {
    let mut cmd = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()));
    cmd.current_dir(dir);
    cmd
}

const ADD: &str = r#"
    fn sum(x:i64,y:i64)->i64 { return x + y; }
    pub extern "C" fn plus(x:i64,y:i64)->i64 { return sum(x,y); }
"#;

fn run_client(dir: &Path, library: &str) {
    fs::write(
        dir.join("client.c"),
        "#include \"calc.h\"\nint main(void) { return plus(20,22) != 42; }",
    )
    .unwrap();
    ok(cc(dir).args(["client.c", library, "-Wl,-rpath,$ORIGIN", "-o", "client"]));
    ok(Command::new(dir.join("client")).env_remove("LD_LIBRARY_PATH"));
}

#[test]
fn position_independent_objects_link_into_a_shared_library_for_a_real_c_client() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    ok(xeno(dir).args(["build", "calc.xeno", "--emit", "obj", "-o", "calc.o"]));
    ok(xeno(dir).args(["build", "calc.xeno", "--emit", "header", "-o", "calc.h"]));
    ok(cc(dir).args([
        "-shared",
        "-Wl,-z,defs,-z,text,-soname,libcalc.so",
        "calc.o",
        "-o",
        "libcalc.so",
    ]));
    run_client(dir, "libcalc.so");
}

fn text(dir: &Path, tool: &str, args: &[&str]) -> String {
    String::from_utf8(ok(Command::new(tool).current_dir(dir).args(args)).stdout).unwrap()
}

fn dynamic(dir: &Path, file: &str) -> String {
    text(dir, "readelf", &["-dW", file])
}

fn exports(dir: &Path, file: &str) -> String {
    text(
        dir,
        "nm",
        &["-D", "--defined-only", "--format=just-symbols", file],
    )
}

#[test]
fn shared_build_exports_only_the_library_api_with_a_reusable_soname() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(xeno(dir).args(["init", "calc"]));
    fs::write(dir.join("calc/src/lib.xeno"), ADD).unwrap();
    ok(xeno(dir).args(["build", "calc", "--lib", "--emit", "shared"]));
    let lib = "calc/.xeno/libcalc.so";
    let info = dynamic(dir, lib);
    assert!(
        info.contains("(SONAME)") && info.contains("[libcalc.so]"),
        "{info}"
    );
    assert!(
        !info.contains("TEXTREL") && !info.contains("RUNPATH"),
        "{info}"
    );
    assert_eq!(exports(dir, lib), "plus\n");
    fs::rename(dir.join(lib), dir.join("libcalc.so")).unwrap();
    ok(xeno(dir).args(["build", "calc", "--lib", "--emit", "header", "-o", "calc.h"]));
    run_client(dir, "libcalc.so");
}

#[test]
fn external_implementation_symbols_stay_private_and_cannot_be_preempted() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("api.xeno"),
        r#"
        extern "C" fn adjust(v:i64)->i64;
        pub extern "C" fn base(v:i64)->i64 { return adjust(v); }
        pub extern "C" fn answer()->i64 { return base(41); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("helper.c"),
        "
        int helper(void) { return 1; }
        int64_t adjust(int64_t x) { return x + helper(); }
    ",
    )
    .unwrap();
    ok(xeno(dir).args([
        "build",
        "api.xeno",
        "--emit",
        "shared",
        "--allow-ffi",
        "--link",
        "helper.c",
    ]));
    let library = ".xeno/libapi.so";
    assert_eq!(exports(dir, library), "answer\nbase\n");
    fs::write(
        dir.join("main.c"),
        "
        #include <stdint.h>
        int64_t answer(void);
        int64_t base(int64_t x) { return 0; }
        int helper(void) { return 2; }
        int main(void) { return answer() != 42; }
    ",
    )
    .unwrap();
    ok(cc(dir).args([
        "-rdynamic",
        "main.c",
        library,
        "-Wl,-rpath,$ORIGIN/.xeno",
        "-o",
        "client",
    ]));
    ok(&mut Command::new(dir.join("client")));
}

fn fails(cmd: &mut Command, message: &str) {
    let output = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{cmd:?}: {stderr}");
    assert!(stderr.contains(message), "{cmd:?}: {stderr}");
}

#[test]
fn bad_library_names_and_missing_symbols_never_replace_an_existing_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    for path in ["lib$ORIGIN.so", "lib:foo.so", "lib\nx.so"] {
        fs::write(dir.join(path), b"old").unwrap();
        fails(
            xeno(dir).args(["build", "calc.xeno", "--emit", "shared", "-o", path]),
            "shared library name",
        );
        assert_eq!(fs::read(dir.join(path)).unwrap(), b"old");
    }
    let output = dir.join("libcalc.so");
    fs::write(&output, b"old").unwrap();
    fs::write(
        dir.join("calc.xeno"),
        r#"
        extern "C" fn missing_impl()->i64;
        pub extern "C" fn call()->i64 { return missing_impl(); }
    "#,
    )
    .unwrap();
    fs::write(dir.join("helper.c"), "void unrelated(void) { }").unwrap();
    let build = || {
        let mut cmd = xeno(dir);
        cmd.args(["build", "calc.xeno", "--emit", "shared", "-o", "libcalc.so"]);
        cmd
    };
    fails(&mut build(), "--allow-ffi");
    fails(build().arg("--allow-ffi"), "link input");
    fails(build().args(["--link", "helper.c"]), "--allow-ffi");
    for mode in ["--total", "--verified"] {
        fails(
            build().args([mode, "--allow-ffi", "--link", "helper.c"]),
            "cannot link external",
        );
    }
    fails(
        build().args(["--allow-ffi", "--link", "helper.c"]),
        "missing_impl",
    );
    assert_eq!(fs::read(output).unwrap(), b"old");
}

#[test]
fn entry_objects_keep_main_and_relocations_for_the_host_linker() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn answer(n:i64)->i64;
        fn main()->i64 { return answer(21); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("answer.c"),
        "#include <stdint.h>\nint64_t answer(int64_t n) { return n*2; }",
    )
    .unwrap();
    let args = ["build", "app.xeno", "--emit", "obj"];
    fails(xeno(dir).args(args), "--allow-ffi");
    ok(xeno(dir).args(args).arg("--allow-ffi"));
    let file = ".xeno/app.o";
    assert!(text(dir, "nm", &["--defined-only", file]).contains(" T main"));
    assert!(text(dir, "readelf", &["-rW", file]).contains("answer"));
    ok(cc(dir).args([file, "answer.c", "-o", "app"]));
    assert_eq!(ok(&mut Command::new(dir.join("app"))).stdout, b"42\n");
}

#[test]
fn standalone_link_builds_a_library_and_an_application_from_retained_objects() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn plus(x:i64,y:i64)->i64;
        fn main()->i64 { return plus(20,22); }
    "#,
    )
    .unwrap();
    ok(xeno(dir).args(["build", "calc.xeno", "--emit", "obj", "-o", "./-calc, 1.o"]));
    ok(xeno(dir).args(["build", "calc.xeno", "--emit", "header", "-o", "calc.h"]));
    ok(xeno(dir).args([
        "build",
        "app.xeno",
        "--emit",
        "obj",
        "--allow-ffi",
        "-o",
        "app.o",
    ]));
    ok(xeno(dir).args([
        "link",
        "--emit",
        "shared",
        "-o",
        "libcalc.so",
        "--",
        "-calc, 1.o",
    ]));
    assert_eq!(exports(dir, "libcalc.so"), "plus\n");
    run_client(dir, "libcalc.so");
    ok(xeno(dir).args([
        "link",
        "--emit",
        "exe",
        "app.o",
        "./-calc, 1.o",
        "-o",
        "app",
    ]));
    assert_eq!(ok(&mut Command::new(dir.join("app"))).stdout, b"42\n");
}

#[test]
fn standalone_protects_sources_manifests_proofs_and_link_inputs_including_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("impl.c"), "int main(void) { return 0; }").unwrap();
    ok(cc(dir).args(["-c", "impl.c", "-o", "main.o"]));
    let link = |file: &str| {
        let mut cmd = xeno(dir);
        cmd.args(["link", "--emit", "exe", "main.o", "-o", file]);
        cmd
    };
    for file in [
        "Xeno.toml",
        "Xeno.lock",
        "app.xeno",
        "Vela.toml",
        "Vela.lock",
        "app.vela",
        "proof.lean",
    ] {
        fs::write(dir.join(file), b"old").unwrap();
        fails(&mut link(file), "refusing to overwrite");
        assert_eq!(fs::read(dir.join(file)).unwrap(), b"old");
    }
    let object = fs::read(dir.join("main.o")).unwrap();
    std::os::unix::fs::symlink("main.o", dir.join("alias")).unwrap();
    fails(&mut link("alias"), "refusing to overwrite");
    fs::hard_link(dir.join("main.o"), dir.join("hardlink")).unwrap();
    for file in ["main.o", "hardlink"] {
        fails(&mut link(file), "cannot overwrite a link input");
        assert_eq!(fs::read(dir.join(file)).unwrap(), object);
    }
    for flag in [
        "--verified",
        "--total",
        "--proof",
        "--allow-ffi",
        "--release",
        "--lib",
        "-shared",
        "-o",
        "--emit",
    ] {
        fails(link("app").arg(flag), "unexpected link option");
    }
    fails(
        xeno(dir).args(["link", "--emit", "shared", "-o", "app"]),
        "at least one input",
    );
    assert!(!dir.join("app").exists());
}

fn run_isolated(path: &Path) -> Vec<u8> {
    ok(Command::new(path)
        .current_dir("/")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD"))
    .stdout
}

#[test]
fn shared_inputs_are_bound_by_soname_with_a_relocatable_runpath() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("bundle/bin")).unwrap();
    fs::create_dir_all(dir.join("bundle/libs, x")).unwrap();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn plus(x:i64,y:i64)->i64;
        fn main()->i64 { return plus(13,29); }
    "#,
    )
    .unwrap();
    let library = "bundle/libs, x/libca, lc.so.3";
    ok(xeno(dir).args(["build", "calc.xeno", "--emit", "shared", "-o", library]));
    ok(xeno(dir).args([
        "build",
        "app.xeno",
        "--release",
        "--allow-ffi",
        "--link",
        library,
        "-o",
        "bundle/bin/app",
    ]));
    let info = dynamic(dir, "bundle/bin/app");
    assert!(
        info.contains("(NEEDED)") && info.contains("[libca, lc.so.3]"),
        "{info}"
    );
    assert!(
        info.contains("(RUNPATH)") && info.contains("[$ORIGIN/../libs, x]"),
        "{info}"
    );
    assert!(!info.contains(dir.to_str().unwrap()), "{info}");
    fs::rename(dir.join("bundle"), dir.join("moved")).unwrap();
    assert_eq!(run_isolated(&dir.join("moved/bin/app")), b"42\n");
}

fn c_library(dir: &Path, file: &str, source: &str, soname: Option<&str>) {
    fs::write(dir.join("host.c"), source).unwrap();
    let mut compiler = cc(dir);
    if let Some(name) = soname {
        compiler.arg("-Xlinker").arg(format!("--soname={name}"));
    }
    ok(compiler.args(["-shared", "-fPIC", "host.c", "-o", file]));
}

#[test]
fn an_anonymous_c_dependency_is_relocatable_through_an_intermediate_xeno_library() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("bundle/plugin")).unwrap();
    fs::create_dir_all(dir.join("bundle/c lib")).unwrap();
    let helper = "bundle/c lib/-inc, c.so";
    c_library(
        dir,
        helper,
        "#include <stdint.h>\nint64_t bump(int64_t n) { return n+1; }",
        None,
    );
    assert!(!dynamic(dir, helper).contains("(SONAME)"));
    fs::write(
        dir.join("api.xeno"),
        r#"
        extern "C" fn bump(n:i64)->i64;
        pub extern "C" fn answer()->i64 { return bump(41); }
    "#,
    )
    .unwrap();
    let lib = "bundle/plugin/libapi.so";
    ok(xeno(dir)
        .args([
            "build",
            "api.xeno",
            "--emit",
            "shared",
            "--allow-ffi",
            "--link",
        ])
        .arg(dir.join(helper))
        .args(["-o", lib]));
    let info = dynamic(dir, lib);
    assert!(
        info.contains("[-inc, c.so]") && info.contains("[$ORIGIN/../c lib]"),
        "{info}"
    );
    assert!(!info.contains(dir.to_str().unwrap()), "{info}");
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn answer()->i64;
        fn main()->i64 { return answer(); }
    "#,
    )
    .unwrap();
    ok(xeno(dir).args([
        "build",
        "app.xeno",
        "--emit",
        "obj",
        "--allow-ffi",
        "-o",
        "app.o",
    ]));
    ok(xeno(dir).args(["link", "--emit", "exe", "app.o", lib, "-o", "bundle/app"]));
    let info = dynamic(dir, "bundle/app");
    assert!(
        info.contains("[libapi.so]") && info.contains("[$ORIGIN/plugin]"),
        "{info}"
    );
    assert!(
        !info.contains("c lib") && !info.contains("inc, c.so"),
        "{info}"
    );
    fs::rename(dir.join("bundle"), dir.join("moved")).unwrap();
    assert_eq!(run_isolated(&dir.join("moved/app")), b"42\n");
}

#[test]
fn declared_soname_must_resolve_to_the_selected_library_in_its_own_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("client.c"),
        "int answer(void); int main(void) { return answer() != 42; }",
    )
    .unwrap();
    let args = [
        "link",
        "--emit",
        "exe",
        "client.c",
        "liba.so.3.4",
        "-o",
        "app",
    ];
    let file = "liba.so.3.4";
    let source = "int answer(void) { return 42; }";
    for bad in [
        "$ORIGIN/liba.so",
        "../liba.so",
        "/tmp/liba.so",
        "liba:foo.so",
        "liba.so.3",
    ] {
        c_library(dir, file, source, Some(bad));
        fails(xeno(dir).args(args), "SONAME");
        assert!(!dir.join("app").exists());
    }
    c_library(dir, "liba.so.3", "int answer(void) { return 0; }", None);
    fails(xeno(dir).args(args), "SONAME");
    fs::remove_file(dir.join("liba.so.3")).unwrap();
    std::os::unix::fs::symlink(file, dir.join("liba.so.3")).unwrap();
    ok(xeno(dir).args(args));
    let info = dynamic(dir, "app");
    assert!(
        info.contains("[liba.so.3]") && info.contains("[$ORIGIN]"),
        "{info}"
    );
    run_isolated(&dir.join("app"));
}

#[test]
fn colliding_library_names_and_first_directory_shadowing_are_refused() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for sub in ["a", "b"] {
        fs::create_dir(dir.join(sub)).unwrap();
    }
    fs::write(dir.join("client.c"), "int main(void) { return 0; }").unwrap();
    let link = || {
        let mut command = xeno(dir);
        command.args(["link", "--emit", "exe", "client.c", "-o", "app"]);
        command
    };
    let first = "a/libpart.so";
    let second = "b/libpart.so";
    c_library(dir, first, "int a(void) {return 1;}", Some("libpart.so"));
    c_library(dir, second, "int b(void) {return 2;}", Some("libpart.so"));
    fails(link().args([first, second]), "conflicting shared library");
    fails(
        xeno(dir).args([
            "link",
            "--emit",
            "shared",
            "client.c",
            first,
            "-o",
            "libpart.so",
        ]),
        "conflicting shared library",
    );
    c_library(dir, "b/libother.so", "int both(void) {return 3;}", None);
    c_library(dir, "a/libother.so", "int both(void) {return 4;}", None);
    fails(link().args([first, "b/libother.so"]), "shadowed");
    assert!(!dir.join("app").exists());
    fs::remove_file(dir.join("a/libother.so")).unwrap();
    ok(link().args([first, "b/libother.so"]));
    let info = dynamic(dir, "app");
    assert!(info.contains("[$ORIGIN/a:$ORIGIN/b]"), "{info}");
    run_isolated(&dir.join("app"));
}

#[test]
fn duplicate_dynamic_symbol_providers_cannot_silently_change_a_call_target() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    c_library(dir, "liba.so", "int answer(void) { return 1; }", None);
    c_library(dir, "libb.so", "int answer(void) { return 2; }", None);
    fs::write(
        dir.join("client.c"),
        "int answer(void); int main(void) { return answer(); }",
    )
    .unwrap();
    fs::write(dir.join("app"), b"keep").unwrap();
    fails(
        xeno(dir).args([
            "link", "--emit", "exe", "client.c", "liba.so", "libb.so", "-o", "app",
        ]),
        "conflicting dynamic symbol 'answer'",
    );
    assert_eq!(fs::read(dir.join("app")).unwrap(), b"keep");
    fs::write(
        dir.join("api.xeno"),
        r#"pub extern "C" fn answer()->i32 { return i32(42); }"#,
    )
    .unwrap();
    fails(
        xeno(dir).args([
            "build",
            "api.xeno",
            "--emit",
            "shared",
            "--allow-ffi",
            "--link",
            "liba.so",
            "-o",
            "libapi.so",
        ]),
        "conflicting dynamic symbol 'answer'",
    );
    assert!(!dir.join("libapi.so").exists());
}

#[test]
fn a_broken_dependency_cannot_defer_missing_symbols_to_a_library_client() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    c_library(
        dir,
        "libbroken.so",
        "int unknown_impl(void); int dep(void) { return unknown_impl(); }",
        None,
    );
    fs::write(
        dir.join("outer.c"),
        "int dep(void); int outer(void) { return dep(); }",
    )
    .unwrap();
    fails(
        xeno(dir).args([
            "link",
            "--emit",
            "shared",
            "outer.c",
            "libbroken.so",
            "-o",
            "libouter.so",
        ]),
        "unknown_impl",
    );
    assert!(!dir.join("libouter.so").exists());
}

#[test]
fn ambient_paths_cannot_silently_become_loader_search_directories() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    fs::write(dir.join("main.c"), "int main(void) { return 0; }").unwrap();
    for args in [
        &["build", "calc.xeno", "--emit", "shared", "-o", "libapi.so"][..],
        &["link", "--emit", "exe", "main.c", "-o", "app"],
    ] {
        ok(xeno(dir).env("LD_RUN_PATH", "/rejected").args(args));
        let info = dynamic(dir, args.last().unwrap());
        assert!(!info.contains("/rejected"), "{info}");
    }
}

fn symbol_bytes(dir: &Path, binary: &str, symbol: &str) -> Vec<u8> {
    let dump = text(
        dir,
        "objdump",
        &[
            "-d",
            "--insn-width=16",
            &format!("--disassemble={symbol}"),
            binary,
        ],
    );
    dump.lines()
        .filter_map(|line| line.split('\t').nth(1))
        .flat_map(str::split_whitespace)
        .map(|hex| u8::from_str_radix(hex, 16).unwrap())
        .collect()
}

#[test]
fn certified_objects_link_unchanged_in_this_example_but_the_final_library_is_not_certified() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("inc.xeno"),
        include_str!("../proof/examples/successor.xeno"),
    )
    .unwrap();
    fs::write(
        dir.join("inc.lean"),
        include_str!("../proof/examples/successor.lean"),
    )
    .unwrap();
    ok(xeno(dir).args([
        "build",
        "inc.xeno",
        "--emit",
        "certified-obj",
        "--proof",
        "inc.lean",
        "-o",
        "inc.o",
    ]));
    let certified = fs::read(dir.join("inc.o")).unwrap();
    ok(xeno(dir).args(["link", "--emit", "shared", "inc.o", "-o", "libinc.so"]));
    let code = symbol_bytes(dir, "inc.o", "successor");
    assert!(code.len() > 20);
    assert_eq!(symbol_bytes(dir, "libinc.so", "successor"), code);
    assert_eq!(fs::read(dir.join("inc.o")).unwrap(), certified);
    fails(
        xeno(dir).args([
            "verify",
            "inc.xeno",
            "--object",
            "libinc.so",
            "--proof",
            "inc.lean",
        ]),
        "certified object mismatch",
    );
    fs::write(
        dir.join("probe.c"),
        "
        #include <stdint.h>
        int64_t successor(int64_t);
        int main(void) {
            return successor(INT64_MIN) != INT64_MIN + 1 ||
                   successor(41) != 42 || successor(INT64_MAX - 1) != INT64_MAX;
        }
    ",
    )
    .unwrap();
    ok(xeno(dir).args([
        "link",
        "--emit",
        "exe",
        "probe.c",
        "libinc.so",
        "-o",
        "probe",
    ]));
    run_isolated(&dir.join("probe"));
}

#[test]
fn validate_elf_metadata_before_publishing_even_if_the_linker_exits_successfully() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("calc.xeno"), ADD).unwrap();
    fs::write(dir.join("libcalc.so"), b"old").unwrap();
    let driver = dir.join("cc-wrapper");
    fs::write(
        &driver,
        r#"#!/bin/sh
case " $* " in
    *" -c "*) exec cc "$@" ;;
    *) exec cc "$@" "$OVERRIDE" ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    for (override_flag, expected) in [
        ("-Wl,-soname,wrong.so", "SONAME"),
        ("-Wl,-rpath,/rejected", "RUNPATH"),
    ] {
        fails(
            xeno(dir)
                .env("CC", &driver)
                .env("OVERRIDE", override_flag)
                .args(["build", "calc.xeno", "--emit", "shared", "-o", "libcalc.so"]),
            expected,
        );
        assert_eq!(fs::read(dir.join("libcalc.so")).unwrap(), b"old");
    }
}
