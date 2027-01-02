#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
#[path = "support/linking.rs"]
mod support;
use support::*;

#[test]
fn a_project_archive_has_an_index_and_can_be_consumed_by_c() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(xeno(dir).args(["init", "calc"]));
    fs::write(
        dir.join("calc/src/lib.xeno"),
        include_str!("../examples/ffi/math.xeno"),
    )
    .unwrap();
    ok(xeno(dir).args(["build", "calc", "--lib", "--emit", "static"]));
    let archive = "calc/.xeno/libcalc.a";
    let bytes = fs::read(dir.join(archive)).unwrap();
    assert!(bytes.starts_with(b"!<arch>\n"));
    assert_eq!(text(dir, "ar", &["t", archive]), "program.o\n");
    assert!(text(dir, "nm", &["-s", archive]).contains("v_add in program.o"));
    ok(xeno(dir).args([
        "build",
        "calc",
        "--lib",
        "--emit",
        "header",
        "-o",
        "xeno_math.h",
    ]));
    fs::write(
        dir.join("caller.c"),
        include_str!("../examples/ffi/caller.c"),
    )
    .unwrap();
    ok(cc(dir).args(["-std=c11", "caller.c", archive, "-o", "call"]));
    fs::remove_file(dir.join(archive)).unwrap();
    assert_eq!(run_isolated(&dir.join("call")), b"42\n");
    fails(
        xeno(dir).args(["build", "calc", "--emit", "static"]),
        "export",
    );
}

#[test]
fn standalone_archives_preserve_member_order_bytes_and_lazy_extraction() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let members = ["plus.o", "-long, unused member name.o", "helper.o"];
    for (name, source) in members.into_iter().zip([
        "int adjust(int); int plus(int x,int y) { return adjust(x)+y; }",
        "int missing(void); int unused(void) {return missing();}",
        "int adjust(int x) {return x+1;}",
    ]) {
        fs::write(dir.join("unit.c"), source).unwrap();
        ok(cc(dir).args(["-fPIC", "-c", "unit.c", "-o", name]));
    }
    let archive = "libops.a";
    let create = || {
        let mut cmd = xeno(dir);
        cmd.args(["link", "--emit", "static", "-o", archive, "--"])
            .args(members);
        cmd
    };
    ok(&mut create());
    let bytes = fs::read(dir.join(archive)).unwrap();
    assert_eq!(text(dir, "ar", &["t", archive]), members.join("\n") + "\n");
    let index = text(dir, "nm", &["-s", archive]);
    for (name, symbol) in members.into_iter().zip(["plus", "unused", "adjust"]) {
        assert!(index.contains(&format!("{symbol} in {name}")), "{index}");
        assert_eq!(
            ok(std::process::Command::new("ar")
                .current_dir(dir)
                .args(["p", archive])
                .arg(format!("./{name}")))
            .stdout,
            fs::read(dir.join(name)).unwrap()
        );
        std::fs::File::open(dir.join(name))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
    }
    ok(&mut create());
    assert_eq!(bytes, fs::read(dir.join(archive)).unwrap());
    for name in members {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::write(
        dir.join("client.c"),
        "int plus(int,int); int main(void) {return plus(20,21) != 42;}",
    )
    .unwrap();
    ok(xeno(dir).args(["link", "--emit", "exe", "client.c", archive, "-o", "client"]));
    run_isolated(&dir.join("client"));
    let symbols = text(dir, "nm", &["client"]);
    assert!(!symbols.contains(" unused") && !symbols.contains(" missing"));
}

#[test]
fn only_regular_elf_objects_with_unique_member_names_may_be_archived() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("a.c"), "int a(void) {return 1;}").unwrap();
    fs::write(dir.join("bad.o"), "plain text").unwrap();
    fs::write(dir.join("libold.a"), "keep").unwrap();
    fs::create_dir(dir.join("other")).unwrap();
    ok(cc(dir).args(["-fPIC", "-c", "a.c", "-o", "same.o"]));
    fs::copy(dir.join("same.o"), dir.join("other/same.o")).unwrap();
    ok(cc(dir).args(["-shared", "same.o", "-o", "shared.o"]));
    let create = || {
        let mut cmd = xeno(dir);
        cmd.args(["link", "--emit", "static", "-o", "libold.a"]);
        cmd
    };
    fails(
        create().args(["same.o", "other/same.o"]),
        "duplicate archive member",
    );
    fails(create().arg("a.c"), "relocatable");
    fails(create().arg("bad.o"), "relocatable");
    fails(create().arg("shared.o"), "relocatable");
    fails(create().arg("libold.a"), "cannot overwrite");
    // Machine, object class, byte order, OS ABI, ABI version and ELF version.
    for (offset, value) in [(18, 183), (4, 1), (5, 2), (7, 9), (8, 1), (20, 0), (52, 52)] {
        let mut fake = fs::read(dir.join("same.o")).unwrap();
        fake[offset] = value;
        fs::write(dir.join("other.o"), fake).unwrap();
        fails(create().arg("other.o"), "relocatable");
    }
    fs::copy(dir.join("same.o"), dir.join("bad\nname.o")).unwrap();
    fails(create().arg("bad\nname.o"), "archive member name");
    assert_eq!(fs::read(dir.join("libold.a")).unwrap(), b"keep");
}

