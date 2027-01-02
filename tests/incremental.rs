#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use xeno::project::{LockMode, resolve};

fn package(root: &Path, name: &str, deps: &str, src: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(
        path.join("Xeno.toml"),
        format!("[package]\nname='{name}'\nversion='1.0.0'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    let file = if name == "app" { "main" } else { "lib" };
    fs::write(path.join(format!("src/{file}.xeno")), src).unwrap();
}

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xeno"));
    command
        .current_dir(root)
        .env("XENO_CACHE_DIR", root.join("cache"))
        .args(["build", "app"]);
    command
}

fn build(root: &Path, compiled: usize, reused: usize) -> Output {
    let output = command(root).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let report = format!("ELF packages compiled={compiled} reused={reused}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(&report),
        "{output:?}"
    );
    let file = root.join("app/.xeno/app");
    let project = resolve(&root.join("app/Xeno.toml"), LockMode::Locked).unwrap();
    let clean = project.compile().unwrap().emit_elf().unwrap();
    assert_eq!(fs::read(&file).unwrap(), clean);
    Command::new(file).output().unwrap()
}

#[test]
fn editing_a_shared_library_reuses_both_callers_and_the_application() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "shared", "", "pub fn base() -> i64 { return 21; }");
    for name in ["left", "right"] {
        package(
            root,
            name,
            "shared={path='../shared'}",
            "pub fn value() -> i64 { return shared::base(); }",
        );
    }
    package(
        root,
        "app",
        "left={path='../left'}\nright={path='../right'}",
        "fn main() -> i64 { return left::value() + right::value(); }",
    );
    assert_eq!(build(root, 4, 0).stdout, b"42\n");
    package(root, "shared", "", "pub fn base() -> i64 { return 22; }");
    assert_eq!(build(root, 1, 3).stdout, b"44\n");
}

#[test]
fn a_changed_layout_relocates_calls_runtime_branches_and_source_positions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = "pub fn value()->i64 { return 1; }";
    let second = "fn other()->i64 { return 10; } pub fn value()->i64 { return other() - 10; }";
    let app = "fn main()->i64 { return 42 / lib::value(); }";
    package(root, "lib", "", first);
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(root, "lib", "", second);
    let output = build(root, 1, 1);
    assert_eq!(output.status.code(), Some(1));
    let position = second.len() + 1 + app.find('/').unwrap();
    assert_eq!(
        output.stderr,
        format!("error at byte {position}: division by zero\n").as_bytes()
    );
}

#[test]
fn changing_the_selected_standard_library_functions_moves_literals_and_runtime_calls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "lib",
        "",
        r#"pub fn value()->i64 { io::print("old"); return math::abs(-42); }"#,
    );
    let app = r#"fn main() -> i64 {
        io::print("前\0");
        let mut v = vec::new();
        vec::push(&mut v, lib::value());
        io::print("!");
        return math::min(vec::pop(&mut v), 100);
    }"#;
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, "前\0old!42\n".as_bytes());
    package(
        root,
        "lib",
        "",
        r#"pub fn value()->i64 { io::print("new value"); return mem::align_up(33, 8); }"#,
    );
    assert_eq!(build(root, 1, 1).stdout, "前\0new value!40\n".as_bytes());
}

#[test]
fn projects_require_explicit_trust_for_c_imports_before_elf_codegen() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "",
        r#"extern "C" fn add(); fn main() { add(); return; }"#,
    );
    let out = command(root).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--allow-ffi"),
        "{out:?}"
    );
    let out = command(root).arg("--allow-ffi").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("C ABI"),
        "{out:?}"
    );
}

#[test]
fn an_unchanged_import_signature_reuses_previously_checked_function_bodies() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn answer()->i64 { return 42; }");
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { return call(); } fn call()->i64 { return lib::answer(); }",
    );
    let initial = command(root).output().unwrap();
    assert!(initial.status.success(), "{initial:?}");
    assert!(
        String::from_utf8_lossy(&initial.stderr).contains("checked_functions=3"),
        "{initial:?}"
    );
    package(root, "lib", "", "pub fn answer()->i64 { return 43; }");
    let edited = command(root).arg("--locked").output().unwrap();
    assert!(edited.status.success(), "{edited:?}");
    assert!(
        String::from_utf8_lossy(&edited.stderr).contains("checked_functions=1"),
        "{edited:?}"
    );
    let output = Command::new(root.join("app/.xeno/app")).output().unwrap();
    assert_eq!(output.stdout, b"43\n");
}

