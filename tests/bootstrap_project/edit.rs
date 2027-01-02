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
        "", "fn", "u64", "math", "env", "fs", "process", "0app", "a/b", "bad\"\n",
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

fn add(manifest: &[u8], name: &[u8], path: &[u8], version: &[u8]) -> Result<Vec<u8>, String> {
    call(
        "let name = fixture_bytes();
         let path = fixture_bytes();
         let req = fixture_bytes();
         let bytes = project_add(&root, &name, &path, &req);",
        &[manifest, name, path, version],
    )
}

#[test]
fn adding_a_vendor_requirement_matches_the_seed_and_keeps_manifest_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    let path = root.join("Xeno.toml");
    for text in [
        "# note\n[package] # app\nname='app'\nversion='0.1.0'\n\n[dependencies]\n",
        "[package]\nname='app'\nversion='0.1.0'",
    ] {
        fs::write(&path, text).unwrap();
        let actual = add(text.as_bytes(), b"units", b"", b">=1.0, <2").unwrap();
        project::edit_dependency(&path, "units", project::DependencyEdit::Vendor(">=1.0, <2"))
            .unwrap();
        assert_eq!(actual, fs::read(&path).unwrap());
    }
}

#[test]
fn a_dotted_dependency_addition_stays_before_the_first_table_header() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    package(root, "scale", "scale", "1.0.0", "");
    let path = root.join("Xeno.toml");
    let text = "dependencies.units = '1' # pin\r\n[package]\r\nname='app'\r\nversion='0.1.0'";
    fs::write(&path, text).unwrap();
    project::edit_dependency(
        &path,
        "scale",
        project::DependencyEdit::Path {
            dir: Path::new("scale"),
            version: Some("^1.0"),
        },
    )
    .unwrap();
    let actual = add(text.as_bytes(), b"scale", b"scale", b"^1.0").unwrap();
    assert_eq!(
        String::from_utf8(actual).unwrap(),
        fs::read_to_string(path).unwrap()
    );
}

#[test]
fn an_inline_addition_keeps_dependencies_in_the_original_table() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    package(root, "scale", "scale", "1.0.0", "");
    let path = root.join("Xeno.toml");
    for deps in [
        "{}",
        "{scale={path='scale'}}",
        "{\r\n scale.path='scale', # path\r\n}",
    ] {
        let text =
            format!("\u{feff}package={{name='app',version='0.1.0'}}\r\ndependencies={deps} # keep");
        fs::write(&path, &text).unwrap();
        project::edit_dependency(&path, "units", project::DependencyEdit::Vendor("^1")).unwrap();
        let actual = add(text.as_bytes(), b"units", b"", b"^1").unwrap();
        assert_eq!(
            String::from_utf8(actual).unwrap(),
            fs::read_to_string(&path).unwrap()
        );
    }
}

#[test]
fn a_path_addition_normalizes_relative_paths_and_respects_bom_crlf_and_no_final_lf() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    project::init(&root, "app").unwrap();
    package(&root, "../my #lib", "units", "1.2.0", "");
    let path = root.join("Xeno.toml");
    let original =
        "\u{feff}# heading\r\n[dependencies]\r\n[package]\r\nname='app'\r\nversion='0.1.0'";
    for version in [None, Some("^1.2")] {
        fs::write(&path, original).unwrap();
        let dir = ".././my #lib///";
        let actual = add(
            original.as_bytes(),
            b"units",
            dir.as_bytes(),
            version.unwrap_or("").as_bytes(),
        )
        .unwrap();
        project::edit_dependency(
            &path,
            "units",
            project::DependencyEdit::Path {
                dir: Path::new(dir),
                version,
            },
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(actual).unwrap(),
            fs::read_to_string(&path).unwrap()
        );
    }
}

