#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use xeno::compile;

fn run(dir: &Path, source: &str, args: &[&str]) -> Vec<Output> {
    run_os(dir, source, args)
}

fn run_os(dir: &Path, source: &str, args: &[impl AsRef<std::ffi::OsStr>]) -> Vec<Output> {
    let input = dir.join("program.xeno");
    fs::write(&input, source).unwrap();
    let xeno = env!("CARGO_BIN_EXE_xeno");
    let mut results = vec![
        Command::new(xeno)
            .arg("run")
            .arg("program.xeno")
            .arg("--")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap(),
    ];
    for (name, flags) in [("direct", &[][..]), ("optimized", &["--release"][..])] {
        let exe = dir.join(name);
        let built = Command::new(xeno)
            .current_dir(dir)
            .arg("build")
            .arg("program.xeno")
            .args(flags)
            .arg("-o")
            .arg(name)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        results.push(
            Command::new(exe)
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap(),
        );
    }
    results
}

#[test]
fn arguments_exclude_the_program_name_and_are_owned_byte_vectors() {
    let d = tempfile::tempdir().unwrap();
    let src = r#"fn main()->i64 {
        assert env::count()==4;
        let empty=env::arg(0);
        assert vec::len(&empty)==0;
        let mut word=env::arg(1);
        assert vec::len(&word)==3;
        vec::set(&mut word,0,u8(0));
        let copy=env::arg(1);
        let flag=env::arg(2);
        assert vec::len(&flag)==5;
        let spaced=env::arg(3);
        assert vec::len(&spaced)==3;
        io::write(i64(vec::get(&copy,0)));
        io::write(i64(vec::get(&copy,1)));
        io::write(i64(vec::get(&copy,2)));
        assert env::count()==4;
        return i64(vec::get(&spaced,2));
    }"#;
    for result in run(d.path(), src, &["", "文", "--jit", "a *"]) {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, "文42\n".as_bytes());
    }
}

#[test]
fn invalid_arguments_trap_before_access_and_keep_the_call_position() {
    for index in ["0", "-1", "9223372036854775807"] {
        let d = tempfile::tempdir().unwrap();
        let src = format!("fn main() {{let data=env::arg({index});return;}}");
        for result in run(d.path(), &src, &[]) {
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("argument index out of bounds"),
                "{result:?}"
            );
        }
    }
}

#[test]
fn host_operations_require_a_hosted_target_and_explicit_inputs() {
    let p = compile("fn main()->i64 {return env::count();}").unwrap();
    let mut out = Vec::new();
    p.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"0\n");
    assert!(p.verify().unwrap_err().message.contains("unsupported"));
    assert!(p.emit_wasm().unwrap_err().message.contains("host"));
    assert!(compile("fn main() requires env::count()==1; {return;}").is_err());
}

#[test]
fn arguments_survive_multiple_mappings_io_and_further_owner_growth() {
    let d = tempfile::tempdir().unwrap();
    let data = "j".repeat(16384);
    let src = r#"fn main()->i64 {
        let mut data=env::arg(0);
        assert vec::len(&data)==16384;
        assert vec::get(&data,0)==u8(106);
        assert vec::get(&data,16383)==u8(106);
        let mut i=0;
        while i<17000 {
            vec::push(&mut data,u8(42));
            i=i+1;
        }
        io::write(65);
        let again=env::arg(0);
        assert vec::len(&again)==16384;
        return i64(vec::pop(&mut data));
    }"#;
    for result in run(d.path(), src, &[&data]) {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, b"A42\n");
    }
}

