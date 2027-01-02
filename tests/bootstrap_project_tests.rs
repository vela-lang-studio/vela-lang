#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::path::Path;
use xeno::project::{self, LockMode};

#[path = "bootstrap_interpreter/pack.rs"]
mod interpreter;
#[path = "bootstrap_project/stages.rs"]
mod stages;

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

fn runner() -> String {
    let entry = include_str!("../bootstrap/backends/interpreter/stream.xeno");
    let library = include_str!("../bootstrap/backends/interpreter/library.xeno");
    let main = include_str!("bootstrap_project_tests/run.xeno");
    interpreter::packed().replacen(entry, &format!("{library}\n{}\n{main}", project_layer()), 1)
}

fn request(root: &Path) -> Vec<u8> {
    [root.as_os_str().as_encoded_bytes(), b"\0*"].concat()
}

fn run(root: &Path) -> Result<Vec<u8>, String> {
    let driver = runner();
    let program =
        xeno::compile(&driver).unwrap_or_else(|e| panic!("{}", e.render("runner", &driver)));
    let mut data = Vec::new();
    let input = request(root);
    let mut remaining = input.as_slice();
    match program.run_with_args(&mut remaining, &mut data, &[b"test", b"--locked"]) {
        Ok(()) => {
            assert_eq!(remaining, b"*");
            Ok(data)
        }
        Err(err) => {
            let text = String::from_utf8(data).unwrap();
            assert!(text.contains("#error "), "{err:?} {text}");
            Err(text)
        }
    }
}

#[test]
fn test_imports_obey_direct_edges_and_public_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project::init_library(root, "calc").unwrap();
    project::init_library(&root.join("dep"), "dep").unwrap();
    project::init_library(&root.join("inner"), "inner").unwrap();
    let manifest = root.join("Xeno.toml");
    fs::write(
        &manifest,
        "[package]\nname='calc'\nversion='1.0.0'\n[dependencies]\ndep={path='dep'}\n",
    )
    .unwrap();
    fs::write(
        root.join("dep/Xeno.toml"),
        "[package]\nname='dep'\nversion='1.0.0'\n[dependencies]\ninner={path='../inner'}\n",
    )
    .unwrap();
    let root_src = "fn hidden()->i64{return dep::public_value();}";
    let dep_src = "pub fn public_value()->i64{return inner::answer();}";
    fs::write(root.join("src/lib.xeno"), root_src).unwrap();
    fs::write(root.join("dep/src/lib.xeno"), dep_src).unwrap();
    project::resolve(&manifest, LockMode::Default).unwrap();
    let base = root_src.len()
        + dep_src.len()
        + fs::read(root.join("inner/src/lib.xeno")).unwrap().len()
        + 3;
    fs::create_dir(root.join("tests")).unwrap();
    let file = root.join("tests/value.xeno");
    fs::write(&file, "fn main()->i64{return dep::public_value();}").unwrap();
    assert_eq!(run(root).unwrap(), b"42\n");
    for (call, reason) in [
        ("calc::hidden()", "private function"),
        ("inner::answer()", "not a direct dependency"),
    ] {
        let prefix = "fn main()->i64{return ";
        fs::write(&file, format!("{prefix}{call};}}")).unwrap();
        let error = run(root).unwrap_err();
        assert!(
            error.contains(&format!("#error byte {} {reason}", base + prefix.len())),
            "{error}"
        );
    }
}

fn offline() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new("examples/offline");
    for name in [
        "Xeno.toml",
        "Xeno.lock",
        "src/main.xeno",
        "scale/Xeno.toml",
        "scale/src/lib.xeno",
        "vendor/units/1.2.0/Xeno.toml",
        "vendor/units/1.2.0/src/lib.xeno",
    ] {
        let dest = dir.path().join(name);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(source.join(name), dest).unwrap();
    }
    let tests = dir.path().join("tests");
    fs::create_dir(&tests).unwrap();
    fs::copy(source.join("src/main.xeno"), tests.join("a.xeno")).unwrap();
    fs::write(
        tests.join("b.xeno"),
        "fn main()->i64{assert io::read()==-1;return units::base();}",
    )
    .unwrap();
    dir
}