#[test]
fn edits_reject_duplicate_entries_or_invalid_inputs_before_returning_bytes() {
    let original = b"[package]\nname='app'\nversion='1.0.0'\n[dependencies]\n'units'='1'\n";
    let duplicate = add(original, b"units", b"", b"1").unwrap_err();
    assert!(duplicate.contains("already exists"), "{duplicate}");
    for suffix in ["units='2'", "broken='1.2oops'", "bad = { unknown='1' }"] {
        let text = [original.as_slice(), suffix.as_bytes()].concat();
        assert!(add(&text, b"scale", b"", b"1").is_err(), "{suffix}");
    }
    for (path, req) in [
        ("", ""),
        ("", "1..2"),
        ("/abs", "1"),
        ("bad/../other", ""),
        (".", ""),
        ("a\0b", ""),
        ("dir", "1\t"),
    ] {
        assert!(
            add(original, b"scale", path.as_bytes(), req.as_bytes()).is_err(),
            "{path:?} {req:?}"
        );
    }
    assert!(add(original, b"io", b"", b"1").is_err());
}

fn remove(manifest: &[u8], name: &[u8]) -> Result<Vec<u8>, String> {
    call(
        "let name=fixture_bytes(); let bytes=project_remove(&root, &name);",
        &[manifest, name],
    )
}

#[test]
fn removal_uses_original_offsets_and_keeps_only_real_comments() {
    let original = "\u{feff}dependencies.\"o\\x6Cd\".path=\"lost\\\"#not a comment\" # path\r\n\
                    package.name=\"a\\u0070p\"\r\ndependencies.keep='1' # keep\r\n\
                    dependencies.\"\\u006fld\".version=\"\\x31\" # version\r\n\
                    package.version='0.1.0'";
    let actual = remove(original.as_bytes(), b"old").unwrap();
    assert_eq!(
        String::from_utf8(actual).unwrap(),
        "\u{feff}package.name=\"a\\u0070p\"\r\ndependencies.keep='1' # keep\r\n\
         package.version='0.1.0'\r\n# path\r\n# version"
    );
}

#[test]
fn removing_interleaved_dotted_fields_keeps_other_packages_and_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    let path = root.join("Xeno.toml");
    let text = "\u{feff}dependencies.old.path='lost#path' # first\r\n\
                package.name='app'\r\ndependencies.units='1' # still here\r\n\
                dependencies.'old'.version='0.1' # last\r\npackage.version='0.1.0'";
    fs::write(&path, text).unwrap();
    project::edit_dependency(&path, "old", project::DependencyEdit::Remove).unwrap();
    let actual = String::from_utf8(remove(text.as_bytes(), b"old").unwrap()).unwrap();
    assert_eq!(
        actual,
        "\u{feff}package.name='app'\r\ndependencies.units='1' # still here\r\n\
         package.version='0.1.0'\r\n# first\r\n# last"
    );
    let expected = fs::read_to_string(&path).unwrap();
    assert_eq!(
        actual.parse::<toml::Table>().unwrap(),
        expected.parse::<toml::Table>().unwrap()
    );
}

#[test]
fn removing_an_inline_entry_keeps_its_siblings_and_all_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    package(root, "scale", "scale", "1.0.0", "");
    let path = root.join("Xeno.toml");
    for deps in [
        "{old='1'}",
        "{old='1',units='1'}",
        "{units='1',old='1'}",
        "{units='1',old={path='lost#dir'},scale.path='scale'}",
        "{old.path='lost#dir',units='1','old'.version='1',}",
        "{units='1', old={ # within\n path='lost#dir',\n } # after\n,scale.path='scale'}",
    ] {
        let text = format!("package={{name='app',version='0.1.0'}}\ndependencies={deps} # keep\n");
        fs::write(&path, &text).unwrap();
        project::edit_dependency(&path, "old", project::DependencyEdit::Remove).unwrap();
        let expected = fs::read_to_string(&path).unwrap();
        let actual = String::from_utf8(remove(text.as_bytes(), b"old").unwrap()).unwrap();
        assert_eq!(
            actual.parse::<toml::Table>().unwrap(),
            expected.parse::<toml::Table>().unwrap(),
            "{text} -> {actual}"
        );
        assert!(!actual.contains("#dir"), "{actual}");
        for note in ["# within", "# after", "# keep"] {
            assert_eq!(
                actual.matches(note).count(),
                text.matches(note).count(),
                "{actual}"
            );
        }
    }
}

