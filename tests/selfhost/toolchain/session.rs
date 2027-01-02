use super::{Command, Path, Stdio, Write, copy_project, fs, run, success, tools};
use std::io::{BufRead, BufReader};

fn session(dir: &Path, tool: &Path, args: &[&str]) -> std::process::Child {
    Command::new("/usr/bin/timeout")
        .args(["-k", "1s", "30s"])
        .arg(tool)
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("TMPDIR", dir)
        .env("XENO_CACHE_DIR", dir.join("cache"))
        .current_dir(dir)
        .args(["build", "--session"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn a_session_reads_each_locked_snapshot_and_publishes_before_replying() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let mut child = session(dir, &tool, &["demo", "--locked", "--offline"]);
    let mut responses = BufReader::new(child.stdout.take().unwrap()).lines();
    let app = project.join(".xeno/answer");
    let mut build = |request: &[u8]| {
        child.stdin.as_mut().unwrap().write_all(request).unwrap();
        let line = responses.next().expect("missing build response").unwrap();
        let reused = line
            .strip_prefix("built reused=")
            .unwrap_or_else(|| panic!("{line}"));
        let published = fs::read(&app).unwrap();
        success(run(
            dir,
            &tool,
            &["build", "demo", "--locked", "-o", "cold"],
        ));
        assert!(published == fs::read(dir.join("cold")).unwrap());
        fs::remove_file(dir.join("cold")).unwrap();
        reused.parse::<usize>().unwrap()
    };
    assert_eq!(build(b"build\n"), 0);
    assert_eq!(success(run(dir, &app, &[])), b"42\n");
    assert_eq!(build(b"build\n"), 3);
    let leaf = project.join("scale/src/lib.xeno");
    let original = fs::read(&leaf).unwrap();
    fs::write(
        &leaf,
        "fn offset()->i64{return 3;} pub fn twice()->i64{return units::base()*2+offset();}",
    )
    .unwrap();
    assert_eq!(build(b"build\n"), 2);
    // The unchanged caller still checks its original result contract at the new offset.
    let trapped = run(dir, &app, &[]);
    assert!(!trapped.status.success());
    assert!(String::from_utf8_lossy(&trapped.stderr).contains("postcondition failed"));
    fs::write(
        project.join("src/main.xeno"),
        "fn main()->i64{return scale::twice()+units::base();}",
    )
    .unwrap();
    assert_eq!(build(b"build\n"), 1);
    assert_eq!(success(run(dir, &app, &[])), b"45\n");
    fs::write(&leaf, original).unwrap();
    assert_eq!(build(b"build\n"), 2);
    assert_eq!(success(run(dir, &app, &[])), b"42\n");
    fs::write(project.join("src/main.xeno"), "fn main()->i64{return 17;}").unwrap();
    assert_eq!(build(b"build\r\n"), 2);
    assert_eq!(success(run(dir, &app, &[])), b"17\n");
    let lock = project.join("Xeno.lock");
    let text = fs::read_to_string(&lock).unwrap();
    for edited in [
        format!("{text}\n"),
        text.replacen("format = 1", "format = 0o00_1", 1),
        text.replacen("format = 1", "format = +1", 1),
    ] {
        fs::write(&lock, &edited).unwrap();
        assert_eq!(build(b"build\n"), 0);
        assert_eq!(build(b"build\n"), 3);
        assert_eq!(success(run(dir, &app, &[])), b"17\n");
        assert_eq!(fs::read_to_string(&lock).unwrap(), edited);
    }
    child.stdin.take();
    assert!(success(child.wait_with_output().unwrap()).is_empty());
    assert!(responses.next().is_none());
    assert!(!dir.join("cache").exists());
}

#[test]
fn invalid_session_requests_and_conflicting_modes_cannot_publish_an_artifact() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    for exe in [&tool, &dir.join("stage2")] {
        for request in [
            b"build".as_slice(),
            b"build\r",
            b"build now\n",
            b"\n",
            b"build\0\n",
        ] {
            let mut child = session(dir, exe, &["demo", "--locked", "--offline"]);
            child.stdin.take().unwrap().write_all(request).unwrap();
            let result = child.wait_with_output().unwrap();
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(
                result.stdout.starts_with(b"#error project expected"),
                "{result:?}"
            );
        }
        for other in [
            &["--session"][..],
            &["--verified"],
            &["--total"],
            &["--release"],
            &["--emit", "obj"],
            &["--lib"],
            &["--allow-ffi"],
            &["-o", "other"],
        ] {
            let args = [&["build", "demo", "--session"][..], other].concat();
            assert!(!run(dir, exe, &args).status.success(), "{args:?}");
        }
        for command in ["check", "test", "run", "tree", "verify", "lock"] {
            assert!(
                !run(dir, exe, &[command, "demo", "--session"])
                    .status
                    .success(),
                "{command}"
            );
        }
    }
    assert!(!dir.join("other").exists());
    assert!(!project.join(".xeno").exists());
}

#[test]
fn stale_dependencies_abort_a_live_session_without_overwriting_the_previous_build() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let lock = fs::read(project.join("Xeno.lock")).unwrap();
    let mut child = session(dir, &tool, &["demo", "--locked", "--offline"]);
    let mut input = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    input.write_all(b"build\n").unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), "built reused=0");
    let image = project.join(".xeno/answer");
    let prior = fs::read(&image).unwrap();
    fs::write(
        project.join("vendor/units/1.2.0/src/lib.xeno"),
        "pub fn base()->i64{return 40;}",
    )
    .unwrap();
    input.write_all(b"build\nbuild\n").unwrap();
    drop(input);
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let failure = replies.next().unwrap().unwrap();
    assert!(failure.contains("checksum"), "{failure}");
    assert!(replies.next().is_none());
    assert_eq!(fs::read(project.join("Xeno.lock")).unwrap(), lock);
    assert!(fs::read(&image).unwrap() == prior);
    assert_eq!(success(run(dir, &image, &[])), b"42\n");
}