#[test]
fn reads_replace_only_on_success_and_do_not_follow_symlinks_or_block_on_fifos() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("empty"), []).unwrap();
    let data = (0_u8..=255).cycle().take(131_072).collect::<Vec<_>>();
    fs::write(root.join("sub/数据"), &data).unwrap();
    symlink("sub/数据", root.join("link")).unwrap();
    symlink("sub", root.join("jump")).unwrap();
    let made = Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    let source = r#"fn load(name:&Vec<u8>, data:&mut Vec<u8>) -> bool {
        return fs::read(name,data);
    }
    fn main()->i64 {
        let mut data=vec::new(u8);
        vec::push(&mut data,u8(1));
        let mut path=env::arg(0);
        assert load(&path,&mut data);
        assert vec::len(&data)==131072;
        assert vec::get(&data,0)==u8(0);
        assert vec::get(&data,131071)==u8(255);
        assert vec::get(&data,65537)==u8(1);
        vec::push(&mut path,u8(0));
        assert !load(&path,&mut data);
        let mut i=2;
        while i<env::count() {
            let invalid=env::arg(i);
            assert !load(&invalid,&mut data);
            assert vec::len(&data)==131072;
            assert vec::get(&data,131071)==u8(255);
            i=i+1;
        }
        let empty=env::arg(1);
        assert load(&empty,&mut data);
        assert vec::len(&data)==0;
        vec::push(&mut data,u8(42));
        return i64(vec::pop(&mut data));
    }"#;
    for r in run(
        root,
        source,
        &[
            "sub/../sub/数据",
            "empty",
            "missing",
            "link",
            "jump/数据",
            "sub",
            "pipe",
            "/dev/null",
            "",
            "/",
            &"x".repeat(4096),
        ],
    ) {
        assert!(r.status.success(), "{r:?}");
        assert_eq!(r.stdout, b"42\n");
    }
    assert_eq!(fs::read(root.join("sub/数据")).unwrap(), data);
}

#[test]
fn reads_require_distinct_bytes_and_are_not_proof_observations() {
    let valid = "fn load(path:&Vec<u8>, data:&mut Vec<u8>)->bool {return fs::read(path,data);}";
    let p = compile(valid).unwrap();
    assert!(
        p.verify_total()
            .unwrap_err()
            .message
            .contains("unsupported")
    );
    assert!(p.emit_wasm().unwrap_err().message.contains("host"));
    for bad in [
        valid.replace("&Vec<u8>", "&Vec<i8>"),
        valid.replace("&mut Vec<u8>", "&Vec<u8>"),
        valid.replace("fs::read(path,data)", "fs::read(&data,data)"),
        valid.replace(
            "return fs::read(path,data);",
            "let x=fs::read(path); return x;",
        ),
    ] {
        assert!(compile(&bad).is_err(), "{bad}");
    }
}

#[test]
fn publication_has_the_same_type_and_host_boundary_as_creation() {
    let source = "fn save(path:&Vec<u8>,data:&Vec<u8>)->bool {return fs::publish(path,data,true);}";
    let program = compile(source).unwrap();
    assert!(
        program
            .verify_total()
            .unwrap_err()
            .message
            .contains("unsupported")
    );
    assert!(program.emit_wasm().unwrap_err().message.contains("host"));
    for bad in [
        source.replace("true", "1"),
        source.replace(",true", ""),
        source.replace("path:&Vec<u8>", "path:&Vec<u32>"),
        source.replace("data:&Vec<u8>", "data:&Vec<i8>"),
    ] {
        assert!(compile(&bad).is_err(), "{bad}");
    }
}

