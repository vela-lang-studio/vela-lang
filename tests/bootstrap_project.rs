use std::fs;
use xeno::project::{self, LockMode};

#[path = "bootstrap_project/fixture.rs"]
mod fixture;
use fixture::{checksum, file_sequence, offline, read, send};

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "bootstrap_project/stages.rs"]
mod stages;

fn bundle(input: &[u8]) -> Result<Vec<u8>, String> {
    fixture::run(&loader_source(), input)
}

// Supply file reads to an ordinary Xeno program and check the requested paths.
const HOST: &str = concat!(
    include_str!("bootstrap_project/files.xeno"),
    include_str!("bootstrap_project/bundle.xeno")
);

fn loader_source() -> String {
    let project = fixture::project_source();
    format!("{project}\n{HOST}")
}

#[test]
fn a_seed_locked_application_preserves_exact_source_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let mut input = Vec::new();
    send(&mut input, b".");
    for file in ["Xeno.lock", "Xeno.toml", "src/main.xeno"] {
        read(
            &mut input,
            &format!("./{file}"),
            &fs::read(root.join(file)).unwrap(),
        );
    }
    let output = bundle(&input).unwrap();
    let main = fs::read_to_string(root.join("src/main.xeno")).unwrap();
    assert_eq!(
        output,
        format!("#!xeno-project-v1\n1\nanswer {} 0\n{main}\n", main.len()).as_bytes()
    );
}

fn single(name: &str, version: &str) -> Vec<u8> {
    single_with_source(name, version, b"fn main() { return; }")
}

fn single_with_source(name: &str, version: &str, source: &[u8]) -> Vec<u8> {
    let identity = format!("name = \"{name}\"\nversion = \"{version}\"\n");
    let lock = format!("format = 1\n[[package]]\n{identity}source = \".\"\ndependencies = []\n");
    let manifest = format!("[package]\n{identity}");
    let mut input = Vec::new();
    send(&mut input, b".");
    read(&mut input, "./Xeno.lock", lock.as_bytes());
    read(&mut input, "./Xeno.toml", manifest.as_bytes());
    read(&mut input, "./src/main.xeno", source);
    input
}

#[test]
fn lock_names_cannot_change_frames_or_shadow_builtins() {
    for name in [
        "x 0 1", "", "a/b", "0abc", "λ", "foo-bar", "fn", "u32", "bytes", "fs", "env", "process",
    ] {
        assert!(
            bundle(&single(name, "0.1.0"))
                .unwrap_err()
                .contains("package name"),
            "{name:?}"
        );
    }
    assert!(bundle(&single("_app42", "0.1.0")).is_ok());
}

#[test]
fn a_matching_but_invalid_locked_version_is_rejected() {
    for version in [
        "1.0",
        "01.2.3",
        "1.0.0/x",
        "1.0.0-",
        "1.0.0-rc.00",
        "1.0.0+ab.",
        "1.0.0+",
        "18446744073709551616.0.0",
        "1.2.3-0.abc+012",
        "18446744073709551615.0.0",
    ] {
        let actual = bundle(&single("demo", version));
        assert_eq!(
            actual.is_ok(),
            semver::Version::parse(version).is_ok(),
            "{version}: {actual:?}"
        );
        if let Err(reason) = actual {
            assert!(reason.contains("version"), "{reason}");
        }
    }
}

#[test]
fn invalid_path_sources_are_rejected_before_any_manifest_is_opened() {
    let original = fs::read_to_string("examples/offline/Xeno.lock").unwrap();
    for path in [
        "path:",
        "path:/tmp/scale",
        r"path:\x2ftmp/scale",
        r"path:\U0000002f",
    ] {
        let mut input = Vec::new();
        send(&mut input, b".");
        let lock = original.replace("path:scale", path);
        read(&mut input, "./Xeno.lock", lock.as_bytes());
        let err = bundle(&input).unwrap_err();
        assert!(err.contains("invalid path source in lock"), "{err}");
    }
}