#[test]
fn a_session_never_creates_a_missing_lock_or_consumes_a_single_source_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    fs::remove_file(project.join("Xeno.lock")).unwrap();
    for exe in [&tool, &dir.join("stage2")] {
        for input in ["demo", "demo/Xeno.toml", "demo/src/main.xeno"] {
            let mut child = session(dir, exe, &[input]);
            child.stdin.take().unwrap().write_all(b"build\n").unwrap();
            let result = child.wait_with_output().unwrap();
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(result.stdout.starts_with(b"#error project "), "{result:?}");
            assert!(!project.join("Xeno.lock").exists());
            assert!(!project.join(".xeno").exists());
            assert!(!dir.join(".xeno").exists());
        }
    }
}

#[test]
fn failed_native_builds_locate_the_current_dependency_and_preserve_the_last_image() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let mut child = session(dir, &tool, &["demo", "--locked"]);
    let mut input = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    for expected in [0, 3] {
        input.write_all(b"build\n").unwrap();
        assert_eq!(
            replies.next().unwrap().unwrap(),
            format!("built reused={expected}")
        );
    }
    let image = project.join(".xeno/answer");
    let prior = fs::read(&image).unwrap();
    let text = "// changed\r\npub fn twice() -> i64 {\r\n  return absent;\r\n}";
    fs::write(project.join("scale/src/lib.xeno"), text).unwrap();
    let pos = fs::read(project.join("vendor/units/1.2.0/src/lib.xeno"))
        .unwrap()
        .len()
        + 1
        + text.find("absent").unwrap();
    let line = format!("#error byte {pos} unknown local");
    let location = b"demo/scale/src/lib.xeno:3:10\n";
    for exe in [&tool, &dir.join("stage2")] {
        for mode in ["--emit", "--locked"] {
            let mut args = vec!["build", "demo", mode];
            if mode == "--emit" {
                args.push("obj");
            }
            let failed = run(dir, exe, &args);
            assert_eq!(failed.status.code(), Some(1), "{failed:?}");
            assert_eq!(failed.stdout, format!("\n{line}\n").as_bytes());
            assert!(failed.stderr.starts_with(location), "{failed:?}");
        }
    }
    input.write_all(b"build\nbuild\n").unwrap();
    drop(input);
    let failed = child.wait_with_output().unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert_eq!(replies.next().unwrap().unwrap(), "");
    assert_eq!(replies.next().unwrap().unwrap(), line);
    assert!(replies.next().is_none());
    assert!(failed.stderr.starts_with(location), "{failed:?}");
    assert!(fs::read(&image).unwrap() == prior);
    assert_eq!(success(run(dir, &image, &[])), b"42\n");
}
