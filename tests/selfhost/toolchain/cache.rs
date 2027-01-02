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

#[test]
fn equivalent_format_tokens_have_distinct_validated_cache_entries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("cache");
    let lock = project.join("Xeno.lock");
    let text = fs::read_to_string(&lock).unwrap();
    let image = project.join(".xeno/answer");
    built(build(dir, &tool, &cache, &[]), false);
    let expected = fs::read(&image).unwrap();
    for (token, hit) in [
        ("0b0_1", false),
        ("0b0_1", true),
        ("+1", false),
        ("1", true),
    ] {
        let changed = text.replacen("format = 1", &format!("format = {token}"), 1);
        fs::write(&lock, &changed).unwrap();
        built(build(dir, &tool, &cache, &[]), hit);
        assert!(fs::read(&image).unwrap() == expected);
        assert_eq!(fs::read_to_string(&lock).unwrap(), changed);
    }
    let invalid = text.replacen("format = 1", "format = 0b0__1", 1);
    fs::write(&lock, &invalid).unwrap();
    let refusal = build(dir, &tool, &cache, &[]);
    assert_eq!(refusal.status.code(), Some(1), "{refusal:?}");
    assert_eq!(refusal.stdout, b"#error project unsupported lock format\n");
    assert!(fs::read(&image).unwrap() == expected);
    assert_eq!(fs::read_to_string(&lock).unwrap(), invalid);
    assert_eq!(fs::read_dir(cache).unwrap().count(), 3);
}

fn one_record(dir: &Path) -> std::path::PathBuf {
    let records = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(records.len(), 1, "{records:?}");
    records[0].clone()
}

#[test]
fn cache_writes_never_replace_explicit_products_or_an_existing_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let cache = dir.join("storage");
    built(build(dir, &tool, &cache, &[]), false);
    let record = one_record(&cache);
    let expected = fs::read(dir.join("demo/.xeno/answer")).unwrap();
    fs::remove_file(&record).unwrap();
    let destination = format!(
        "./storage/../storage/{}",
        record.file_name().unwrap().to_str().unwrap()
    );
    built(build(dir, &tool, &cache, &["-o", &destination]), false);
    assert_eq!(fs::metadata(&record).unwrap().len(), expected.len() as u64);
    assert!(fs::read(&record).unwrap() == expected);
    for (index, bytes) in [
        b"".as_slice(),
        b"ordinary file",
        b"unrelated application with its own data..."
            .repeat(31)
            .as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&record, bytes).unwrap();
        built(build(dir, &tool, &cache, &[]), index != 0);
        assert_eq!(fs::read(&record).unwrap(), bytes);
        assert!(fs::read(dir.join("demo/.xeno/answer")).unwrap() == expected);
    }
}

#[test]
fn a_cache_collision_cannot_rewrite_the_verifier_or_suppress_a_new_proof() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let cache = dir.join("cache");
    built(build(dir, &tool, &cache, &[]), false);
    let record = one_record(&cache);
    let solver = super::executable("z3");
    let wrapper = format!(
        "#!/bin/sh\nprintf x >> runs\nexec \"{}\" \"$@\"\n",
        solver.display()
    );
    let alias = dir.join("z3");
    symlink(&record, &alias).unwrap();
    for path in [Some(&record), Some(&alias), None] {
        fs::write(&record, &wrapper).unwrap();
        fs::set_permissions(&record, fs::Permissions::from_mode(0o700)).unwrap();
        let mut cmd = Command::new(&tool);
        cmd.current_dir(dir)
            .env_clear()
            .env("TMPDIR", dir)
            .env("PATH", dir)
            .env("XENO_CACHE_DIR", &cache)
            .args(["build", "demo", "--locked", "--verified"]);
        if let Some(selected) = path {
            cmd.arg("--solver").arg(selected);
        }
        let result = cmd.output().unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(fs::read(&record).unwrap().len(), wrapper.len());
        assert_eq!(fs::read_to_string(&record).unwrap(), wrapper);
    }
    assert_eq!(fs::read(dir.join("runs")).unwrap(), b"xxx");
}