#[test]
fn a_broken_archiver_must_not_replace_a_previous_output() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("a.c"), "int a(void) { return 42; }").unwrap();
    fs::write(dir.join("b.c"), "int b(void) { return 1; }").unwrap();
    for letter in ["a", "b"] {
        ok(cc(dir)
            .arg("-c")
            .arg(format!("{letter}.c"))
            .arg("-o")
            .arg(format!("{letter}.o")));
    }
    let driver = dir.join("bad-ar");
    fs::write(
        &driver,
        r#"#!/bin/sh
case "$FAULT" in
  noindex) exec ar rcSD "$2" "$3" "$4" ;;
  thin) exec ar rcsDT "$2" "$3" "$4" ;;
  reordered) exec ar rcsD "$2" "$4" "$3" ;;
  truncated) printf 'broken' > "$2" ;;
  symlink) ln -s "$3" "$2" ;;
  *) exit 8 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("old.a"), b"keep").unwrap();
    for (fault, reason) in [
        ("noindex", "archive index"),
        ("thin", "regular archive"),
        ("reordered", "archive members"),
        ("truncated", "regular archive"),
        ("symlink", "regular artifact"),
        ("error", "archiver"),
    ] {
        fails(
            xeno(dir)
                .env("AR", &driver)
                .env("FAULT", fault)
                .args(["link", "--emit", "static", "a.o", "b.o", "-o", "old.a"]),
            reason,
        );
        assert_eq!(fs::read(dir.join("old.a")).unwrap(), b"keep");
    }
}

#[test]
fn archive_members_cannot_provide_ambiguous_symbol_definitions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (name, value) in [("one", 1), ("two", 2)] {
        fs::write(
            dir.join("api.c"),
            format!("int different(void) {{ return {value}; }}"),
        )
        .unwrap();
        ok(cc(dir).args(["-c", "api.c", "-o"]).arg(format!("{name}.o")));
    }
    fails(
        xeno(dir).args([
            "link",
            "--emit",
            "static",
            "one.o",
            "two.o",
            "-o",
            "ambiguous.a",
        ]),
        "duplicate strong archive symbol 'different'",
    );
    assert!(!dir.join("ambiguous.a").exists());
}

#[test]
fn final_links_resolve_archived_xeno_imports_for_c_xeno_and_shared_clients() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("score.xeno"),
        r#"
        extern "C" fn bonus(n:i64)->i64;
        pub extern "C" fn score(n:i64)->i64 { return bonus(n) + 1; }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn score(n:i64)->i64;
        fn main()->i64 { return score(40); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("api.xeno"),
        r#"
        extern "C" fn score(n:i64)->i64;
        pub extern "C" fn answer()->i64 { return score(40); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("host.c"),
        "#include <stdint.h>\nint64_t bonus(int64_t n) {return n+1;}",
    )
    .unwrap();
    let args = ["build", "score.xeno", "--emit", "static"];
    fails(xeno(dir).args(args), "--allow-ffi");
    fails(
        xeno(dir)
            .args(args)
            .args(["--allow-ffi", "--link", "host.c"]),
        "--link requires",
    );
    fails(
        xeno(dir).args(args).args(["--allow-ffi", "--verified"]),
        "C import",
    );
    ok(xeno(dir).args(args).arg("--allow-ffi"));
    let library = ".xeno/libscore.a";
    assert!(text(dir, "nm", &["-u", library]).contains(" U bonus"));
    for (input, target, path) in [
        ("app.xeno", &["--release"][..], "app"),
        ("api.xeno", &["--emit", "shared"], "libapi.so"),
    ] {
        let compile = || {
            let mut cmd = xeno(dir);
            cmd.args(["build", input]).args(target).args([
                "--allow-ffi",
                "--link",
                library,
                "-o",
                path,
            ]);
            cmd
        };
        fails(&mut compile(), "bonus");
        assert!(!dir.join(path).exists());
        ok(compile().args(["--link", "host.c"]));
    }
    assert_eq!(run_isolated(&dir.join("app")), b"42\n");
    assert_eq!(
        text(
            dir,
            "nm",
            &["-D", "--defined-only", "--format=just-symbols", "libapi.so"]
        ),
        "answer\n"
    );
    fs::write(
        dir.join("client.c"),
        "#include <stdint.h>\nint64_t answer(void); int main(void) { return answer() != 42; }",
    )
    .unwrap();
    ok(xeno(dir).args([
        "link",
        "--emit",
        "exe",
        "client.c",
        "libapi.so",
        "-o",
        "client",
    ]));
    run_isolated(&dir.join("client"));
}

