use std::fs;
use xeno::project::{self, LockMode};

#[path = "bootstrap_project/fixture.rs"]
mod fixture;

#[path = "bootstrap_project/edit.rs"]
mod edit;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "bootstrap_project/stages.rs"]
mod stages;

fn resolver(entry: &str) -> String {
    let project = fixture::project_source();
    let lock = fs::read_to_string("bootstrap/project/lock.xeno").unwrap();
    let files = include_str!("bootstrap_project/files.xeno");
    let main = include_str!("bootstrap_project/bundle.xeno").replace("project_bundle", entry);
    let list = r#"
fn project_list(path: &Vec<i64>) -> Vec<i64> {
    fixture_expect(path);
    return fixture_bytes();
}
"#;
    format!("{project}\n{lock}\n{files}\n{list}\n{main}")
}

#[test]
fn tree_lists_only_direct_dependencies_in_the_seed_order() {
    let (input, _) = fixture::offline();
    let graph = run_app("project_tree", input).unwrap();
    assert_eq!(
        graph,
        b"units 1.2.0\nscale 1.0.0 -> units\nanswer 0.1.0 -> scale, units\n"
    );
}

#[test]
fn creating_a_lock_for_a_single_application_matches_the_seed_byte_for_byte() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    let input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
    let lock = run_app("project_lock", input).unwrap();
    assert!(!root.join("Xeno.lock").exists());
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}

#[test]
fn dotted_dependencies_and_inline_requirements_lock_like_the_seed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    package(root, "local", "scale", "1.0.0", "");
    package(root, "vendor/units/1.2.0", "units", "1.2.0", "");
    let path = root.join("Xeno.toml");
    for text in [
        "package.version='0.1.0'\ndependencies.units = '^1.0'\npackage.name='app'\n\
         'dependencies' . \"scale\" = { path = 'local', version = '^1' }",
        "dependencies = { 'units' = {version='^1.0'}, scale = { path='local', version='^1' } }\n\
         package = { name = 'app', version = '0.1.0' }",
        "dependencies.scale.version='1'\npackage.name='app'\ndependencies.units.version='1'\n\
         dependencies.'scale'.path='local'\npackage.version='0.1.0'",
        "package = {name='app', version='0.1.0'}\n[dependencies]\n\
         scale.path='local'\nunits='1'\nscale.version='1'",
        "package = {name='app', version='0.1.0'}\n\
         dependencies = { scale.path='local', units='1', scale . version='1' }",
    ] {
        fs::write(&path, text).unwrap();
        project::resolve(&path, LockMode::Default).unwrap();
        let mut input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
        fixture::read(&mut input, "./vendor/units", b"1.2.0\0");
        vendor(&mut input, root, "units", "1.2.0");
        for file in ["local/Xeno.toml", "local/src/lib.xeno"] {
            fixture::read(
                &mut input,
                &format!("./{file}"),
                &fs::read(root.join(file)).unwrap(),
            );
        }
        let locked = run_app("project_lock", input).unwrap();
        assert_eq!(locked, fs::read(root.join("Xeno.lock")).unwrap(), "{text}");
    }
}

#[test]
fn a_missing_decoded_path_is_reported_on_one_line_with_control_bytes_escaped() {
    let mut input = Vec::new();
    fixture::send(&mut input, b".");
    fixture::read(
        &mut input,
        "./Xeno.toml",
        br#"package.name = "app"
package.version = "0.1.0"
dependencies.units.path = "a\\b\e\t\r\n\x7f\u4f60"
"#,
    );
    fixture::read(&mut input, "./src/main.xeno", b"fn main() { return; }");
    fixture::send(
        &mut input,
        "./a\\b\u{1b}\t\r\n\u{7f}你/Xeno.toml".as_bytes(),
    );
    input.extend(u16::MAX.to_le_bytes());
    let error = run_app("project_lock", input).unwrap_err();
    assert_eq!(
        error,
        "#error project cannot read ./a\\x5cb\\x1b\\x09\\x0d\\x0a\\x7f你/Xeno.toml\n"
    );
}

