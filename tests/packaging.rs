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