#[test]
fn both_second_generations_test_the_same_locked_offline_graph_and_reject_changed_vendor_sources() {
    let good = offline();
    let bad = offline();
    fs::write(
        bad.path().join("vendor/units/1.2.0/src/lib.xeno"),
        "pub fn base()->i64{return 0;}",
    )
    .unwrap();
    let failure = b"#error project vendor checksum mismatch for vendor:units/1.2.0\n";
    assert_eq!(run(good.path()).unwrap(), b"42\n14\n");
    assert_eq!(run(bad.path()).unwrap_err().as_bytes(), failure);
    stages::generations(
        &runner(),
        &[
            (&request(good.path()), 0, b"42\n14\n"),
            (&request(bad.path()), 1, failure),
        ],
    );
}

#[test]
fn one_test_cannot_change_the_later_inputs_already_checked_for_this_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project::init_library(root, "calc").unwrap();
    let library = root.join("src/lib.xeno");
    let old_lib = "pub fn value()->i64{return 42;}";
    let new_lib = "pub fn value()->i64{return 21;}";
    fs::write(&library, old_lib).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    let tests = root.join("tests");
    fs::create_dir(&tests).unwrap();
    let first = tests.join("a.xeno");
    let next = tests.join("b.xeno");
    let old_test = "fn main()->i64{return calc::value();}";
    let new_test = "fn main()->i64{return calc::value()+1;}";
    fs::write(&next, old_test).unwrap();
    fs::write(
        &first,
        format!(
            r#"
        fn raw(s:str)->Vec<u8> {{
            let mut i=0;
            let mut bytes=vec::new(u8);
            while i<text::len(s) {{
                vec::push(&mut bytes,u8(text::byte(s,i)));
                i=i+1;
            }}
            return bytes;
        }}
        fn change(path:str, before:str, after:str) {{
            let p=raw(path);let x=raw(before);let y=raw(after);
            assert fs::replace(&p,&x,&y);
            return;
        }}
        fn main() {{
            change({library:?},{old_lib:?},{new_lib:?});
            change({next:?},{old_test:?},{new_test:?});
            return;
        }}"#
        ),
    )
    .unwrap();
    assert_eq!(run(root).unwrap(), b"42\n");
    assert_eq!(fs::read_to_string(&library).unwrap(), new_lib);
    assert_eq!(fs::read_to_string(&next).unwrap(), new_test);
    fs::write(first, "fn main(){return;}").unwrap();
    assert_eq!(run(root).unwrap(), b"22\n");
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
}

#[test]
fn every_entry_must_compile_for_the_interpreter_before_the_first_runs() {
    let project = application();
    let tests = project.path().join("tests");
    fs::create_dir(&tests).unwrap();
    fs::write(tests.join("a.xeno"), "fn main()->i64 {return 111;}").unwrap();
    let b = tests.join("b.xeno");
    for (src, reason) in [
        ("fn missing(){return;}", "missing main"),
        ("fn main()->i64{return false;}", "expected i64"),
        (
            r#"extern "C" fn absent();fn main(){return;}"#,
            "interpreter cannot execute programs with C imports",
        ),
    ] {
        fs::write(&b, src).unwrap();
        let report = run(project.path()).unwrap_err();
        assert!(
            report.trim_start().starts_with("#error byte") && report.contains(reason),
            "{report}"
        );
    }
}