#[test]
fn a_shared_path_library_is_locked_once_before_both_requesters() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    project::init(&root, "answer").unwrap();
    project::init_library(&root.join("scale"), "scale").unwrap();
    project::init_library(&tmp.path().join("units"), "units").unwrap();
    fs::write(root.join("Xeno.toml"), "[dependencies]\nunits={path='../units'}\nscale={path='./scale/'}\n[package]\nname='answer'\nversion='0.1.0'").unwrap();
    fs::write(root.join("scale/Xeno.toml"), "[package]\nname='scale'\nversion='1.0.0'\n[dependencies.units]\npath='../../units'\nversion='^0.1'").unwrap();
    let input = fixture::file_sequence(
        &root,
        &[
            "Xeno.toml",
            "src/main.xeno",
            "../units/Xeno.toml",
            "../units/src/lib.xeno",
            "scale/Xeno.toml",
            "scale/src/lib.xeno",
        ],
    );
    let lock = run_app("project_lock", input).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}

fn offline_lock(versions: &[u8]) -> Vec<u8> {
    offline_lock_for(include_bytes!("../examples/offline/Xeno.toml"), versions)
}

fn offline_lock_for(manifest: &[u8], versions: &[u8]) -> Vec<u8> {
    let root = std::path::Path::new("examples/offline");
    let mut input = Vec::new();
    fixture::send(&mut input, b".");
    fixture::read(&mut input, "./Xeno.toml", manifest);
    fixture::read(
        &mut input,
        "./src/main.xeno",
        include_bytes!("../examples/offline/src/main.xeno"),
    );
    fixture::read(&mut input, "./vendor/units", versions);
    vendor(&mut input, root, "units", "1.2.0");
    for path in ["scale/Xeno.toml", "scale/src/lib.xeno"] {
        fixture::read(
            &mut input,
            &format!("./{path}"),
            &fs::read(root.join(path)).unwrap(),
        );
    }
    input
}

#[test]
fn offline_lock_is_recreated_from_the_original_sources_and_local_vendor_directory() {
    let input = offline_lock(b"1.2.0\0");
    let lock = run_app("project_lock", input).unwrap();
    assert_eq!(lock, fs::read("examples/offline/Xeno.lock").unwrap());
}

#[test]
fn vendor_choice_uses_semantic_order_and_ignores_unrelated_directory_entries() {
    for entries in [
        b"1.1.20\x001.2.0\x002.0.0\x001.3.0-rc.1\x00README\x00".as_slice(),
        b"1.3.0-rc.1\x002.0.0\x001.2.0\x001.1.20\x00",
        b".git\x001.2.0\x001.02.0\x001.2.0.0\x0018446744073709551616.0.0\x00\xff\x00",
    ] {
        let lock = run_app("project_lock", offline_lock(entries)).unwrap();
        assert_eq!(lock, fs::read("examples/offline/Xeno.lock").unwrap());
    }
}

fn package(root: &std::path::Path, dir: &str, name: &str, version: &str, deps: &str) {
    let path = root.join(dir);
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(
        path.join("Xeno.toml"),
        format!("[package]\nname='{name}'\nversion='{version}'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    fs::write(
        path.join("src/lib.xeno"),
        "pub fn value() -> i64 { return 42; }",
    )
    .unwrap();
}

fn vendor(input: &mut Vec<u8>, root: &std::path::Path, name: &str, version: &str) {
    let dir = format!("vendor/{name}/{version}");
    let manifest = fs::read(root.join(&dir).join("Xeno.toml")).unwrap();
    let source = fs::read(root.join(&dir).join("src/lib.xeno")).unwrap();
    fixture::read(input, &format!("./{dir}/Xeno.toml"), &manifest);
    fixture::read(input, &format!("./{dir}/src/lib.xeno"), &source);
    fixture::checksum(input, &manifest, &source);
}

#[test]
fn vendor_build_metadata_breaks_precedence_ties_in_the_same_order_as_the_seed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\nunits='=1.2.0'",
    )
    .unwrap();
    let mut listing = b" notes\0".to_vec();
    for version in [
        "1.2.0",
        "1.2.0+099",
        "1.2.0+2",
        "1.2.0+9",
        "1.2.0+99",
        "1.2.0+99.1",
    ] {
        package(
            root,
            &format!("vendor/units/{version}"),
            "units",
            version,
            "",
        );
        listing.extend(version.bytes());
        listing.push(0);
    }
    let mut input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
    fixture::read(&mut input, "./vendor/units", &listing);
    vendor(&mut input, root, "units", "1.2.0+099");
    let lock = run_app("project_lock", input).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}

fn run_app(entry: &str, input: Vec<u8>) -> Result<Vec<u8>, String> {
    fixture::run(&resolver(entry), &with_sources(input, b"main.xeno\0"))
}