#[test]
fn changed_bindings_and_ownership_cannot_reuse_previously_valid_callers() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let original = "pub fn answer()->i64 { return 42; }";
    package(root, "lib", "", original);
    let main = "fn unused(){ let x = lib::answer(); let y = x; let z = x; return; } fn main()->i64 { return 7; }";
    package(root, "app", "lib={path='../lib'}", main);
    assert_eq!(build(root, 2, 0).stdout, b"7\n");
    let published = root.join("app/.xeno/app");
    let previous = fs::read(&published).unwrap();
    for (library, error) in [
        (
            "pub fn renamed()->i64 { return 42; }",
            "unknown function 'lib::answer'",
        ),
        (
            "fn answer()->i64 { return 42; }",
            "'lib::answer' is private",
        ),
        (
            "pub fn answer(x:i64)->i64 { return x; }",
            "expects 1 arguments",
        ),
        (
            "pub fn answer()->Vec<i64> { return vec::new(); }",
            "use of moved vector 'x'",
        ),
    ] {
        package(root, "lib", "", library);
        let out = command(root).arg("--locked").output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(
            diagnostic.contains("app/src/main.xeno:1:") && diagnostic.contains(error),
            "{out:?}"
        );
        assert_eq!(fs::read(&published).unwrap(), previous);
    }
    package(root, "lib", "", original);
    package(root, "app", "", main);
    let out = command(root).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("not a direct dependency"),
        "{out:?}"
    );
    assert_eq!(fs::read(&published).unwrap(), previous);
}

#[test]
fn writable_package_code_is_discarded_even_if_its_bytes_match() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { return lib::x(); }",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    for file in fs::read_dir(root.join("cache")).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o666)).unwrap();
        }
    }
    package(root, "lib", "", "pub fn x()->i64 { return 43; }");
    assert_eq!(build(root, 2, 0).stdout, b"43\n");
}

#[test]
fn a_damaged_or_symlinked_fragment_cannot_supply_machine_code() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let app = "fn main()->i64 { return lib::x(); }";
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    let fragments = || {
        fs::read_dir(root.join("cache"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    for path in fragments() {
        fs::write(path, b"truncated").unwrap();
    }
    package(root, "lib", "", "pub fn x()->i64 { return 43; }");
    assert_eq!(build(root, 2, 0).stdout, b"43\n");
    package(root, "lib", "", "pub fn x()->i64 { return 44; }");
    assert_eq!(build(root, 1, 1).stdout, b"44\n");
    let links = fragments();
    let other = root.join("untouched");
    fs::write(&other, b"keep").unwrap();
    for path in &links {
        fs::remove_file(path).unwrap();
        std::os::unix::fs::symlink(&other, path).unwrap();
    }
    package(root, "lib", "", "pub fn x()->i64 { return 45; }");
    assert_eq!(build(root, 2, 0).stdout, b"45\n");
    assert_eq!(fs::read(other).unwrap(), b"keep");
    assert!(links.iter().all(|p| p.is_symlink()));
}

#[test]
fn changing_a_return_type_rechecks_its_callers_even_for_an_identical_width() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn value()->i8 { return i8(-1); }");
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { return i64(lib::value() >> 1); }",
    );
    assert_eq!(build(root, 2, 0).stdout, b"-1\n");
    package(root, "lib", "", "pub fn value()->u8 { return u8(255); }");
    assert_eq!(build(root, 2, 0).stdout, b"127\n");
    package(root, "lib", "", "pub fn value()->u8 { return u8(8); }");
    assert_eq!(build(root, 1, 1).stdout, b"4\n");
}

#[test]
fn verification_still_checks_uncalled_bodies_after_partial_and_complete_cache_hits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    for (obligation, option, reason) in [
        (
            "fn unused()->i64 ensures result == 1; { return 0; }",
            "--verified",
            "counterexample",
        ),
        (
            "fn unused(){ while true decreases 1; {} return; }",
            "--total",
            "loop decrease",
        ),
    ] {
        let app = format!("{obligation} fn main()->i64 {{ return lib::x(); }}");
        package(root, "app", "lib={path='../lib'}", &app);
        let plain = command(root).output().unwrap();
        assert!(plain.status.success(), "{plain:?}");
        for extra in ["", "  "] {
            package(
                root,
                "lib",
                "",
                &format!("pub fn x()->i64 {{ return 42; }}{extra}"),
            );
            let path = root.join("app/.xeno/app");
            let before = fs::read(&path).unwrap();
            let out = command(root).arg("--locked").arg(option).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                err.contains(reason) && err.contains("app/src/main.xeno"),
                "{err}"
            );
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    }
}

