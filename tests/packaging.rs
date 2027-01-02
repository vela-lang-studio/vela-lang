use std::path::Path;

#[test]
fn compiler_stages_and_output_formats_have_independent_source_roots() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for stage in [
        "frontend",
        "ir",
        "verification",
        "linker",
        "project",
        "cli",
        "backends",
    ] {
        assert!(
            src.join(stage).join("mod.rs").is_file(),
            "missing compiler stage directory {stage}"
        );
    }
    for backend in [
        "interpreter",
        "x86_64",
        "c",
        "wasm",
        "jit",
        "certified_amd64",
    ] {
        assert!(
            src.join("backends").join(backend).join("mod.rs").is_file(),
            "missing backend directory {backend}"
        );
    }
}

#[test]
fn self_hosted_compilers_share_the_frontend_and_select_one_backend() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("bootstrap");
    for package in [
        "frontend",
        "ir",
        "project",
        "cli",
        "backends/x86_64",
        "backends/c",
    ] {
        let dir = root.join(package);
        assert!(dir.is_dir(), "missing self-hosted package {package}");
        assert!(
            dir.read_dir().unwrap().any(|file| file
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "xeno")),
            "missing sources in {package}"
        );
    }
    let shared = std::fs::read_to_string(root.join("sources")).unwrap();
    for path in shared.lines() {
        assert!(path.starts_with("frontend/") || path.starts_with("ir/"));
        assert!(root.join(path).is_file(), "missing shared source {path}");
    }
}
