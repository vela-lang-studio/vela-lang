#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::path::Path;
use xeno::project::{self, LockMode};

fn project_layer() -> String {
    let mut source = String::new();
    for item in include_str!("../bootstrap/targets/driver").lines() {
        let path = Path::new("bootstrap").join(item);
        if item == "project/sources" {
            for file in fs::read_to_string(&path).unwrap().lines() {
                source.push_str(&fs::read_to_string(path.parent().unwrap().join(file)).unwrap());
                source.push('\n');
            }
        } else if item.starts_with("project/") || item == "host/files.xeno" {
            source.push_str(&fs::read_to_string(path).unwrap());
            source.push('\n');
        }
    }
    source
}

fn execute(driver: &str, root: &Path) -> Result<Vec<u8>, String> {
    let program =
        xeno::compile(driver).unwrap_or_else(|d| panic!("{}", d.render("tests.xeno", driver)));
    let mut bytes = Vec::new();
    match program.run(&mut root.as_os_str().as_encoded_bytes(), &mut bytes) {
        Ok(()) => Ok(bytes),
        Err(e) => {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains("#error "), "{e:?} {text}");
            Err(text)
        }
    }
}

fn application() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project::init(root, "app").unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    dir
}

fn list(root: &Path) -> Result<Vec<u8>, String> {
    let source = project_layer()
        + "
        fn main() {
            let mut root=vec::new();
            let mut b=io::read();
            while b>=0 {vec::push(&mut root,b);b=io::read();}
            let tests=project_tests(&root);
            io::println(project_test_count(&tests));
            let mut i=0;
            while i<project_test_count(&tests) {
                let name=project_test_path(&tests,i);
                let mut j=name.start;
                while j<name.end {io::write(vec::get(&tests,j));j=j+1;}
                io::write(10);
                i=i+1;
            }
            return;
        }";
    execute(&source, root)
}

#[test]
fn all_test_files_are_regular_readable_utf8_before_any_results() {
    let project = application();
    let root = project.path();
    let tests = root.join("tests");
    fs::create_dir(&tests).unwrap();
    fs::write(tests.join("a.xeno"), "fn main(){return;}").unwrap();
    let last = tests.join("b.xeno");
    fs::write(&last, [0xff]).unwrap();
    let err = list(root).unwrap_err();
    assert!(
        err.starts_with("#error project") && err.contains("UTF-8") && err.contains("b.xeno"),
        "{err}"
    );
    fs::remove_file(&last).unwrap();
    std::os::unix::fs::symlink("a.xeno", last).unwrap();
    let err = list(root).unwrap_err();
    assert!(
        err.starts_with("#error project cannot read") && err.contains("b.xeno"),
        "{err}"
    );
}

#[test]
fn unreadable_test_directories_are_distinct_from_an_empty_suite() {
    let project = application();
    let root = project.path();
    std::os::unix::fs::symlink("src", root.join("tests")).unwrap();
    let reason = list(root).unwrap_err();
    assert!(
        reason.contains("cannot list") && reason.contains("tests"),
        "{reason}"
    );
}

#[test]
fn missing_or_empty_test_directories_cannot_report_success() {
    let project = application();
    let root = project.path();
    assert!(list(root).unwrap_err().contains("no tests found"));
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(root.join("tests/.xeno"), "fn main(){return;}").unwrap();
    assert!(list(root).unwrap_err().contains("no tests found"));
}

#[test]
fn discovers_direct_test_files_in_byte_order() {
    let project = application();
    let root = project.path();
    let tests = root.join("tests");
    fs::create_dir_all(tests.join("nested")).unwrap();
    for name in [
        "末.xeno",
        "b.xeno",
        "a b.xeno",
        "nested/ignored.xeno",
        "note.txt",
        ".xeno",
    ] {
        fs::write(tests.join(name), "fn main(){return;}").unwrap();
    }
    let mut expected = String::from("3\n");
    for name in ["a b.xeno", "b.xeno", "末.xeno"] {
        expected.push_str(&format!("{}\n", tests.join(name).display()));
    }
    assert_eq!(list(root).unwrap(), expected.as_bytes());
}