#[test]
fn vendor_updates_relink_callers_and_locked_builds_check_the_current_checksum() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let vendor = |version: &str, answer: u8| {
        let path = root.join("app/vendor/lib").join(version);
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(
            path.join("Xeno.toml"),
            format!("[package]\nname='lib'\nversion='{version}'"),
        )
        .unwrap();
        fs::write(
            path.join("src/lib.xeno"),
            format!("pub fn x()->i64 {{ return {answer}; }}"),
        )
        .unwrap();
    };
    package(
        root,
        "app",
        "lib='^1.0'",
        "fn main()->i64 { return lib::x(); }",
    );
    vendor("1.0.0", 42);
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    vendor("1.1.0", 43);
    let locked = command(root).arg("--locked").output().unwrap();
    assert!(
        locked.status.success() && locked.stderr.starts_with(b"cached "),
        "{locked:?}"
    );
    let file = root.join("app/.xeno/app");
    assert_eq!(Command::new(&file).output().unwrap().stdout, b"42\n");
    resolve(&root.join("app/Xeno.toml"), LockMode::Update).unwrap();
    assert_eq!(build(root, 1, 1).stdout, b"43\n");
    vendor("1.1.0", 44);
    let invalid = command(root).arg("--locked").output().unwrap();
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("checksum mismatch"),
        "{invalid:?}"
    );
    assert_eq!(Command::new(file).output().unwrap().stdout, b"43\n");
}

#[test]
fn concurrent_builds_with_different_layouts_can_share_a_package_safely() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("cache");
    let mut builds = Vec::new();
    for i in 0..4 {
        let root = temp.path().join(format!("run{i}"));
        let lib = format!("{} pub fn x()->i64 {{ return {i}; }}", " ".repeat(i * 10));
        package(&root, "lib", "", &lib);
        package(
            &root,
            "app",
            "lib={path='../lib'}",
            r#"fn main()->i64 { io::print("answer "); return 42 + lib::x(); }"#,
        );
        let project = resolve(&root.join("app/Xeno.toml"), LockMode::Default).unwrap();
        let clean = project.compile().unwrap().emit_elf().unwrap();
        let child = command(&root)
            .arg("--locked")
            .env("XENO_CACHE_DIR", &cache)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        builds.push((root, clean, child));
    }
    for (i, (root, clean, child)) in builds.into_iter().enumerate() {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let file = root.join("app/.xeno/app");
        assert_eq!(fs::read(&file).unwrap(), clean);
        let run = Command::new(file).output().unwrap();
        assert_eq!(run.stdout, format!("answer {}\n", 42 + i).as_bytes());
    }
    package(temp.path(), "lib", "", "pub fn x()->i64 { return 5; }");
    package(
        temp.path(),
        "app",
        "lib={path='../lib'}",
        r#"fn main()->i64 { io::print("answer "); return 42 + lib::x(); }"#,
    );
    assert_eq!(build(temp.path(), 1, 1).stdout, b"answer 47\n");
}

#[test]
fn reused_vector_postconditions_and_checked_casts_track_the_new_offsets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let src = r#"fn make()->Vec<i64>
        ensures vec::len(&result) == 1;
        ensures vec::get(&result, 0) == 42;
    {
        let mut v = vec::new();
        vec::push(&mut v, i64(u8(lib::x())));
        return v;
    }
    fn main()->i64 { let values = make(); return vec::get(&values, 0); }"#;
    package(root, "app", "lib={path='../lib'}", src);
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    for (value, pos, reason) in [
        (256, "u8(", "integer overflow"),
        (5, "== 42", "postcondition"),
    ] {
        let lib = format!("// changed\npub fn x()->i64 {{ return {value}; }}");
        package(root, "lib", "", &lib);
        let out = build(root, 1, 1);
        let at = lib.len() + 1 + src.find(pos).unwrap();
        assert_eq!(out.status.code(), Some(1));
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(
            diagnostic.contains(&format!("error at byte {at}: {reason}")),
            "{out:?}"
        );
    }
}

#[test]
fn a_changed_public_layout_rechecks_callers_of_the_same_named_type() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = "pub struct Header { tag:i64, code:i64 }
        pub fn header()->Header {return Header{tag:1,code:42};}";
    package(root, "lib", "", lib);
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64{return lib::header().code;}",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(
        root,
        "lib",
        "",
        &lib.replace("tag:i64, code:i64", "code:i64, tag:i64"),
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
}

#[test]
fn changing_only_a_record_producer_body_still_reuses_its_consumer() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = "pub struct Status { code:i64 }
        pub fn status()->Status { return Status { code:42 }; }";
    package(root, "lib", "", lib);
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64{return lib::status().code;}",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(root, "lib", "", &lib.replace("code:42", "code:43"));
    assert_eq!(build(root, 1, 1).stdout, b"43\n");
}

#[test]
fn a_constructor_cannot_take_the_import_slot_of_a_removed_function() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = "pub struct T{x:i64} pub fn old()->i64{return 40;}";
    package(root, "lib", "", original);
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64{let p=lib::T{x:2};return lib::old()+p.x;}",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    let out = root.join("app/.xeno/app");
    let old = fs::read(&out).unwrap();
    package(
        root,
        "lib",
        "",
        &original.replace("old()", "T()").replace("40", "70"),
    );
    let result = command(root).output().unwrap();
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr).contains("unknown function 'lib::old'"),
        "{result:?}"
    );
    assert_eq!(fs::read(out).unwrap(), old);
}

