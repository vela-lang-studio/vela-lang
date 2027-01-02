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
    let mut fake = fs::read(dir.join("same.o")).unwrap();
    fake[18] = 183;
    fs::write(dir.join("other.o"), fake).unwrap();
    fails(create().arg("other.o"), "relocatable");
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