#[test]
fn a_path_library_precedes_its_consumer_and_preserves_non_ascii_source_without_a_final_lf() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "answer").unwrap();
    project::init_library(&root.join("units"), "units").unwrap();
    let lib = "// 数值\r\npub fn value() -> i64 { return 42; }";
    let main = "fn main() -> i64 { return units::value(); }\n";
    fs::write(root.join("units/src/lib.xeno"), lib).unwrap();
    fs::write(root.join("src/main.xeno"), main).unwrap();
    project::edit_dependency(
        &root.join("Xeno.toml"),
        "units",
        project::DependencyEdit::Path {
            dir: std::path::Path::new("units"),
            version: None,
        },
    )
    .unwrap();
    let input = file_sequence(
        root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "units/Xeno.toml",
            "units/src/lib.xeno",
        ],
    );
    let output = bundle(&input).unwrap();
    assert_eq!(
        output,
        format!(
            "#!xeno-project-v1\n2\nunits {} 0\n{lib}\nanswer {} 1 0\n{main}\n",
            lib.len(),
            main.len()
        )
        .as_bytes()
    );
}

#[test]
fn distinct_names_with_the_same_hash_keep_their_edges_and_versions() {
    let mut input = Vec::new();
    send(&mut input, b".");
    let lock = r#"format = 1
[[package]]
name = 'Aa'
version = '1.0.0'
source = 'path:a'
dependencies = []
[[package]]
name = 'BB'
version = '2.0.0'
source = 'path:b'
dependencies = []
[[package]]
name = 'answer'
version = '0.1.0'
source = '.'
dependencies = ['Aa', 'BB']
"#;
    read(&mut input, "./Xeno.lock", lock.as_bytes());
    let mut sources = Vec::new();
    read(&mut sources, "./src/main.xeno", b"app");
    for (dir, name, version) in [("b", "BB", 2), ("a", "Aa", 1)] {
        read(
            &mut sources,
            &format!("./{dir}/Xeno.toml"),
            format!("[package]\nname='{name}'\nversion='{version}.0.0'").as_bytes(),
        );
        read(
            &mut sources,
            &format!("./{dir}/src/lib.xeno"),
            name.as_bytes(),
        );
    }
    for deps in [
        "BB={path='b',version='2'}\nAa={path='a',version='1'}",
        "BB.version='2'\nAa.path='a'\nBB.path='b'\nAa.version='1'",
    ] {
        let mut files = input.clone();
        let manifest = format!("[package]\nname='answer'\nversion='0.1.0'\n[dependencies]\n{deps}");
        read(&mut files, "./Xeno.toml", manifest.as_bytes());
        files.extend_from_slice(&sources);
        assert_eq!(
            bundle(&files).unwrap(),
            b"#!xeno-project-v1\n3\nAa 2 0\nAa\nBB 2 0\nBB\nanswer 3 2 0 1\napp\n"
        );
    }
}

#[test]
fn shared_sibling_library_paths_resolve_from_the_declaring_package() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    project::init(&root, "answer").unwrap();
    for name in ["units", "maths"] {
        project::init_library(&tmp.path().join(name), name).unwrap();
    }
    for (dir, child) in [("maths", "units"), ("app", "units"), ("app", "maths")] {
        project::edit_dependency(
            &tmp.path().join(dir).join("Xeno.toml"),
            child,
            project::DependencyEdit::Path {
                dir: std::path::Path::new(&format!("../{child}")),
                version: None,
            },
        )
        .unwrap();
    }
    let input = file_sequence(
        &root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "../maths/Xeno.toml",
            "../maths/src/lib.xeno",
            "../units/Xeno.toml",
            "../units/src/lib.xeno",
        ],
    );
    let output = bundle(&input).unwrap();
    let lib = fs::read_to_string(tmp.path().join("units/src/lib.xeno")).unwrap();
    let main = fs::read_to_string(root.join("src/main.xeno")).unwrap();
    assert_eq!(output, format!("#!xeno-project-v1\n3\nunits {} 0\n{lib}\nmaths {} 1 0\n{lib}\nanswer {} 2 1 0\n{main}\n",lib.len(),lib.len(),main.len()).as_bytes());
}

