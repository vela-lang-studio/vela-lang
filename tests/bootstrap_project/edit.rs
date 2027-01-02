use super::{fixture, resolver};
use std::fs;
use xeno::project;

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