#[test]
fn inline_arrays_invalidate_consumers_when_length_changes_within_padding() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = "pub struct Header { tag:u32, data:[u8;3] }
        pub fn packet()->Header { return Header {tag:u32(1), data:[u8(13);3]}; }";
    package(root, "lib", "", lib);
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 {
            let mut h=lib::packet();
            h.data[math::min(1, 3)]=u8(39);
            assert mem::size_of(lib::Header)==8;
            return h.data.len()+i64(h.data[1]);
        }",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    let hot = command(root).output().unwrap();
    assert!(
        hot.status.success() && hot.stderr.starts_with(b"cached "),
        "{hot:?}"
    );
    let longer = lib.replace(";3]", ";4]");
    package(root, "lib", "", &longer);
    assert_eq!(build(root, 2, 0).stdout, b"43\n");
    package(root, "lib", "", &longer.replace("u8(13)", "u8(14)"));
    assert_eq!(build(root, 1, 1).stdout, b"43\n");
}

#[test]
fn slice_element_types_invalidate_callers_even_when_descriptor_sizes_match() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let library = "pub fn word(data:&[u8])->i64 { return i64(bytes::load_u16_be(data)); }";
    package(root, "lib", "", library);
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { let a=[u8(3),u8(0),u8(42)];return lib::word(&a[1..]); }",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(root, "lib", "", &library.replace("_be", "_le"));
    assert_eq!(build(root, 1, 1).stdout, b"10752\n");
    let output = root.join("app/.xeno/app");
    let old = fs::read(&output).unwrap();
    for ty in ["u16", "i8"] {
        package(
            root,
            "lib",
            "",
            &format!("pub fn word(data:&[{ty}])->i64 {{ return i64(data[0]); }}"),
        );
        let result = command(root).output().unwrap();
        assert!(
            !result.status.success()
                && String::from_utf8_lossy(&result.stderr)
                    .contains(&format!("expected &[{ty}], found &[u8]")),
            "{result:?}"
        );
        assert_eq!(fs::read(&output).unwrap(), old);
    }
}

#[test]
fn a_change_to_exclusive_access_invalidates_callers_with_shared_views() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let shared = "pub fn pass(data:&[u8]) {assert data.len()>0;return;}";
    let exclusive = "pub fn pass(data:&mut [u8]) {bytes::store_u16_be(data,u16(42));return;}";
    let deps = "lib={path='../lib'}";
    let app = "fn main()->i64 {let mut a=[u8(1);3];lib::pass(&a[1..]);return i64(a[2]);}";
    package(root, "lib", "", shared);
    package(root, "app", deps, app);
    assert_eq!(build(root, 2, 0).stdout, b"1\n");
    package(root, "lib", "", exclusive);
    let out = command(root).output().unwrap();
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("expected &mut [u8], found &[u8]"),
        "{out:?}"
    );
    package(root, "app", deps, &app.replace("&a", "&mut a"));
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(root, "lib", "", &exclusive.replace("_be", "_le"));
    assert_eq!(build(root, 1, 1).stdout, b"0\n");
}

#[test]
fn inferred_vector_elements_and_borrow_permissions_participate_in_the_import_key() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    package(
        root,
        "app",
        "values={path='../values'}",
        "fn main()->i64 {let mut v=values::make();return i64(vec::pop(&mut v));}",
    );
    let change = |ty: &str| {
        package(
            root,
            "values",
            "",
            &format!(
                "pub fn make()->Vec<{ty}> {{
            let mut v=vec::new({ty});
            vec::push(&mut v,{ty}(7));vec::push(&mut v,{ty}(42));
            return v;
        }}"
            ),
        )
    };
    for ty in ["u8", "i16", "u16", "i32", "u32", "i64", "u64"] {
        change(ty);
        assert_eq!(build(root, 2, 0).stdout, b"42\n");
    }
    package(
        root,
        "app",
        "values={path='../values'}",
        "fn main()->i64 {let v=vec::new(u8);return values::count(&v);}",
    );
    let access = |ty: &str| {
        package(
            root,
            "values",
            "",
            &format!("pub fn count(a:{ty})->i64 {{return vec::len(a);}}"),
        )
    };
    access("&Vec<u8>");
    assert_eq!(build(root, 2, 0).stdout, b"0\n");
    for ty in ["&mut Vec<u8>", "&Vec<i8>"] {
        access(ty);
        let out = command(root).output().unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains(&format!("expected {ty}, found &Vec<u8>")),
            "{out:?}"
        );
    }
}