#[test]
fn pinned_vendor_contents_are_checked_before_any_bundle_bytes_are_emitted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "demo").unwrap();
    let vendor = "vendor/units/1.2.0";
    let units = root.join(vendor);
    fs::create_dir_all(units.join("src")).unwrap();
    for file in ["Xeno.toml", "src/lib.xeno"] {
        fs::copy(
            std::path::Path::new("examples/offline")
                .join(vendor)
                .join(file),
            units.join(file),
        )
        .unwrap();
    }
    project::edit_dependency(
        &root.join("Xeno.toml"),
        "units",
        project::DependencyEdit::Vendor("=1.2.0"),
    )
    .unwrap();
    for changed in [false, true] {
        if changed {
            fs::write(
                units.join("src/lib.xeno"),
                "pub fn base() -> i64 { return 15; }",
            )
            .unwrap();
        }
        let mut input = file_sequence(
            root,
            &[
                "Xeno.lock",
                "Xeno.toml",
                "src/main.xeno",
                "vendor/units/1.2.0/Xeno.toml",
                "vendor/units/1.2.0/src/lib.xeno",
            ],
        );
        let manifest = fs::read(units.join("Xeno.toml")).unwrap();
        let source = fs::read(units.join("src/lib.xeno")).unwrap();
        checksum(&mut input, &manifest, &source);
        if changed {
            assert!(bundle(&input).unwrap_err().contains("checksum mismatch"));
        } else {
            let output = String::from_utf8(bundle(&input).unwrap()).unwrap();
            assert!(output.starts_with("#!xeno-project-v1\n2\nunits "));
            assert!(output.contains(" 1 0\nfn main()"));
        }
    }
}

#[test]
fn offline_example_satisfies_all_incoming_requirements_in_seed_order() {
    let (input, expected) = offline();
    assert_eq!(bundle(&input).unwrap(), expected);
}

fn constrained(version: &str, requirement: &str) -> Vec<u8> {
    let lib = format!("name = \"units\"\nversion = \"{version}\"\n");
    let root = "name = \"app\"\nversion = \"1.0.0\"\n";
    let lock = format!(
        "format = 1\n[[package]]\n{lib}source = \"path:units\"\ndependencies = []\n[[package]]\n{root}source = \".\"\ndependencies = [\"units\"]\n"
    );
    let manifest = format!(
        "[package]\n{root}[dependencies]\nunits = {{version = \"{requirement}\", path = \"units\"}}"
    );
    let mut input = Vec::new();
    send(&mut input, b".");
    read(&mut input, "./Xeno.lock", lock.as_bytes());
    read(&mut input, "./Xeno.toml", manifest.as_bytes());
    read(&mut input, "./src/main.xeno", b"fn main() { return; }");
    read(
        &mut input,
        "./units/Xeno.toml",
        format!("[package]\n{lib}").as_bytes(),
    );
    read(
        &mut input,
        "./units/src/lib.xeno",
        b"pub fn nop() { return; }",
    );
    input
}

fn compare_requirements(versions: &[&str], requirements: &[&str]) {
    for version in versions {
        let pinned = semver::Version::parse(version).unwrap();
        for req in requirements {
            let expected = semver::VersionReq::parse(req).is_ok_and(|r| r.matches(&pinned));
            let actual = bundle(&constrained(version, req));
            assert_eq!(actual.is_ok(), expected, "{version} {req:?}: {actual:?}");
        }
    }
}

#[test]
fn tabs_in_decoded_requirements_cannot_act_as_version_separators() {
    for req in [r"\t1", r"1,\t<2", r"\x091", "1, \t<2", r"*\u0009"] {
        let decoded: toml::Table = format!("req=\"{req}\"").parse().unwrap();
        assert!(semver::VersionReq::parse(decoded["req"].as_str().unwrap()).is_err());
        let error = bundle(&constrained("1.0.0", req)).unwrap_err();
        assert!(error.contains("version"), "{req:?}: {error}");
    }
}

#[test]
fn wildcard_and_partial_requirements_match_the_seed() {
    compare_requirements(
        &["0.0.1", "0.2.3", "1.0.0", "1.2.3", "1.3.0+meta", "2.0.0"],
        &[
            "*",
            "x",
            "X",
            "1.*",
            "1.*.*",
            "=1.2.x",
            ">=1.2.*, <2",
            "~1.2",
            "^0",
            "^0.2",
            "^0.0.1",
            "1.2",
            "1.2.*",
            "^1.2.*",
            "<=1.2",
            " > 1.0, < 2 ",
            "=1.2.3+foo",
            "",
            ">=1,",
            "1.*.2",
            "01",
            "1.2.3.4",
            "1 || 2",
            ">=*",
            "*, >=1",
            "1.2.*-beta",
        ],
    );
}