#[test]
fn cached_elf_and_wasm_are_distinct_and_proofs_are_always_fresh() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("storage");
    let solver = super::executable("z3");
    let solver = solver.to_str().unwrap();
    for (emit, name) in [
        (&[][..], "answer"),
        (&["--emit", "wasm"][..], "answer.wasm"),
    ] {
        built(build(dir, &tool, &cache, emit), false);
        let destination = project.join(".xeno").join(name);
        let artifact = fs::read(&destination).unwrap();
        fs::remove_file(&destination).unwrap();
        for flag in ["--verified", "--total"] {
            let args = [emit, &[flag, "--solver", solver]].concat();
            let result = build(dir, &tool, &cache, &args);
            assert!(
                String::from_utf8_lossy(&result.stdout).contains("checked "),
                "{result:?}"
            );
            built(result, true);
            assert!(fs::read(&destination).unwrap() == artifact);
            fs::write(&destination, b"last known good").unwrap();
            let denied = build(
                dir,
                &tool,
                &cache,
                &[emit, &[flag, "--solver", "/bin/false"]].concat(),
            );
            assert!(!denied.status.success(), "{denied:?}");
            assert_eq!(fs::read(&destination).unwrap(), b"last known good");
        }
        built(build(dir, &tool, &cache, emit), true);
        let output = if emit.is_empty() {
            run(dir, &destination, &[])
        } else {
            Command::new("node")
                .args(["--liftoff-only", "scripts/wasm.cjs"])
                .arg(&destination)
                .output()
                .unwrap()
        };
        assert_eq!(success(output), b"42\n");
    }
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 2);
    let dep = project.join("scale/src/lib.xeno");
    fs::write(&dep, "pub fn twice()->i64 ensures result == 28;{return 3;}").unwrap();
    let result = build(dir, &tool, &cache, &["--total", "--solver", solver]);
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stdout).contains("counterexample"),
        "{result:?}"
    );
    assert_eq!(
        success(run(dir, &project.join(".xeno/answer"), &[])),
        b"42\n"
    );
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 2);
}

#[test]
fn a_corrupt_or_misplaced_record_is_preserved_and_the_next_build_can_reuse_fresh_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("store");
    built(build(dir, &tool, &cache, &[]), false);
    let slot = one_record(&cache);
    let product = project.join(".xeno/answer");
    let original = fs::read(&product).unwrap();
    let mut corrupt = fs::read(&slot).unwrap();
    corrupt[0] ^= 1;
    fs::write(&slot, &corrupt).unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    assert!(fs::read(&slot).unwrap() == corrupt);
    assert!(fs::read(&product).unwrap() == original);
    built(build(dir, &tool, &cache, &[]), true);
    let recovery = fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p != &slot)
        .unwrap();
    let good = fs::read(&recovery).unwrap();
    fs::write(&slot, &good).unwrap();
    let source = project.join("src/main.xeno");
    let saved = fs::read(&source).unwrap();
    fs::write(&source, "fn main()->i64{return 11;}").unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    let other = fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p != &slot && p != &recovery)
        .unwrap();
    let moved = fs::read(other).unwrap();
    fs::write(&recovery, &moved).unwrap();
    fs::write(source, saved).unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    assert!(fs::read(&slot).unwrap() == good && fs::read(&recovery).unwrap() == moved);
    assert!(fs::read(&product).unwrap() == original);
    built(build(dir, &tool, &cache, &[]), true);
}

#[test]
fn private_cache_directories_must_be_separate_from_all_packages() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    fs::rename(project.join("scale"), dir.join("other")).unwrap();
    for filename in ["Xeno.toml", "Xeno.lock"] {
        let path = project.join(filename);
        let old = fs::read_to_string(&path).unwrap();
        fs::write(
            path,
            old.replace("path:scale", "path:../other")
                .replace("path = \"scale\"", "path = \"../other\""),
        )
        .unwrap();
    }
    let cache = dir.join("demo-extra");
    built(build(dir, &tool, &cache, &[]), false);
    let product = project.join(".xeno/answer");
    fs::write(&product, b"old").unwrap();
    let shared = dir.join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o770)).unwrap();
    symlink(&cache, dir.join("alias")).unwrap();
    for bad in [
        Path::new("relative").to_owned(),
        dir.join("demo"),
        dir.join("demo/.bad"),
        dir.join("./other/sub"),
        dir.join("demo-extra/../sibling"),
        dir.join("alias/sub"),
        dir.join("alias"),
        shared,
    ] {
        let result = build(dir, &tool, &bad, &[]);
        assert!(!result.status.success(), "{bad:?} {result:?}");
        assert_eq!(fs::read(&product).unwrap(), b"old");
    }
    for path in ["demo/.bad", "other/sub", "sibling", "demo-extra/sub"] {
        assert!(!dir.join(path).exists(), "{path}");
    }
    built(build(dir, &tool, &cache, &[]), true);

    let lock = project.join("Xeno.lock");
    let text = fs::read_to_string(&lock).unwrap();
    fs::write(
        &lock,
        text.replace("path:../other", r"path:\x2e.\u002foth\x65r"),
    )
    .unwrap();
    let previous = fs::read(&product).unwrap();
    let hidden = dir.join("other/cache");
    let denied = build(dir, &tool, &hidden, &[]);
    assert_eq!(denied.status.code(), Some(1));
    assert!(
        String::from_utf8(denied.stdout)
            .unwrap()
            .contains("cache must be outside all packages")
    );
    assert!(!hidden.exists());
    assert!(fs::read(&product).unwrap() == previous);
}