fn with_sources(mut input: Vec<u8>, sources: &[u8]) -> Vec<u8> {
    let root_len = usize::from(u16::from_le_bytes([input[0], input[1]]));
    let rest = input.split_off(2 + root_len);
    fixture::read(&mut input, "./src", sources);
    input.extend(rest);
    input
}

#[test]
fn a_library_root_uses_its_library_source_and_a_dual_root_prefers_main() {
    for dual in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        project::init_library(root, "units").unwrap();
        let (names, source) = if dual {
            fs::write(root.join("src/main.xeno"), "fn main() { return; }").unwrap();
            (b"lib.xeno\0main.xeno\0".as_slice(), "src/main.xeno")
        } else {
            (b"lib.xeno\0".as_slice(), "src/lib.xeno")
        };
        let input = fixture::file_sequence(root, &["Xeno.toml", source]);
        let lock = fixture::run(&resolver("project_lock"), &with_sources(input, names)).unwrap();
        project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
        assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
        let input = fixture::file_sequence(root, &["Xeno.lock", "Xeno.toml", source]);
        let tree = fixture::run(&resolver("project_tree"), &with_sources(input, names)).unwrap();
        assert_eq!(tree, b"units 0.1.0\n");
    }
}

#[test]
fn a_later_constraint_can_reselect_a_shared_vendor_release_without_reopening_the_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(root.join("Xeno.toml"), "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\ntweak={path='tweak'}\nscale={path='scale'}").unwrap();
    package(root, "scale", "scale", "1.0.0", "units='1'");
    package(root, "tweak", "tweak", "1.0.0", "units='=1.1.0'");
    for v in ["1.1.0", "1.9.0"] {
        package(root, &format!("vendor/units/{v}"), "units", v, "");
    }
    let mut input = fixture::file_sequence(
        root,
        &[
            "Xeno.toml",
            "src/main.xeno",
            "tweak/Xeno.toml",
            "tweak/src/lib.xeno",
            "scale/Xeno.toml",
            "scale/src/lib.xeno",
        ],
    );
    fixture::read(&mut input, "./vendor/units", b"1.1.0\x001.9.0\x00");
    vendor(&mut input, root, "units", "1.9.0");
    vendor(&mut input, root, "units", "1.1.0");
    let lock = run_app("project_lock", input).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}

#[test]
fn a_missing_transitive_release_skips_an_unrelated_broken_alternative() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\nalpha='1'",
    )
    .unwrap();
    package(
        root,
        "vendor/alpha/1.9.0",
        "alpha",
        "1.9.0",
        "middle='1'\nabsent='1'",
    );
    package(root, "vendor/alpha/1.0.0", "alpha", "1.0.0", "");
    package(root, "vendor/middle/1.9.0", "middle", "1.9.0", "");
    fs::create_dir(root.join("vendor/middle/1.0.0")).unwrap();
    let mut input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
    for name in ["alpha", "middle"] {
        fixture::read(
            &mut input,
            &format!("./vendor/{name}"),
            b"1.0.0\x001.9.0\x00",
        );
        vendor(&mut input, root, name, "1.9.0");
    }
    let mut absent = input.clone();
    fixture::send(&mut absent, b"./vendor/absent");
    absent.extend(u16::MAX.to_le_bytes());
    let mut inaccessible = absent.clone();
    fixture::read(&mut inaccessible, "./vendor", b"alpha\0middle\0absent\0");
    assert!(
        run_app("project_lock", inaccessible)
            .unwrap_err()
            .contains("cannot list ./vendor/absent")
    );
    fixture::read(&mut absent, "./vendor", b"alpha\0middle\0");
    vendor(&mut absent, root, "alpha", "1.0.0");
    let recovered = run_app("project_lock", absent).unwrap();
    fs::create_dir(root.join("vendor/absent")).unwrap();
    fixture::read(&mut input, "./vendor/absent", b"");
    vendor(&mut input, root, "alpha", "1.0.0");
    let lock = run_app("project_lock", input).unwrap();
    assert_eq!(lock, recovered);
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}