#[test]
fn prerelease_identifiers_follow_semantic_order_and_require_an_opted_in_core() {
    compare_requirements(
        &[
            "1.2.3-alpha",
            "1.2.3-alpha.1",
            "1.2.3-beta.2",
            "1.2.3-beta.10+dev",
            "1.2.3-beta.a",
            "1.2.3-rc",
            "1.2.3",
            "1.2.4-alpha.1",
            "1.3.0",
            "2.0.0",
        ],
        &[
            "*",
            "1",
            "=1.2.3-beta.10",
            "~1.2.3-alpha.1",
            "^1.2.3-beta.2",
            ">1.2.3-beta.9, <2",
            ">=1.2.3-alpha, <1.2.3",
            "<=1.2.3-rc+z",
            "<1.2.3-beta.3",
            ">=1.2.3-alpha, <=1.2",
            ">=1.2.3-alpha, =1.2",
            ">=1.2.3-alpha, >=1.2",
            ">=1.2.3-alpha, ^1.2",
            "1.2-alpha",
        ],
    );
}

#[test]
fn file_reads_distinguish_missing_empty_and_invalid_utf8() {
    let mut missing = Vec::new();
    send(&mut missing, b".");
    send(&mut missing, b"./Xeno.lock");
    missing.extend(u16::MAX.to_le_bytes());
    for source in [
        &[0xff][..],
        &[0xe2, 0x82],
        &[0xed, 0xa0, 0x80],
        &[0xc0, 0x80],
        &[0xf4, 0x90, 0x80, 0x80],
    ] {
        let input = single_with_source("answer", "1.0.0", source);
        assert!(bundle(&input).unwrap_err().contains("UTF-8"));
    }
    let empty = single_with_source("answer", "1.0.0", b"");
    assert_eq!(
        bundle(&empty).unwrap(),
        b"#!xeno-project-v1\n1\nanswer 0 0\n\n"
    );
    assert!(
        bundle(&missing)
            .unwrap_err()
            .contains("cannot read ./Xeno.lock")
    );
}

#[test]
fn escaped_manifest_keys_and_values_select_the_same_seed_locked_library() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    project::init_library(&root.join("ÿ你🌟"), "units").unwrap();
    let manifest = r#"["p\x61ckage"]
"n\u0061me" = "a\x70p"
version = "1\u002e0.0"
["dependen\U00000063ies"]
"u\x6eits"."pa\u0074h" = "\xFF\u4f60\U0001F31F"
units.version = "\x5e0.1"
"#;
    let path = root.join("Xeno.toml");
    fs::write(&path, manifest).unwrap();
    project::resolve(&path, LockMode::Default).unwrap();
    let files = file_sequence(
        root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "ÿ你🌟/Xeno.toml",
            "ÿ你🌟/src/lib.xeno",
        ],
    );
    let frame = String::from_utf8(bundle(&files).unwrap()).unwrap();
    assert!(frame.starts_with("#!xeno-project-v1\n2\nunits "));
    assert!(frame.contains("\napp "));
}