#[test]
fn compiler_identity_uses_the_entire_running_image_and_the_locked_project_root() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("store");
    built(build(dir, &tool, &cache, &[]), false);
    let other = dir.join("copy");
    fs::copy(&tool, &other).unwrap();
    built(build(dir, &other, &cache, &[]), true);
    fs::OpenOptions::new()
        .append(true)
        .open(&other)
        .unwrap()
        .write_all(b"new compiler")
        .unwrap();
    built(build(dir, &other, &cache, &[]), false);
    built(build(dir, &other, &cache, &[]), true);
    let moved = dir.join("elsewhere");
    fs::create_dir(&moved).unwrap();
    fs::rename(&project, moved.join("demo")).unwrap();
    built(build(&moved, &tool, &cache, &[]), false);
    built(build(&moved, &tool, &cache, &[]), true);
    fs::rename(moved.join("demo"), &project).unwrap();
    built(build(dir, &tool, &cache, &[]), true);
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 3);
}

#[test]
fn a_matching_cache_record_must_be_private_and_have_exactly_one_name() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let cache = dir.join("store");
    built(build(dir, &tool, &cache, &[]), false);
    let slot = one_record(&cache);
    let original = fs::read(&slot).unwrap();
    let alias = dir.join("alias");
    fs::hard_link(&slot, &alias).unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    fs::remove_file(&slot).unwrap();
    symlink(&alias, &slot).unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    assert!(slot.is_symlink());
    fs::rename(&alias, &slot).unwrap();
    fs::set_permissions(&slot, fs::Permissions::from_mode(0o620)).unwrap();
    built(build(dir, &tool, &cache, &[]), false);
    assert_eq!(
        fs::metadata(&slot).unwrap().permissions().mode() & 0o777,
        0o620
    );
    fs::set_permissions(&slot, fs::Permissions::from_mode(0o600)).unwrap();
    built(build(dir, &tool, &cache, &[]), true);
    assert!(fs::read(&slot).unwrap() == original);
    assert_eq!(one_record(&cache), slot);
}

#[test]
fn simultaneous_builders_can_publish_the_same_snapshot_to_independent_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("store");
    let mut cold = 0;
    std::thread::scope(|scope| {
        let workers = (0..8)
            .map(|i| {
                let tool = &tool;
                let cache = &cache;
                scope.spawn(move || build(dir, tool, cache, &["-o", &format!("app-{i}")]))
            })
            .collect::<Vec<_>>();
        for worker in workers {
            let result = worker.join().unwrap();
            if !String::from_utf8_lossy(&result.stderr).contains("cached ") {
                cold += 1;
            }
            success(result);
        }
    });
    assert!(cold >= 1);
    built(build(dir, &tool, &cache, &[]), true);
    let image = project.join(".xeno/answer");
    assert_eq!(success(run(dir, &image, &[])), b"42\n");
    let expected = fs::read(image).unwrap();
    for i in 0..8 {
        assert!(fs::read(dir.join(format!("app-{i}"))).unwrap() == expected);
    }
}

#[test]
fn ordinary_cache_hits_cannot_skip_lock_validation_or_change_other_output_formats() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let project = dir.join("demo");
    copy_project(Path::new("examples/offline"), &project);
    let cache = dir.join("cache");
    built(build(dir, &tool, &cache, &[]), false);
    let record = one_record(&cache);
    let executable = project.join(".xeno/answer");
    let original = fs::read(&executable).unwrap();
    let lock = project.join("Xeno.lock");
    let saved = fs::read(&lock).unwrap();
    fs::write(&lock, "format = 2\n").unwrap();
    let rejected = build(dir, &tool, &cache, &[]);
    assert!(!rejected.status.success(), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("#error"));
    assert!(fs::read(&executable).unwrap() == original);
    fs::write(&lock, &saved).unwrap();
    built(build(dir, &tool, &cache, &[]), true);
    for flags in [
        &["--emit", "obj", "-o", "relocatable.o"][..],
        &["--emit", "c", "-o", "source.c"],
        &["--release", "-o", "optimized"],
        &["--allow-ffi", "-o", "foreign"],
    ] {
        built(build(dir, &tool, &cache, flags), false);
    }
    assert_eq!(one_record(&cache), record);
    assert!(fs::read(dir.join("source.c")).unwrap().is_ascii());
    assert_eq!(
        &fs::read(dir.join("relocatable.o")).unwrap()[16..18],
        &[1, 0]
    );
    for name in ["optimized", "foreign"] {
        assert_eq!(success(run(dir, &dir.join(name), &[])), b"42\n");
    }
}
