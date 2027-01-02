use super::{fixture, package, resolver, vendor};
use std::fs;
use std::path::Path;
use xeno::project::{self, LockMode};

fn editor(body: &str) -> String {
    let mut source = resolver("project_bundle").replace("let bytes = project_bundle(&root);", body);
    source.push('\n');
    source.push_str(&fs::read_to_string("bootstrap/project/edit.xeno").unwrap());
    source
}

fn call(body: &str, args: &[&[u8]]) -> Result<Vec<u8>, String> {
    let mut input = Vec::new();
    for bytes in args {
        fixture::send(&mut input, bytes);
    }
    fixture::run(&editor(body), &input)
}

#[test]
fn the_initial_manifest_matches_the_seed_and_rejects_reserved_package_names() {
    let body = "let bytes = project_init_manifest(&root);";
    let tmp = tempfile::tempdir().unwrap();
    project::init(tmp.path(), "_app42").unwrap();
    let text = call(body, &[b"_app42"]).unwrap();
    assert_eq!(text, fs::read(tmp.path().join("Xeno.toml")).unwrap());
    for name in [
        "", "fn", "u64", "math", "env", "fs", "0app", "a/b", "bad\"\n",
    ] {
        let err = call(body, &[name.as_bytes()]).unwrap_err();
        assert!(err.contains("invalid package name"), "{err}");
    }
}

#[test]
fn starter_sources_match_the_seed_application_and_library_templates() {
    for lib in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let source = if lib {
            project::init_library(tmp.path(), "answer").unwrap();
            "src/lib.xeno"
        } else {
            project::init(tmp.path(), "answer").unwrap();
            "src/main.xeno"
        };
        let body = format!("let bytes = project_init_source({lib});");
        let bytes = call(&body, &[b"."]).unwrap();
        assert_eq!(bytes, fs::read(tmp.path().join(source)).unwrap());
        xeno::compile(std::str::from_utf8(&bytes).unwrap()).unwrap();
    }
}

fn prior(entries: &[u8], lock: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut input = Vec::new();
    fixture::send(&mut input, b".");
    fixture::read(&mut input, ".", entries);
    if entries.split(|b| *b == 0).any(|item| item == b"Xeno.lock") {
        fixture::send(&mut input, b"./Xeno.lock");
        match lock {
            Some(text) => fixture::send(&mut input, text),
            None => input.extend(u16::MAX.to_le_bytes()),
        }
    }
    let body = r#"
    let old = project_previous(&root);
    let mut bytes = vec::new();
    if vec::len(&old) == 1 && vec::get(&old, 0) == -1 {
        pkg_text(&mut bytes, "absent");
    } else {
        pkg_append(&mut bytes, &old, pkg_all(&old));
    }
    "#;
    fixture::run(&editor(body), &input)
}

#[test]
fn previous_lock_bytes_are_exact_and_only_a_missing_name_means_absence() {
    let lock = fs::read("examples/offline/Xeno.lock").unwrap();
    assert_eq!(prior(b"src\0Xeno.toml\0", None).unwrap(), b"absent");
    assert_eq!(prior(b"src\0Xeno.lock\0", Some(&lock)).unwrap(), lock);
    let err = prior(b"Xeno.lock\0", None).unwrap_err();
    assert!(err.contains("cannot read ./Xeno.lock"), "{err}");
    let err = prior(b"src\0Xeno.lock", None).unwrap_err();
    assert!(err.contains("invalid directory listing"), "{err}");
}

fn plan(
    manifest: &[u8],
    previous: Option<&[u8]>,
    update: bool,
    inputs: &[u8],
) -> Result<Vec<u8>, String> {
    let mut input = Vec::new();
    fixture::send(&mut input, b".");
    fixture::send(&mut input, manifest);
    if let Some(lock) = previous {
        fixture::send(&mut input, lock);
    } else {
        input.extend(u16::MAX.to_le_bytes());
    }
    input.extend(inputs);
    let body = format!(
        "let manifest = fixture_bytes();
         let previous = fixture_bytes();
         let bytes = project_plan(&root, &manifest, &previous, {update});"
    );
    fixture::run(&editor(&body), &input)
}

#[test]
fn an_explicit_update_validates_old_lock_structure_before_reading_packages() {
    let lock = fs::read_to_string("examples/offline/Xeno.lock").unwrap();
    let manifest = fs::read("examples/offline/Xeno.toml").unwrap();
    for previous in [
        String::new(),
        lock.replace("format = 1", "format = 2"),
        lock.replace("path:scale", "path:"),
        lock.replace("units/1.2.0", "units/1.3.0"),
        lock.replace("checksum", "unknown"),
        lock.replace("[\"scale\", \"units\"]", "[\"units\"]"),
    ] {
        let err = plan(&manifest, Some(previous.as_bytes()), true, b"").unwrap_err();
        assert!(err.starts_with("#error project "), "{err}");
    }
}

fn app_files(root: &Path) -> Vec<u8> {
    let mut input = Vec::new();
    fixture::read(&mut input, "./src", b"main.xeno\0");
    fixture::read(
        &mut input,
        "./src/main.xeno",
        &fs::read(root.join("src/main.xeno")).unwrap(),
    );
    input
}

fn locked_units(root: &Path) -> (Vec<u8>, Vec<u8>) {
    project::init(root, "answer").unwrap();
    let manifest = root.join("Xeno.toml");
    let text = format!("{}units = \"1\"\n", fs::read_to_string(&manifest).unwrap());
    fs::write(&manifest, &text).unwrap();
    package(root, "vendor/units/1.0.0", "units", "1.0.0", "");
    project::resolve(&manifest, LockMode::Default).unwrap();
    package(root, "vendor/units/1.9.0", "units", "1.9.0", "");
    (text.into_bytes(), fs::read(root.join("Xeno.lock")).unwrap())
}

fn units_files(root: &Path, version: &str) -> Vec<u8> {
    let mut input = app_files(root);
    fixture::read(&mut input, "./vendor/units", b"1.0.0\x001.9.0\0");
    vendor(&mut input, root, "units", version);
    input
}

#[test]
fn updates_select_the_highest_release_and_preserve_unchanged_lock_text() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (manifest, original) = locked_units(root);
    let files = units_files(root, "1.9.0");
    let upgraded = plan(&manifest, Some(&original), true, &files).unwrap();
    assert_ne!(upgraded, original);
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), original);
    project::resolve(&root.join("Xeno.toml"), LockMode::Update).unwrap();
    assert_eq!(upgraded, fs::read(root.join("Xeno.lock")).unwrap());
    assert_eq!(plan(&manifest, None, false, &files).unwrap(), upgraded);
    let noted = [b"# pinned by hand\n".as_slice(), &upgraded].concat();
    assert_eq!(plan(&manifest, Some(&noted), true, &files).unwrap(), noted);
}