#[test]
fn escaped_lock_entries_are_validated_and_open_the_decoded_package() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    project::init_library(&root.join("units"), "units").unwrap();
    let manifest = root.join("Xeno.toml");
    project::edit_dependency(
        &manifest,
        "units",
        project::DependencyEdit::Path {
            dir: std::path::Path::new("units"),
            version: None,
        },
    )
    .unwrap();
    let path = root.join("Xeno.lock");
    let lock = fs::read_to_string(&path)
        .unwrap()
        .replace("format =", r#""fo\x72mat" ="#)
        .replace("[[package]]", r#"[["pac\u006bage"]]"#)
        .replace("name =", r#""\u006eame" ="#)
        .replace("\"units\"", r#""un\x69ts""#)
        .replace("path:units", r"path:\U00000075nits")
        .replace("0.1.0", r"0.\x31.0");
    fs::write(path, lock).unwrap();
    project::resolve(&manifest, LockMode::Locked).unwrap();
    let files = file_sequence(
        root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "units/Xeno.toml",
            "units/src/lib.xeno",
        ],
    );
    let frame = String::from_utf8(bundle(&files).unwrap()).unwrap();
    assert!(frame.starts_with("#!xeno-project-v1\n2\nunits "));
    assert!(frame.contains("\napp "));
}

#[test]
fn multiline_values_preserve_path_bytes_and_trim_only_continuations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    let path = root.join("Xeno.toml");
    for (token, dir) in [
        ("\"\"\"\r\none\\ \t\r\n  \r\n\ttwo\"\"\"", "onetwo"),
        ("\"\"\"one\r\ntwo\"\"\"", "one\r\ntwo"),
        ("\"\"\"one\"\"two\"\"\"\"\"", "one\"\"two\"\""),
        ("'''\none\\\ntwo'''", "one\\\ntwo"),
        ("'''one''two''''", "one''two'"),
    ] {
        project::init_library(&root.join(dir), "units").unwrap();
        let text = format!(
            "package.name=\"\"\"a\\\n pp\"\"\"\npackage.version='''\r\n0.1.0'''\ndependencies.units.path={token}\n"
        );
        fs::write(&path, text).unwrap();
        project::resolve(&path, LockMode::Default).unwrap();
        let files = file_sequence(
            root,
            &[
                "Xeno.lock",
                "Xeno.toml",
                "src/main.xeno",
                &format!("{dir}/Xeno.toml"),
                &format!("{dir}/src/lib.xeno"),
            ],
        );
        let frame = String::from_utf8(bundle(&files).unwrap()).unwrap();
        assert!(frame.starts_with("#!xeno-project-v1\n2\nunits "), "{token}");
    }
}

#[test]
fn comments_literal_strings_crlf_and_multiline_arrays_preserve_paths_and_pins() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    project::init_library(&root.join("a#b"), "units").unwrap();
    let manifest = "\u{feff}# heading\r\n\t[package] # app\r\nname='app'\r\nversion='1.0.0'\r\n\r\n[dependencies]\r\n'units' = {path='a#b', version='^0.1'} # note";
    fs::write(root.join("Xeno.toml"), manifest).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    let path = root.join("Xeno.lock");
    let lock = fs::read_to_string(&path)
        .unwrap()
        .replace("[\"units\"]", "[\n 'units', # one edge\n]")
        .replace("format = 1", "# generated\nformat = 1 # version")
        .replace('\n', "\r\n");
    fs::write(path, lock).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Locked).unwrap();
    let input = file_sequence(
        root,
        &[
            "Xeno.lock",
            "Xeno.toml",
            "src/main.xeno",
            "a#b/Xeno.toml",
            "a#b/src/lib.xeno",
        ],
    );
    let output = String::from_utf8(bundle(&input).unwrap()).unwrap();
    assert!(output.starts_with("#!xeno-project-v1\n2\nunits "));
}

#[test]
fn lock_fields_are_keyed_but_unknown_duplicate_or_absent_fields_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    let lock = root.join("Xeno.lock");
    let header = "format=1\n[[package]]\ndependencies=[]\nsource='.'\nversion='0.1.0'\n";
    for (line, accepted) in [
        ("name='app'", true),
        ("name='app'\nextra='ignored'", false),
        ("name='app'\nname='app'", false),
        ("name='app'\nsource='.'", false),
        ("name='app'\ndependencies=[]", false),
        ("name='app'\nchecksum=''", false),
        ("name='app'\nversion='0.1.0'", false),
        ("", false),
    ] {
        fs::write(&lock, format!("{header}{line}\n")).unwrap();
        let seed = project::resolve(&root.join("Xeno.toml"), LockMode::Locked);
        assert_eq!(seed.is_ok(), accepted, "{line}: {seed:?}");
        let actual = bundle(&file_sequence(
            root,
            &["Xeno.lock", "Xeno.toml", "src/main.xeno"],
        ));
        assert_eq!(actual.is_ok(), accepted, "{line}: {actual:?}");
    }
}