#[test]
fn publishing_rebuilds_single_link_outputs_with_the_requested_mode() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir(root.join("store")).unwrap();
    let product = root.join("store/product");
    fs::write(&product, "old").unwrap();
    fs::set_permissions(&product, fs::Permissions::from_mode(0o644)).unwrap();
    let before = fs::File::open(&product).unwrap();
    for file in ["sensitive", "readonly", "special"] {
        fs::write(root.join(file), b"unchanged").unwrap();
    }
    fs::hard_link(root.join("sensitive"), root.join("hard")).unwrap();
    symlink("sensitive", root.join("alias")).unwrap();
    symlink("store", root.join("indirect")).unwrap();
    fs::set_permissions(root.join("readonly"), fs::Permissions::from_mode(0o444)).unwrap();
    fs::set_permissions(root.join("special"), fs::Permissions::from_mode(0o4700)).unwrap();
    let src = r#"fn main() {
        let exe=env::arg(0);
        let obj=env::arg(1);
        let mut raw=vec::new(u8);
        assert fs::publish(&obj,&raw,true);
        vec::push(&mut raw,u8(0));
        vec::push(&mut raw,u8(255));
        assert fs::publish(&obj,&raw,false);
        assert fs::publish(&exe,&raw,true);
        let mut copy=vec::new(u8);
        assert fs::read(&exe,&mut copy);
        assert vec::len(&copy)==2 && vec::get(&copy,1)==u8(255);
        assert !fs::create(&obj,&copy,false);
        let mut i=2;
        while i<env::count() {
            let bad=env::arg(i);
            assert !fs::publish(&bad,&raw,true);
            i=i+1;
        }
        let mut invalid=env::arg(0);
        vec::push(&mut invalid,u8(0));
        assert !fs::publish(&invalid,&raw,true);
        return;
    }"#;
    for result in run(
        root,
        src,
        &[
            "store/product",
            "store/obj",
            "hard",
            "alias",
            "indirect/missing",
            "readonly",
            "special",
            "store",
            "store/",
            "store/.",
            "store/..",
        ],
    ) {
        assert!(result.status.success(), "{result:?}");
    }
    assert_ne!(
        before.metadata().unwrap().ino(),
        fs::metadata(&product).unwrap().ino()
    );
    for (file, mode) in [("store/product", 0o700), ("store/obj", 0o600)] {
        assert_eq!(fs::read(root.join(file)).unwrap(), [0, 255]);
        assert_eq!(fs::metadata(root.join(file)).unwrap().mode() & 0o777, mode);
    }
    for file in ["sensitive", "readonly", "special"] {
        assert_eq!(fs::read(root.join(file)).unwrap(), b"unchanged");
    }
    assert!(root.join("alias").is_symlink());
    assert_eq!(fs::read_dir(root.join("store")).unwrap().count(), 2);
}

#[test]
fn creating_outputs_publishes_new_files_and_never_replaces_an_existing_name() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("keep"), b"keep").unwrap();
    symlink("nested", root.join("jump")).unwrap();
    symlink("real", root.join("dangling")).unwrap();
    let data = (0_u8..=255).cycle().take(196_609).collect::<Vec<_>>();
    fs::write(root.join("bytes"), &data).unwrap();
    let source = r#"fn main()->i64 {
        let input=env::arg(0);
        let mut raw=vec::new(u8);
        assert fs::read(&input,&mut raw);
        let mut dest=env::arg(1);
        let empty=env::arg(2);
        let no_bytes=vec::new(u8);
        assert fs::create(&dest,&raw,true);
        assert !fs::create(&dest,&no_bytes,false);
        assert fs::create(&empty,&no_bytes,false);
        let mut i=3;
        while i<env::count() {
            let bad=env::arg(i);
            assert !fs::create(&bad,&raw,false);
            i=i+1;
        }
        let mut invalid=env::arg(3);
        vec::push(&mut invalid,u8(0));
        assert !fs::create(&invalid,&raw,true);
        let mut copy=vec::new(u8);
        assert fs::read(&dest,&mut copy);
        assert vec::len(&copy)==vec::len(&raw);
        assert vec::get(&copy,196607)==u8(255);
        return 42;
    }"#;
    let src = root.join("write.xeno");
    fs::write(&src, source).unwrap();
    let xeno = env!("CARGO_BIN_EXE_xeno");
    for name in ["run", "direct", "release"] {
        let mut cmd = Command::new(xeno);
        if name == "run" {
            cmd.arg("run").arg(&src).arg("--");
        } else {
            let output = root.join(name);
            cmd.arg("build").arg(&src);
            if name == "release" {
                cmd.arg("--release");
            }
            let status = cmd.arg("-o").arg(&output).output().unwrap();
            assert!(status.status.success(), "{status:?}");
            cmd = Command::new(output);
        }
        let file = root.join(format!("nested/data {name}"));
        let empty = format!("empty-{name}");
        let args = [
            "jump/no",
            "keep",
            "dangling",
            "missing/no",
            "nested/",
            "..",
            "",
            &"x".repeat(4096),
        ];
        let result = cmd
            .current_dir(root)
            .arg("bytes")
            .arg(&file)
            .arg(&empty)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, b"42\n");
        assert_eq!(fs::read(&file).unwrap(), data);
        assert_ne!(fs::metadata(file).unwrap().permissions().mode() & 0o100, 0);
        assert_eq!(fs::read(root.join(&empty)).unwrap(), b"");
        assert_eq!(
            fs::metadata(root.join(empty)).unwrap().permissions().mode() & 0o111,
            0
        );
        assert!(!root.join("nested/no").exists());
        assert!(!root.join("real").exists());
        assert_eq!(fs::read(root.join("keep")).unwrap(), b"keep");
    }
}

