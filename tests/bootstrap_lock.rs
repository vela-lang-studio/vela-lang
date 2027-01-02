use std::fs;
use xeno::project::{self, LockMode};

#[path = "bootstrap_project/fixture.rs"]
mod fixture;

fn resolver(entry: &str) -> String {
    let project = fs::read_to_string("bootstrap/project.xeno").unwrap();
    let lock = fs::read_to_string("bootstrap/lock.xeno").unwrap();
    let files = include_str!("bootstrap_project/files.xeno");
    let main = include_str!("bootstrap_project/bundle.xeno").replace("project_bundle", entry);
    format!("{project}\n{lock}\n{files}\n{main}")
}

#[test]
fn tree_lists_only_direct_dependencies_in_the_seed_order() {
    let (input, _) = fixture::offline();
    let graph = fixture::run(&resolver("project_tree"), &input).unwrap();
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
    let lock = fixture::run(&resolver("project_lock"), &input).unwrap();
    assert!(!root.join("Xeno.lock").exists());
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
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
            "scale/Xeno.toml",
            "scale/src/lib.xeno",
            "../units/Xeno.toml",
            "../units/src/lib.xeno",
        ],
    );
    let lock = fixture::run(&resolver("project_lock"), &input).unwrap();
    project::resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(lock, fs::read(root.join("Xeno.lock")).unwrap());
}