#[test]
fn reordered_tables_and_dependency_sections_preserve_the_same_manifest_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    project::init(root, "app").unwrap();
    project::init_library(&root.join("units"), "units").unwrap();
    let manifest = root.join("Xeno.toml");
    project::edit_dependency(
        &manifest,
        "units",
        project::DependencyEdit::Path {
            dir: std::path::Path::new("units"),
            version: None,
        },
    )
    .unwrap();
    let id = "[ package ]\nversion='0.1.0'\nname='app'\n";
    let dep = "[dependencies.units]\nversion='0.1'\npath='units'\n";
    for (text, ok) in [
        (format!("{dep}{id}"), true),
        (format!("{id}{dep}"), true),
        (
            format!(
                "dependencies = {{\n units = {{ # library\n path = 'units',\n version='0.1',\n }},\n}}\n{id}"
            ),
            true,
        ),
        (
            format!("'package' = {{ name='app', # current\n version =\n'0.1.0', }}\n{dep}"),
            true,
        ),
        (
            format!(
                "\u{feff}package . 'version' = '0.1.0' # release\r\n\"package\".name='app'\r\n{dep}"
            ),
            true,
        ),
        (
            format!("[dependencies]\nunits={{path='units'}}\n{id}"),
            true,
        ),
        (format!("{id}{dep}path='units'\n"), false),
        (format!("{id}{dep}typo='ignored'\n"), false),
        (format!("{id}{dep}{dep}"), false),
        (format!("{id}name='app'\n{dep}"), false),
        (
            format!("package.name='app'\npackage.typo='0.1.0'\n{dep}"),
            false,
        ),
        (
            format!("package={{name='app',version='0.1.0',name='app'}}\n{dep}"),
            false,
        ),
        (
            format!("package={{version='0.1.0'}}\npackage.name='app'\n{dep}"),
            false,
        ),
        (
            format!("package.name='app'\npackage={{version='0.1.0'}}\n{dep}"),
            false,
        ),
        (format!("unknown.table='bad'\n{id}{dep}"), false),
        (format!("dependencies={{units.path='units'\n{id}"), false),
        (
            format!("{id}[dependencies]\nunits={{path='units', bad='ignored'}}\n"),
            false,
        ),
        (id.to_owned(), false),
    ] {
        fs::write(&manifest, &text).unwrap();
        let seed = project::resolve(&manifest, LockMode::Locked);
        assert_eq!(seed.is_ok(), ok, "{text}: {seed:?}");
        let input = file_sequence(
            root,
            &[
                "Xeno.lock",
                "Xeno.toml",
                "src/main.xeno",
                "units/Xeno.toml",
                "units/src/lib.xeno",
            ],
        );
        let actual = bundle(&input);
        assert_eq!(actual.is_ok(), ok, "{text}: {actual:?}");
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn both_second_generation_compilers_load_the_graph_and_name_a_bad_vendor_pin() {
    let (input, expected) = offline();
    let mut stale = input.clone();
    let field = b"checksum = \"";
    let index = stale.windows(field.len()).position(|w| w == field).unwrap() + field.len();
    stale[index] = if stale[index] == b'0' { b'1' } else { b'0' };
    let reason = "#error project vendor checksum mismatch for vendor:units/1.2.0\n";
    stages::generations(
        &loader_source(),
        &[(&input, 0, &expected), (&stale, 1, reason.as_bytes())],
    );
    assert_eq!(bundle(&stale).unwrap_err(), reason);
}

#[test]
fn stale_or_malformed_edges_cannot_authorize_reads_from_the_lock_alone() {
    let root = std::path::Path::new("examples/offline");
    let lock = fs::read_to_string(root.join("Xeno.lock")).unwrap();
    let parents = "[\"scale\", \"units\"]";
    for (old, new, reason) in [
        (
            parents,
            "[\"scale\"]",
            "dependency missing from lock for units",
        ),
        (parents, "[\"units\"]", "unreachable"),
        (parents, "[\"scale\", \"scale\"]", "duplicate or unordered"),
        (parents, "[\"units\", \"scale\"]", "duplicate or unordered"),
        (
            "dependencies = []",
            "dependencies = [\"scale\"]",
            "precede its consumer",
        ),
        ("[\"units\"]", "[\"scale\"]", "precede its consumer"),
        ("path:scale", "path:../other", "path differs from lock"),
        (
            "vendor:units/1.2.0",
            "vendor:units/1.3.0",
            "invalid vendor source",
        ),
    ] {
        let mut input = Vec::new();
        send(&mut input, b".");
        read(
            &mut input,
            "./Xeno.lock",
            lock.replacen(old, new, 1).as_bytes(),
        );
        // No dependency files are offered by this host.
        for file in ["Xeno.toml", "src/main.xeno"] {
            read(
                &mut input,
                &format!("./{file}"),
                &fs::read(root.join(file)).unwrap(),
            );
        }
        let message = bundle(&input).unwrap_err();
        assert!(message.contains(reason), "{old} to {new}: {message}");
    }
}