#[test]
fn multiple_valid_solutions_keep_the_same_choice_priority_as_the_seed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\na='1'\nz='1'",
    )
    .unwrap();
    for (name, version, deps) in [
        ("a", "1.9.0", "shared='2'"),
        ("a", "1.0.0", "shared='1'"),
        ("z", "1.9.0", "shared='1'"),
        ("z", "1.0.0", "shared='2'"),
        ("shared", "1.0.0", ""),
        ("shared", "2.0.0", ""),
    ] {
        package(
            root,
            &format!("vendor/{name}/{version}"),
            name,
            version,
            deps,
        );
    }
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let expected = fs::read_to_string(root.join("Xeno.lock")).unwrap();
    assert!(expected.contains("vendor:z/1.9.0") && expected.contains("vendor:a/1.0.0"));
    let mut input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
    for name in ["z", "a"] {
        fixture::read(
            &mut input,
            &format!("./vendor/{name}"),
            b"1.0.0\x001.9.0\x00",
        );
        vendor(&mut input, root, name, "1.9.0");
    }
    fixture::read(&mut input, "./vendor/shared", b"1.0.0\x002.0.0\x00");
    vendor(&mut input, root, "shared", "2.0.0");
    vendor(&mut input, root, "a", "1.0.0");
    vendor(&mut input, root, "shared", "1.0.0");
    assert_eq!(run_app("project_lock", input).unwrap(), expected.as_bytes());
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn both_second_generations_create_seed_locks_and_reject_malformed_listings() {
    let input = with_sources(offline_lock(b"1.2.0\x002.1.0\x001.1.1\x00"), b"main.xeno\0");
    let manifest = b"package.name='answer'\npackage.version='0.1.0'\n\
                     dependencies={scale.path='scale',\nunits='1', scale.version='1',}";
    let mixed = with_sources(offline_lock_for(manifest, b"1.2.0\0"), b"main.xeno\0");
    let invalid = with_sources(offline_lock(b"1.2.0"), b"main.xeno\0");
    let expected = fs::read("examples/offline/Xeno.lock").unwrap();
    stages::generations(
        &resolver("project_lock"),
        &[
            (&input, 0, &expected),
            (&mixed, 0, &expected),
            (&invalid, 1, b"#error project invalid directory listing\n"),
        ],
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn both_second_generations_verify_pins_before_showing_a_tree() {
    let (input, _) = fixture::offline();
    let input = with_sources(input, b"main.xeno\0");
    let mut stale = input.clone();
    let field = b"checksum = \"";
    let index = stale.windows(field.len()).position(|w| w == field).unwrap() + field.len();
    stale[index] = if stale[index] == b'0' { b'1' } else { b'0' };
    stages::generations(
        &resolver("project_tree"),
        &[
            (
                &input,
                0,
                b"units 1.2.0\nscale 1.0.0 -> units\nanswer 0.1.0 -> scale, units\n",
            ),
            (
                &stale,
                1,
                b"#error project vendor checksum mismatch for vendor:units/1.2.0\n",
            ),
        ],
    );
}

#[test]
fn malformed_requests_are_fatal_even_when_an_older_parent_has_no_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\nalpha='1'",
    )
    .unwrap();
    package(
        root,
        "vendor/alpha/1.9.0",
        "alpha",
        "1.9.0",
        "missing='1..0'",
    );
    package(root, "vendor/alpha/1.0.0", "alpha", "1.0.0", "");
    fs::create_dir(root.join("vendor/missing")).unwrap();
    let mut input = fixture::file_sequence(root, &["Xeno.toml", "src/main.xeno"]);
    fixture::read(&mut input, "./vendor/alpha", b"1.9.0\x001.0.0\x00");
    vendor(&mut input, root, "alpha", "1.9.0");
    fixture::read(&mut input, "./vendor/missing", b"");
    vendor(&mut input, root, "alpha", "1.0.0");
    assert!(project::resolve(&root.join("Xeno.toml"), LockMode::Default).is_err());
    let error = run_app("project_lock", input).unwrap_err();
    assert!(error.contains("invalid version"), "{error}");
}

#[test]
fn an_unresolvable_cycle_reports_the_active_chain_without_emitting_partial_lock_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\na={path='a'}",
    )
    .unwrap();
    package(root, "a", "a", "1.0.0", "b={path='../b'}");
    package(root, "b", "b", "1.0.0", "a={path='../a'}");
    let input = fixture::file_sequence(
        root,
        &[
            "Xeno.toml",
            "src/main.xeno",
            "a/Xeno.toml",
            "a/src/lib.xeno",
            "b/Xeno.toml",
            "b/src/lib.xeno",
        ],
    );
    let error = run_app("project_lock", input).unwrap_err();
    assert!(
        error.contains("dependency cycle") && error.contains("a -> b -> a"),
        "{error}"
    );
    assert!(!root.join("Xeno.lock").exists());
}

