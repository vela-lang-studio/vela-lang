use super::{Path, compile_driver, fs, run, success, tools};

// Every process in the rebuild sees an empty tool search path.
#[test]
fn one_command_rebuilds_and_relinks_the_installed_tool_from_checkout_sources() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let rebuilt = dir.join("一份 rebuild");
    let name = rebuilt.to_str().unwrap();
    let result = run(checkout, &tool, &["bootstrap", "--rebuild", "-o", name]);
    assert_eq!(success(result), b"rebuilt xeno (3 identical generations)\n");
    let installed = fs::read(&tool).unwrap();
    assert!(fs::read(rebuilt.join("xeno")).unwrap() == installed);
    let mut object = None;
    for stage in ["stage1", "stage2", "stage3"] {
        let root = rebuilt.join(stage);
        assert!(fs::read(root.join("xeno")).unwrap() == installed);
        let emitted = fs::read(root.join("xeno.o")).unwrap();
        if let Some(first) = object.as_ref() {
            assert!(&emitted == first);
        }
        object = Some(emitted);
        for file in [
            "Xeno.toml",
            "Xeno.lock",
            "src/main.xeno",
            "wasm/src/lib.xeno",
        ] {
            assert!(
                fs::read(root.join("project").join(file)).unwrap()
                    == fs::read(dir.join("tools").join(file)).unwrap(),
                "{stage} {file}"
            );
        }
        assert!(!root.join("project/.xeno").exists());
    }
    let next = rebuilt.join("xeno");
    let answer = success(run(
        checkout,
        &next,
        &["run", "examples/offline", "--locked"],
    ));
    assert_eq!(answer, b"42\n");
    assert!(
        !run(checkout, &next, &["bootstrap", "--rebuild", "-o", name])
            .status
            .success()
    );
    assert!(fs::read(next).unwrap() == installed);
}

#[test]
fn rebuild_rejects_incomplete_requests_or_inputs_without_publishing_a_compiler() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for args in [
        &["bootstrap", "--rebuild"][..],
        &["bootstrap", "--rebuild", "-o", "-bad"],
        &["bootstrap", "--rebuild", "--rebuild", "-o", "broken"],
        &["bootstrap", "--other", "-o", "broken"],
    ] {
        assert!(!run(dir, &driver, args).status.success(), "{args:?}");
        assert!(!dir.join("-bad").exists());
        assert!(!dir.join("broken").exists());
    }
    let failure = run(dir, &driver, &["bootstrap", "--rebuild", "-o", "broken"]);
    assert_eq!(failure.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&failure.stdout).contains("bootstrap/"),
        "{failure:?}"
    );
    assert!(!dir.join("broken/xeno").exists());
}

#[test]
fn a_generation_with_changed_library_source_cannot_publish_a_rebuild() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for folder in ["bootstrap", "std"] {
        super::copy_project(Path::new(folder), &dir.join(folder));
    }
    super::super::copy_compiler_resources(dir);

    // A deliberate blank line changes the last generation's library source
    // without changing its public signatures or the dependency graph.
    let path = dir.join("bootstrap/cli/bootstrap.xeno");
    let source = fs::read_to_string(&path).unwrap();
    let changed = source.replace(
        "host_create(&file, &source);",
        r#"if host_suffix(dir, "stage3/project/wasm") { vec::push(&mut source, 10); }
           host_create(&file, &source);"#,
    );
    assert_ne!(source, changed);
    fs::write(path, changed).unwrap();
    let result = run(dir, &driver, &["bootstrap", "--rebuild", "-o", "out"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        result.stdout,
        b"#error project bootstrap mismatch in out/stage3/project/wasm/src/lib.xeno\n"
    );
    assert!(dir.join("out/stage3/xeno").exists());
    assert!(!dir.join("out/xeno").exists());
}