#[test]
fn directory_entries_are_raw_zero_terminated_names_across_multiple_reads() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("items");
    fs::create_dir(&dir).unwrap();
    let mut names = vec![
        b"\xff\n".to_vec(),
        b".hidden".to_vec(),
        "中文".as_bytes().to_vec(),
    ];
    for i in 0..550 {
        names.push(format!("file {i:04}").into_bytes());
    }
    for name in &names {
        fs::write(dir.join(std::ffi::OsStr::from_bytes(name)), b"").unwrap();
    }
    fs::create_dir(dir.join("sub")).unwrap();
    names.push(b"sub".to_vec());
    symlink("missing", dir.join("link")).unwrap();
    names.push(b"link".to_vec());
    symlink("items", d.path().join("jump")).unwrap();
    names.sort_unstable();
    let source = "fn main() {
        let path=env::arg(0);
        let bad=env::arg(1);
        let empty=env::arg(2);
        let file=env::arg(3);
        let mut data=vec::new(u8);
        assert fs::list(&path,&mut data);
        let count=vec::len(&data);
        assert count>4096;
        assert !fs::list(&bad,&mut data);
        assert !fs::list(&file,&mut data);
        assert vec::len(&data)==count;
        let mut i=0;
        while i<count {io::write(i64(vec::get(&data,i))); i=i+1;}
        assert fs::list(&empty,&mut data);
        assert vec::len(&data)==0;
        return;
    }";
    for r in run(
        d.path(),
        source,
        &["items", "jump", "items/sub", "items/.hidden"],
    ) {
        assert!(r.status.success(), "{r:?}");
        assert_eq!(r.stdout.last(), Some(&0));
        let mut found = r.stdout[..r.stdout.len() - 1]
            .split(|b| *b == 0)
            .map(|name| name.to_vec())
            .collect::<Vec<_>>();
        found.sort_unstable();
        assert_eq!(found, names);
    }
}

#[test]
fn an_application_object_keeps_process_arguments_when_linked_later() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("app.xeno"),
        "fn main()->i64 {return env::count();}",
    )
    .unwrap();
    for args in [
        ["build", "app.xeno", "--emit", "obj", "-o", "app.o"],
        ["link", "--emit", "exe", "app.o", "-o", "app"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    let result = Command::new(dir.join("app"))
        .args(["42", "a b", "--"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"3\n");
}

#[test]
fn run_preserves_raw_program_arguments_but_validates_compiler_flags() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let d = tempfile::tempdir().unwrap();
    let raw = OsStr::from_bytes(b"\xff");
    let source = "fn main()->i64 {let bytes = env::arg(0);return i64(vec::get(&bytes,0));}";
    for r in run_os(d.path(), source, &[raw]) {
        assert!(r.status.success(), "{r:?}");
        assert_eq!(r.stdout, b"255\n");
    }
    for command in ["run", "build", "check", "link"] {
        let out = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(d.path())
            .arg(command)
            .arg(raw)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("expected UTF-8 arguments"),
            "{out:?}"
        );
    }
}

#[test]
fn cwd_reports_raw_absolute_bytes_and_replaces_the_output() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"dir\xff"));
    fs::create_dir(&path).unwrap();
    for o in run(
        &path,
        "fn main() {
        let mut name=vec::new(u8);
        vec::push(&mut name,u8(99));
        assert fs::cwd(&mut name);
        let mut i=0;
        while i<vec::len(&name) {
            io::write(i64(vec::get(&name,i)));
            i=i+1;
        }
        return;
    }",
        &[],
    ) {
        assert!(o.status.success(), "{o:?}");
        assert_eq!(
            o.stdout,
            path.canonicalize().unwrap().as_os_str().as_bytes()
        );
    }
    assert!(compile("fn main() {let v=vec::new(u8);assert fs::cwd(&v);return;}").is_err());
}