#[test]
fn removing_direct_dependencies_never_removes_the_transitive_library() {
    let root = Path::new("examples/offline");
    let main = fs::read(root.join("Xeno.toml")).unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    let reduced = remove(&main, b"units").unwrap();
    assert_eq!(add(&reduced, b"units", b"", b"^1.0").unwrap(), main);
    let err = remove(&reduced, b"units").unwrap_err();
    assert!(err.contains("no direct dependency"), "{err}");
    let mut input = app_files(root);
    for file in ["scale/Xeno.toml", "scale/src/lib.xeno"] {
        fixture::read(
            &mut input,
            &format!("./{file}"),
            &fs::read(root.join(file)).unwrap(),
        );
    }
    fixture::read(&mut input, "./vendor/units", b"1.2.0\0");
    vendor(&mut input, root, "units", "1.2.0");
    let expected = String::from_utf8(lock.clone())
        .unwrap()
        .replace("[\"scale\", \"units\"]", "[\"scale\"]");
    assert_eq!(
        plan(&reduced, Some(&lock), false, &input).unwrap(),
        expected.as_bytes()
    );
    let empty = remove(&reduced, b"scale").unwrap();
    let pruned = plan(&empty, Some(&lock), false, &app_files(root)).unwrap();
    let pruned = String::from_utf8(pruned).unwrap();
    assert!(
        !pruned.contains("scale") && !pruned.contains("units"),
        "{pruned}"
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn both_second_generations_rebuild_the_offline_manifest_from_edits() {
    let body = r#"
    let scale = fixture_bytes();
    let units = fixture_bytes();
    let req = fixture_bytes();
    let vendor = vec::new();
    let initial = project_init_manifest(&root);
    let path = project_add(&initial, &scale, &scale, &req);
    let original = project_add(&path, &units, &vendor, &req);
    let reduced = project_remove(&original, &units);
    let bytes = project_add(&reduced, &units, &vendor, &req);
    "#;
    let mut input = Vec::new();
    for value in ["answer", "scale", "units", "^1.0"] {
        fixture::send(&mut input, value.as_bytes());
    }
    let expected = fs::read("examples/offline/Xeno.toml").unwrap();
    let mut invalid = input.clone();
    invalid[2] = b'0';
    super::stages::generations(
        &editor(body),
        &[
            (&input, 0, &expected),
            (&invalid, 1, b"#error project invalid package name\n"),
        ],
    );
}

#[test]
fn removal_preserves_bom_comments_and_newlines_without_promoting_hashes_in_strings() {
    for (text, name) in [
        (
            "\u{feff}[dependencies.'old'] # source\r\n# note\r\npath='missing#part' # keep\r\n[package]\r\nname='app'\r\nversion='0.1.0'",
            "old",
        ),
        (
            "\u{feff}# source\r\n[package]\r\nname='app'\r\nversion='0.1.0'\r\n[dependencies]\r\n# note\r\n\"old\"={path='missing#part'} # keep",
            "old",
        ),
    ] {
        let bytes = remove(text.as_bytes(), name.as_bytes()).unwrap();
        let result = String::from_utf8(bytes).unwrap();
        assert!(result.starts_with('\u{feff}'), "{result}");
        assert!(!result.ends_with('\n'), "{result}");
        assert!(
            !result.replace("\r\n", "").contains(['\n', '\r']),
            "{result}"
        );
        assert!(
            !result.contains("old") && !result.contains("#part"),
            "{result}"
        );
        for note in ["# source", "# note", "# keep"] {
            assert_eq!(result.matches(note).count(), 1, "{result}");
        }
        assert!(
            add(result.as_bytes(), b"new", b"new", b"").is_ok(),
            "{result}"
        );
    }
    let last = b"[package]\nname='app'\nversion='0.1.0'\n[dependencies]\nold='1'";
    assert!(remove(last, b"old").unwrap().ends_with(b"[dependencies]"));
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

fn plan_input(manifest: &[u8], previous: Option<&[u8]>, inputs: &[u8]) -> Vec<u8> {
    let mut input = Vec::new();
    fixture::send(&mut input, b".");
    fixture::send(&mut input, manifest);
    if let Some(lock) = previous {
        fixture::send(&mut input, lock);
    } else {
        input.extend(u16::MAX.to_le_bytes());
    }
    input.extend(inputs);
    input
}

fn planner(update: bool) -> String {
    editor(&format!(
        "let manifest = fixture_bytes();
         let previous = fixture_bytes();
         let bytes = project_plan(&root, &manifest, &previous, {update});"
    ))
}

fn plan(
    manifest: &[u8],
    previous: Option<&[u8]>,
    update: bool,
    inputs: &[u8],
) -> Result<Vec<u8>, String> {
    fixture::run(&planner(update), &plan_input(manifest, previous, inputs))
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

#[test]
fn a_compatible_pin_is_retained_even_when_a_newer_release_is_available() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (manifest, old) = locked_units(root);
    let files = units_files(root, "1.0.0");
    assert_eq!(plan(&manifest, Some(&old), false, &files).unwrap(), old);
}

#[test]
fn a_missing_or_modified_compatible_release_requires_explicit_update() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (manifest, old) = locked_units(root);
    let mut listing = app_files(root);
    fixture::read(&mut listing, "./vendor/units", b"1.9.0\0");
    let err = plan(&manifest, Some(&old), false, &listing).unwrap_err();
    assert!(err.contains("pinned vendor version is missing"), "{err}");
    fs::write(
        root.join("vendor/units/1.0.0/src/lib.xeno"),
        "pub fn value()->i64{return 7;}",
    )
    .unwrap();
    let files = units_files(root, "1.0.0");
    let err = plan(&manifest, Some(&old), false, &files).unwrap_err();
    assert!(
        err.contains("checksum mismatch for vendor:units/1.0.0"),
        "{err}"
    );
    let mut changed = app_files(root);
    fixture::read(&mut changed, "./vendor/units", b"1.0.0\0");
    vendor(&mut changed, root, "units", "1.0.0");
    assert_ne!(plan(&manifest, Some(&old), true, &changed).unwrap(), old);
}

#[test]
fn new_choices_are_exhausted_before_relaxing_existing_pins() {
    for req in ["1", "=1.2.0"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (_, old) = locked_units(root);
        package(root, "vendor/zoom/1.2.0", "zoom", "1.2.0", "units='1.9'");
        package(root, "vendor/zoom/1.1.0", "zoom", "1.1.0", "units='1'");
        let mut files = app_files(root);
        fixture::read(&mut files, "./vendor/zoom", b"1.2.0\x001.1.0\0");
        vendor(&mut files, root, "zoom", "1.2.0");
        fixture::read(&mut files, "./vendor/units", b"1.9.0\x001.0.0\0");
        vendor(&mut files, root, "units", "1.0.0");
        if req == "1" {
            vendor(&mut files, root, "zoom", "1.1.0");
        } else {
            vendor(&mut files, root, "units", "1.9.0");
        }
        let manifest = root.join("Xeno.toml");
        project::edit_dependency(&manifest, "zoom", project::DependencyEdit::Vendor(req)).unwrap();
        let actual = plan(&fs::read(manifest).unwrap(), Some(&old), false, &files).unwrap();
        assert_eq!(actual, fs::read(root.join("Xeno.lock")).unwrap(), "{req}");
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn both_second_generations_prefer_pins_and_fail_closed_on_changed_content() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (manifest, old) = locked_units(root);
    let keep = plan_input(&manifest, Some(&old), &units_files(root, "1.0.0"));
    let text = String::from_utf8(manifest.clone())
        .unwrap()
        .replace("\"1\"", "\"^1.9\"");
    let upgrade = plan_input(text.as_bytes(), Some(&old), &units_files(root, "1.9.0"));
    fs::write(root.join("Xeno.toml"), text).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let next = fs::read(root.join("Xeno.lock")).unwrap();
    fs::write(root.join("vendor/units/1.0.0/src/lib.xeno"), "// altered\n").unwrap();
    let bad = plan_input(&manifest, Some(&old), &units_files(root, "1.0.0"));
    super::stages::generations(
        &planner(false),
        &[
            (&keep, 0, &old),
            (&upgrade, 0, &next),
            (
                &bad,
                1,
                b"#error project vendor checksum mismatch for vendor:units/1.0.0\n",
            ),
        ],
    );
}