#[test]
fn the_interpreter_keeps_driver_arguments_and_stdin_out_of_each_test() {
    let project = application();
    let tests = project.path().join("tests");
    fs::create_dir(&tests).unwrap();
    fs::write(
        tests.join("1.xeno"),
        "fn main()->i64 {assert io::read()==-1;return env::count();}",
    )
    .unwrap();
    fs::write(
        tests.join("2.xeno"),
        "fn main()->i64 {assert io::read()==-1;return 17;}",
    )
    .unwrap();
    assert_eq!(run(project.path()).unwrap(), b"0\n17\n");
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

fn bundles(root: &Path) -> Result<String, String> {
    let source = project_layer()
        + "
        fn main() {
            let mut root=vec::new();
            let mut b=io::read();
            while b>=0 {vec::push(&mut root,b);b=io::read();}
            let tests=project_tests(&root);
            if project_test_library(&tests) {io::println(1);}else{io::println(0);}
            io::println(project_test_base(&tests));
            let mut i=0;
            while i<project_test_count(&tests) {
                let bundle=project_test_bundle(&tests,i);
                let mut j=0;
                while j<vec::len(&bundle) {io::write(vec::get(&bundle,j));j=j+1;}
                i=i+1;
            }
            return;
        }";
    execute(&source, root).map(|out| String::from_utf8(out).unwrap())
}

#[test]
fn the_test_entry_never_shadows_a_user_library() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    project::init_library(root, "xeno_test").unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        root.join("tests/answer.xeno"),
        "fn main()->i64{return xeno_test::answer();}",
    )
    .unwrap();
    let data = bundles(root).unwrap();
    let frame = data.splitn(3, '\n').nth(2).unwrap();
    let vm = xeno::compile(&interpreter::packed()).unwrap();
    let mut out = Vec::new();
    let status = vm.run(&mut frame.as_bytes(), &mut out);
    assert!(status.is_ok(), "{}", String::from_utf8_lossy(&out));
    assert_eq!(out, b"42\n");
}

#[test]
fn a_dual_root_exposes_the_library_and_direct_dependencies() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    project::init_library(root, "calc").unwrap();
    project::init_library(&root.join("units"), "units").unwrap();
    let manifest = root.join("Xeno.toml");
    fs::write(
        &manifest,
        "[package]\nname='calc'\nversion='1.0.0'\n[dependencies]\nunits={path='units'}\n",
    )
    .unwrap();
    let lib = "pub fn value()->i64{return units::answer();}";
    fs::write(root.join("src/lib.xeno"), lib).unwrap();
    let dep = fs::read_to_string(root.join("units/src/lib.xeno")).unwrap();
    project::resolve(&manifest, LockMode::Default).unwrap();
    fs::write(root.join("src/main.xeno"), [0xff]).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    let test = "fn main(){assert calc::value()==units::answer();return;}";
    fs::write(root.join("tests/math.xeno"), test).unwrap();
    let frame = bundles(root).unwrap();
    let header = format!(
        "1\n{}\n#!xeno-project-v1\n3\nunits {} 0\n{dep}\ncalc {} 1 0\n{lib}\n",
        dep.len() + lib.len() + 2,
        dep.len(),
        lib.len()
    );
    assert!(frame.starts_with(&header), "{frame}");
    assert!(
        frame.ends_with(&format!(" {} 2 0 1\n{test}\n", test.len())),
        "{frame}"
    );
}

#[test]
fn an_application_is_replaced_by_each_independent_test_entry() {
    let project = application();
    let root = project.path();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        root.join("src/main.xeno"),
        "fn main(){assert false;return;}",
    )
    .unwrap();
    let first = "fn main(){return;}";
    let last = "fn main()->i64{return 42;}";
    fs::write(root.join("tests/aa.xeno"), first).unwrap();
    fs::write(root.join("tests/bb.xeno"), last).unwrap();
    let data = bundles(root).unwrap();
    let mut frames = data
        .strip_prefix("0\n0\n")
        .unwrap()
        .split("#!xeno-project-v1\n");
    assert_eq!(frames.next(), Some(""));
    for expected in [first, last] {
        let frame = frames.next().unwrap();
        let (header, tail) = frame.split_once(' ').unwrap();
        assert!(header.starts_with("1\n"));
        assert_eq!(tail, format!("{} 0\n{expected}\n", expected.len()));
    }
    assert!(frames.next().is_none());
}

#[test]
fn test_discovery_validates_the_existing_project_lock() {
    let project = application();
    let root = project.path();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(root.join("tests/a.xeno"), "fn main(){return;}").unwrap();
    fs::write(root.join("Xeno.lock"), "format = 2\n").unwrap();
    assert!(list(root).unwrap_err().contains("unsupported lock format"));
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