#[test]
fn mkdir_is_single_level_private_and_never_follows_a_symlink() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("real")).unwrap();
    symlink("real", root.join("link")).unwrap();
    fs::write(root.join("present"), b"keep").unwrap();
    let src = "fn main()->i64 {
        let mut i=0;
        while i<env::count() {
            let path=env::arg(i);
            assert !fs::mkdir(&path);
            i=i+1;
        }
        let mut name=vec::new(u8);
        vec::push(&mut name,u8(97));
        while !fs::mkdir(&name) {
            assert vec::len(&name)<3;
            vec::push(&mut name,u8(97));
        }
        assert !fs::mkdir(&name);
        vec::push(&mut name,u8(0));
        assert !fs::mkdir(&name);
        return 42;
    }";
    for o in run(
        root,
        src,
        &[
            "",
            "/",
            "missing/dir",
            "link/new",
            "a/",
            "present",
            "real",
            "link",
            "..",
            ".",
            &"x".repeat(4096),
        ],
    ) {
        assert!(o.status.success(), "{o:?}");
        assert_eq!(o.stdout, b"42\n");
    }
    for name in ["a", "aa", "aaa"] {
        let meta = fs::metadata(root.join(name)).unwrap();
        assert!(meta.is_dir());
        assert_eq!(meta.permissions().mode() & 0o077, 0);
    }
    assert!(!root.join("real/new").exists());
    assert_eq!(fs::read(root.join("present")).unwrap(), b"keep");
    assert!(compile("fn main() {let v=vec::new();assert fs::mkdir(&v);return;}").is_err());
}

#[test]
fn directory_locks_are_exclusive_or_shared_scoped_and_do_not_leak_descriptors() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("project")).unwrap();
    symlink("project", root.join("alias")).unwrap();
    let src = "fn main()->i64 {
        let path=env::arg(0);
        let alias=env::arg(1);
        assert !fs::unlock();
        assert !fs::lock(&alias,false);
        let mut i=0;
        while i<2048 {
            assert fs::lock(&path,i%2==0);
            assert !fs::lock(&path,false);
            assert fs::unlock();
            assert !fs::unlock();
            i=i+1;
        }
        assert fs::lock(&path,false);
        return 42;
    }";
    for out in run(root, src, &["project", "alias"]) {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
    fs::File::open(root.join("project"))
        .unwrap()
        .try_lock()
        .unwrap();
    for code in ["fs::lock()", "fs::lock(&dir,0)", "fs::unlock(&dir)"] {
        assert!(
            compile(&format!(
                "fn main(){{let dir=vec::new(u8);assert {code};return;}}"
            ))
            .is_err()
        );
    }
}

#[test]
fn replacement_requires_the_exact_live_writable_file_and_preserves_ordinary_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("store")).unwrap();
    symlink("store", root.join("alias")).unwrap();
    let original = (0u8..=255).cycle().take(8193).collect::<Vec<_>>();
    for name in ["file", "keep", "readonly", "special", "hard", "expected"] {
        fs::write(root.join("store").join(name), &original).unwrap();
    }
    let file = root.join("store/file");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o751)).unwrap();
    fs::set_permissions(
        root.join("store/readonly"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    fs::set_permissions(
        root.join("store/special"),
        fs::Permissions::from_mode(0o4755),
    )
    .unwrap();
    fs::hard_link(root.join("store/hard"), root.join("hard2")).unwrap();
    symlink("store/keep", root.join("soft")).unwrap();
    let src = "fn main()->i64 {
        let path=env::arg(0);
        let expected=env::arg(1);
        let mut old=vec::new(u8);
        assert fs::read(&expected,&mut old);
        let empty=vec::new(u8);
        let mut i=2;
        while i<env::count() {
            let bad=env::arg(i);
            assert !fs::replace(&bad,&old,&empty);
            i=i+1;
        }
        vec::set(&mut old,8192,u8(1));
        assert !fs::replace(&path,&old,&empty);
        let last=vec::pop(&mut old);
        assert !fs::replace(&path,&old,&empty);
        vec::push(&mut old,u8(0));
        assert fs::replace(&path,&old,&empty);
        assert !fs::replace(&path,&old,&old);
        assert fs::replace(&path,&empty,&old);
        assert fs::replace(&path,&old,&old);
        return 42;
    }";
    for out in run(
        root,
        src,
        &[
            "store/file",
            "store/expected",
            "soft",
            "alias/keep",
            "store/readonly",
            "store/hard",
            "store/special",
            "store",
            "store/missing",
            "missing/path",
            "",
            "/",
        ],
    ) {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o751
    );
    for file in fs::read_dir(root.join("store")).unwrap() {
        assert_eq!(fs::read(file.unwrap().path()).unwrap(), original);
    }
    assert_eq!(fs::read_dir(root.join("store")).unwrap().count(), 6);
    assert!(root.join("soft").is_symlink());
    assert!(!root.join("store/missing").exists());
}