#[test]
fn conflicts_name_both_requesters_and_never_produce_a_partial_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    fs::write(root.join("Xeno.toml"), "[package]\nname='answer'\nversion='1.0.0'\n[dependencies]\nleft={path='left'}\nright={path='right'}").unwrap();
    package(root, "left", "left", "1.0.0", "units={path='../one'}");
    for dir in ["one", "two"] {
        package(root, dir, "units", "1.0.0", "");
    }
    for (request, reason) in [
        ("units={path='../two'}", "conflicting sources"),
        ("units={path='../one',version='2'}", "version conflict"),
        ("units='1'", "conflicting sources"),
    ] {
        package(root, "right", "right", "1.0.0", request);
        let input = fixture::file_sequence(
            root,
            &[
                "Xeno.toml",
                "src/main.xeno",
                "right/Xeno.toml",
                "right/src/lib.xeno",
                "left/Xeno.toml",
                "left/src/lib.xeno",
                "one/Xeno.toml",
                "one/src/lib.xeno",
            ],
        );
        let error = run_app("project_lock", input).unwrap_err();
        for part in [reason, "units", "left", "right"] {
            assert!(error.contains(part), "{error}");
        }
        assert!(!root.join("Xeno.lock").exists());
    }
}

#[test]
fn failed_reads_and_broken_pins_never_allow_selection_of_an_older_candidate() {
    let mut input = fixture::file_sequence(
        std::path::Path::new("examples/offline"),
        &["Xeno.toml", "src/main.xeno"],
    );
    fixture::read(&mut input, "./vendor/units", b"1.9.0\x001.2.0\x00");
    fixture::send(&mut input, b"./vendor/units/1.9.0/Xeno.toml");
    input.extend(u16::MAX.to_le_bytes());
    let error = run_app("project_lock", input).unwrap_err();
    assert!(
        error.contains("cannot read ./vendor/units/1.9.0/Xeno.toml"),
        "{error}"
    );
    let mut bad = offline_lock(b"1.2.0\x001.1.0\x00");
    let digest = fs::read_to_string("examples/offline/Xeno.lock").unwrap();
    let digest = digest
        .split("checksum = \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let index = bad
        .windows(digest.len())
        .position(|window| window == digest.as_bytes())
        .unwrap();
    bad[index] = b'x';
    let error = run_app("project_lock", bad).unwrap_err();
    assert!(error.contains("invalid checksum"), "{error}");
}

fn selected_bundle(library: bool, input: Vec<u8>, files: &[u8]) -> Result<Vec<u8>, String> {
    let wrapper = format!(
        "fn selected(root:&Vec<i64>) -> Vec<i64> {{ return project_bundle_for(root, {library}); }}"
    );
    fixture::run(
        &format!("{}\n{wrapper}", resolver("selected")),
        &with_sources(input, files),
    )
}

#[test]
fn entry_selection_keeps_the_locked_library_and_application_frames_distinct() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init_library(root, "units").unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let lib = fs::read_to_string(root.join("src/lib.xeno")).unwrap();
    let input = fixture::file_sequence(root, &["Xeno.lock", "Xeno.toml", "src/lib.xeno"]);
    let expected = format!("#!xeno-library-v1\n1\nunits {} 0\n{lib}\n", lib.len());
    assert_eq!(
        selected_bundle(false, input.clone(), b"lib.xeno\0").unwrap(),
        expected.as_bytes()
    );
    let main = "fn main()->i64{return 17;}";
    fs::write(root.join("src/main.xeno"), main).unwrap();
    let dual = b"lib.xeno\0main.xeno\0";
    assert_eq!(
        selected_bundle(true, input, dual).unwrap(),
        expected.as_bytes()
    );
    let input = fixture::file_sequence(root, &["Xeno.lock", "Xeno.toml", "src/main.xeno"]);
    assert_eq!(
        selected_bundle(false, input.clone(), dual).unwrap(),
        format!("#!xeno-project-v1\n1\nunits {} 0\n{main}\n", main.len()).as_bytes()
    );
    let error = selected_bundle(true, input, b"main.xeno\0").unwrap_err();
    assert!(error.contains("src/lib.xeno"), "{error}");
}
