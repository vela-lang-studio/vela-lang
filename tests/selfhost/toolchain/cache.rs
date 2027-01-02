use super::{Command, Path, copy_project, fs, run, success, tools};
use std::process::Output;

fn build(dir: &Path, tool: &Path, cache: &Path, args: &[&str]) -> Output {
    Command::new(tool)
        .current_dir(dir)
        .env_clear()
        .env("TMPDIR", dir)
        .env("PATH", "/nonexistent")
        .env("XENO_CACHE_DIR", cache)
        .args(["build", "demo", "--locked", "--offline"])
        .args(args)
        .output()
        .unwrap()
}

fn built(result: Output, hit: bool) {
    let report = String::from_utf8_lossy(&result.stderr);
    assert_eq!(
        report.lines().any(|line| line.starts_with("cached ")),
        hit,
        "{result:?}"
    );
    success(result);
}

#[test]
fn the_same_validated_project_can_recover_an_application_after_the_output_is_removed() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("cache dir");
    let args = &[];
    built(build(dir, &tool, &cache, args), false);
    let image = project.join(".xeno/answer");
    let first = fs::read(&image).unwrap();
    assert_eq!(success(run(dir, &image, &[])), b"42\n");
    fs::remove_file(&image).unwrap();
    built(build(dir, &tool, &cache, args), true);
    assert_eq!(success(run(dir, &image, &[])), b"42\n");
    assert!(fs::read(&image).unwrap() == first);
    let main = project.join("src/main.xeno");
    let source = fs::read(&main).unwrap();
    fs::write(&main, "fn main()->i64{return 17;}").unwrap();
    built(build(dir, &tool, &cache, args), false);
    assert_eq!(success(run(dir, &image, &[])), b"17\n");
    fs::write(&main, source).unwrap();
    built(build(dir, &tool, &cache, &["-o", "copy"]), true);
    assert!(fs::read(dir.join("copy")).unwrap() == first);
    assert_eq!(success(run(dir, &image, &[])), b"17\n");
}