#[test]
fn concurrent_replacements_have_one_winner_across_the_three_native_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let seed = env!("CARGO_BIN_EXE_xeno");
    fs::write(
        root.join("attempt.xeno"),
        "fn main()->i64 {
        let path=env::arg(0);
        let snapshot=env::arg(1);
        let payload=env::arg(2);
        let mut expected=vec::new(u8);
        assert fs::read(&snapshot,&mut expected);
        if fs::replace(&path,&expected,&payload) {return 1;}
        return 0;
    }",
    )
    .unwrap();
    for (exe, flag) in [("direct", &[][..]), ("release", &["--release"][..])] {
        let out = Command::new(seed)
            .current_dir(root)
            .args(["build", "attempt.xeno", "-o", exe])
            .args(flag)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    for len in [0, 1, 4095, 4096, 4097, 65537] {
        fs::write(root.join("old"), vec![42; len]).unwrap();
        fs::copy(root.join("old"), root.join("data")).unwrap();
        let start = std::sync::Barrier::new(6);
        std::thread::scope(|scope| {
            let start = &start;
            let jobs = (0..6)
                .map(|n| {
                    scope.spawn(move || {
                        let mut cmd = match n % 3 {
                            0 => {
                                let mut cmd = Command::new(seed);
                                cmd.args(["run", "attempt.xeno", "--"]);
                                cmd
                            }
                            1 => Command::new(root.join("direct")),
                            _ => Command::new(root.join("release")),
                        };
                        start.wait();
                        let out = cmd
                            .current_dir(root)
                            .args(["data", "old", &format!("won{n}")])
                            .output()
                            .unwrap();
                        assert!(out.status.success(), "{out:?}");
                        if out.stdout == b"1\n" {
                            return Some(format!("won{n}"));
                        }
                        assert_eq!(out.stdout, b"0\n");
                        None
                    })
                })
                .collect::<Vec<_>>();
            let winners = jobs
                .into_iter()
                .filter_map(|j| j.join().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(winners.len(), 1, "{winners:?}");
            assert_eq!(fs::read_to_string(root.join("data")).unwrap(), winners[0]);
        });
        assert_eq!(fs::read_dir(root).unwrap().count(), 5);
    }
}

#[test]
fn identity_queries_can_follow_a_tool_alias_without_enabling_file_reads_through_links() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("tools")).unwrap();
    fs::write(dir.join("tools/program"), "tool").unwrap();
    fs::write(dir.join("other"), "tool").unwrap();
    fs::hard_link(dir.join("tools/program"), dir.join("hard")).unwrap();
    symlink("tools", dir.join("alias")).unwrap();
    symlink("alias/program", dir.join("cc")).unwrap();
    let source = r#"fn main()->i64 {
        let file = env::arg(0);
        let alias = env::arg(1);
        let hard = env::arg(2);
        let other = env::arg(3);
        let absent = env::arg(4);
        let mut empty=vec::new(u8);
        assert fs::same_file(&file,&file);
        assert fs::same_file(&alias,&file);
        assert fs::same_file(&hard,&alias);
        assert !fs::same_file(&file,&other);
        assert !fs::same_file(&absent,&absent);
        assert !fs::same_file(&empty,&alias);
        vec::push(&mut empty,u8(0));
        assert !fs::same_file(&file,&empty);
        assert !fs::read(&alias,&mut empty);
        return 42;
    }"#;
    for out in run(
        dir,
        source,
        &["tools/program", "cc", "hard", "other", "missing"],
    ) {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}