#[test]
fn verified_archives_are_reproducible_without_claiming_to_verify_unrelated_members() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let first = "libfirst.a";
    let second = "space, dir/libother.a";
    fs::create_dir(dir.join("space, dir")).unwrap();
    fs::write(
        dir.join("identity.xeno"),
        r#"
        pub extern "C" fn identity(n:i64)->i64 ensures result == n; { return n; }
    "#,
    )
    .unwrap();
    for file in [first, second] {
        ok(xeno(dir).args([
            "build",
            "identity.xeno",
            "--total",
            "--emit",
            "static",
            "-o",
            file,
        ]));
    }
    let before = fs::read(dir.join(first)).unwrap();
    assert_eq!(before, fs::read(dir.join(second)).unwrap());
    fs::write(
        dir.join("identity.xeno"),
        r#"
        pub extern "C" fn identity(n:i64)->i64 ensures result > n; { return n; }
    "#,
    )
    .unwrap();
    fails(
        xeno(dir).args([
            "build",
            "identity.xeno",
            "--verified",
            "--emit",
            "static",
            "-o",
            first,
        ]),
        "counterexample",
    );
    assert_eq!(fs::read(dir.join(first)).unwrap(), before);
    fails(
        xeno(dir).args(["link", "--emit", "static", "--verified", "-o", first, "x.o"]),
        "unexpected link option",
    );
    fails(
        xeno(dir).args(["verify", "identity.xeno", "--object", first]),
        "certified object mismatch",
    );
}

#[test]
fn archive_only_shared_links_include_the_static_library_definitions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("math.xeno"),
        include_str!("../examples/ffi/math.xeno"),
    )
    .unwrap();
    ok(xeno(dir).args(["build", "math.xeno", "--emit", "static", "-o", "libmath.a"]));
    ok(xeno(dir).args(["link", "--emit", "shared", "libmath.a", "-o", "libmath.so"]));
    assert_eq!(
        text(
            dir,
            "nm",
            &[
                "-D",
                "--defined-only",
                "--format=just-symbols",
                "libmath.so"
            ]
        ),
        "v_add\n"
    );
    fs::remove_file(dir.join("libmath.a")).unwrap();
    ok(xeno(dir).args([
        "build",
        "math.xeno",
        "--emit",
        "header",
        "-o",
        "xeno_math.h",
    ]));
    fs::write(
        dir.join("caller.c"),
        include_str!("../examples/ffi/caller.c"),
    )
    .unwrap();
    ok(xeno(dir).args([
        "link",
        "--emit",
        "exe",
        "caller.c",
        "libmath.so",
        "-o",
        "call",
    ]));
    assert_eq!(run_isolated(&dir.join("call")), b"42\n");
}

#[test]
fn archive_roots_require_exports_and_may_share_a_dynamic_dependency() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(std::process::Command::new("ar")
        .current_dir(dir)
        .args(["rcsD", "empty.a"]));
    fs::write(dir.join("libcombo.so"), b"old").unwrap();
    let combine = || {
        let mut cmd = xeno(dir);
        cmd.args(["link", "--emit", "shared", "-o", "libcombo.so"]);
        cmd
    };
    fails(combine().arg("empty.a"), "no exported");
    assert_eq!(fs::read(dir.join("libcombo.so")).unwrap(), b"old");
    for (name, offset) in [("left", 1), ("right", 2)] {
        fs::write(
            dir.join("part.c"),
            format!("int boost(int); int {name}(int n) {{return boost(n)+{offset};}}"),
        )
        .unwrap();
        ok(cc(dir)
            .args(["-fPIC", "-c", "part.c", "-o"])
            .arg(format!("{name}.o")));
        ok(xeno(dir)
            .args(["link", "--emit", "static", "-o"])
            .arg(format!("{name}.a"))
            .arg(format!("{name}.o")));
    }
    fails(combine().args(["left.a", "right.a"]), "boost");
    fs::write(dir.join("boost.c"), "int boost(int n) {return n+20;}").unwrap();
    ok(xeno(dir).args(["link", "--emit", "shared", "boost.c", "-o", "libboost.so"]));
    ok(combine().args(["left.a", "libboost.so", "right.a"]));
    assert!(text(dir, "readelf", &["-dW", "libcombo.so"]).contains("[libboost.so]"));
    assert_eq!(
        text(
            dir,
            "nm",
            &[
                "-D",
                "--defined-only",
                "--format=just-symbols",
                "libcombo.so"
            ]
        ),
        "left\nright\n"
    );
    fs::write(
        dir.join("call.c"),
        "int left(int); int right(int); int main(void) { return left(21)!=42 || right(20)!=42; }",
    )
    .unwrap();
    ok(xeno(dir).args([
        "link",
        "--emit",
        "exe",
        "call.c",
        "libcombo.so",
        "-o",
        "call",
    ]));
    run_isolated(&dir.join("call"));
}
