#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use xeno::project::{self, LockMode};

#[path = "support/child.rs"]
mod child;

fn native_driver() -> String {
    let packed = Command::new("scripts/bootstrap-native-source.py")
        .arg("--driver")
        .output()
        .unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let source = String::from_utf8(packed.stdout).unwrap();
    let entry = include_str!("../bootstrap/cli/native.xeno");
    assert!(source.contains(entry));
    let mut driver = source.replacen(
        entry,
        &entry.replace("driver_main();", "prepare_tests();"),
        1,
    );
    for file in include_str!("../bootstrap/cli/toolchain/sources").lines() {
        if file == "test_native.xeno" {
            driver
                .push_str(&fs::read_to_string(format!("bootstrap/cli/toolchain/{file}")).unwrap());
        }
    }
    driver.push_str(
        r#"
        fn prepare_tests() {
            let root=read_source();
            let plan=project_tests(&root);
            let mut offsets=vec::new();
            let mut images=vec::new(u8);
            let mut staged=0;
            while staged<project_test_count(&plan) {
                driver_stage_binary(project_test_bundle(&plan,staged),&mut images,&mut offsets);
                staged=staged+1;
            }
            assert vec::len(&offsets)==project_test_count(&plan)+1;
            assert vec::get(&offsets,0)==0;
            assert vec::get(&offsets,project_test_count(&plan))==vec::len(&images);
            let mut i=0;
            while i<project_test_count(&plan) {
                let image=driver_test_binary(&images,&offsets,i);
                assert vec::len(&image)==vec::get(&offsets,i+1)-vec::get(&offsets,i);
                io::println(vec::len(&image));
                let mut j=0;
                while j<vec::len(&image) {
                    io::write(i64(vec::get(&image,j)));
                    j=j+1;
                }
                i=i+1;
            }
            return;
        }"#,
    );
    driver
}

fn prepare(root: &Path) -> Result<Vec<u8>, String> {
    let source = native_driver();
    let compiler =
        xeno::compile(&source).unwrap_or_else(|e| panic!("{}", e.render("native", &source)));
    let mut out = Vec::new();
    match compiler.run(&mut root.as_os_str().as_encoded_bytes(), &mut out) {
        Ok(()) => Ok(out),
        Err(e) => {
            let msg = String::from_utf8(out).unwrap();
            assert!(msg.trim_start().starts_with("#error "), "{e:?} {msg}");
            Err(msg)
        }
    }
}

fn calc() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project::init_library(root, "calc").unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    dir
}

#[test]
fn imports_take_priority_over_exports_in_the_library() {
    let project = calc();
    let root = project.path();
    let source = r#"pub extern "C" fn answer()->i64{return remote();}
    extern "C" fn remote()->i64;"#;
    fs::write(root.join("src/lib.xeno"), source).unwrap();
    fs::write(
        root.join("tests/calc.xeno"),
        "fn main()->i64{return calc::answer();}",
    )
    .unwrap();
    let offset = source.rfind("remote").unwrap();
    let Err(msg) = prepare(root) else {
        panic!("accepted C ABI import")
    };
    assert!(
        msg.contains(&format!("#error byte {offset} "))
            && msg.contains("C ABI imports")
            && !msg.contains("interpreter"),
        "{msg}"
    );
}

#[test]
fn a_c_export_declared_in_a_test_rejects_the_batch_before_execution() {
    let project = calc();
    let root = project.path();
    fs::write(root.join("tests/a.xeno"), "fn main(){return;}").unwrap();
    let last = "pub extern \"C\" fn probe()->i64{return 17;} fn main(){return;}";
    fs::write(root.join("tests/b.xeno"), last).unwrap();
    let offset =
        fs::read(root.join("src/lib.xeno")).unwrap().len() + 1 + last.find("probe").unwrap();
    let Err(msg) = prepare(root) else {
        panic!("accepted C ABI export")
    };
    assert!(
        msg.contains(&format!("#error byte {offset} "))
            && msg.contains("C ABI exports")
            && msg.contains("interpreter"),
        "{msg}"
    );
}

#[test]
fn independently_linked_executables_are_returned_in_test_order() {
    let project = calc();
    let root = project.path();
    let tests = root.join("tests");
    fs::write(
        root.join("src/lib.xeno"),
        r#"pub extern "C" fn answer()->i64 ensures result==42; {return 42;}"#,
    )
    .unwrap();
    fs::write(
        tests.join("b.xeno"),
        "fn main()->i64{io::write(255);return 17;}",
    )
    .unwrap();
    fs::write(
        tests.join("a.xeno"),
        "fn main()->i64{assert io::read()==-1 && env::count()==0;return calc::answer();}",
    )
    .unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    let bytes = prepare(root).unwrap();
    let mut rest = bytes.as_slice();
    let out = tempfile::tempdir().unwrap();
    for (index, expected) in [b"42\n".as_slice(), b"\xff17\n"].into_iter().enumerate() {
        let end = rest.iter().position(|&b| b == 10).unwrap();
        let size = std::str::from_utf8(&rest[..end])
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let (elf, tail) = rest[end + 1..].split_at(size);
        assert!(elf.starts_with(b"\x7fELF"));
        let path = out.path().join(index.to_string());
        fs::write(&path, elf).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let result = child::output(
            Command::new(&path)
                .current_dir(out.path())
                .env("PATH", "/nonexistent")
                .stdin(std::process::Stdio::null()),
        );
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, expected);
        rest = tail;
    }
    assert!(rest.is_empty());
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);
}
