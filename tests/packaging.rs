use std::path::Path;

#[test]
fn each_compiler_source_is_selected_by_a_target_and_only_once_per_build() {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;

    fn sources(dir: &Path, files: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                sources(&path, files);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "xeno") {
                files.insert(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("bootstrap");
    fn expand(path: PathBuf) -> Vec<PathBuf> {
        if !path.ends_with("sources") {
            return vec![path];
        }
        fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|name| path.parent().unwrap().join(name))
            .collect()
    }
    let mut targets = std::collections::BTreeMap::new();
    let mut unused = BTreeSet::new();
    sources(&root, &mut unused);
    for target in fs::read_dir(root.join("targets")).unwrap() {
        let target = target.unwrap().path();
        let mut used = BTreeSet::new();
        for path in fs::read_to_string(&target).unwrap().lines() {
            for file in expand(root.join(path)) {
                assert!(file.is_file(), "{target:?} selects missing {file:?}");
                assert!(used.insert(file.clone()), "{target:?} repeats {file:?}");
                unused.remove(&file);
            }
        }
        targets.insert(target, used);
    }
    let mut packages = BTreeSet::new();
    let tools = fs::read_to_string(root.join("toolchain")).unwrap();
    for row in tools.lines() {
        let parts: Vec<_> = row.split(' ').collect();
        let [target, standalone, library] = parts.as_slice() else {
            panic!("invalid compiler package {row}")
        };
        assert!(
            packages.insert(*target),
            "duplicate compiler package {target}"
        );
        let mut selected = if *standalone == "-" {
            BTreeSet::new()
        } else {
            let mut files = targets[&root.join("targets").join(target)].clone();
            assert!(
                files.remove(&root.join(standalone)),
                "missing entry in {target}"
            );
            files
        };
        for replacement in expand(root.join(library)) {
            assert!(
                replacement.is_file() && selected.insert(replacement.clone()),
                "invalid replacement in {target}"
            );
            unused.remove(&replacement);
        }
    }
    assert!(unused.is_empty(), "unselected compiler files: {unused:?}");
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for row in include_str!("../bootstrap/headers")
        .lines()
        .chain(include_str!("../bootstrap/models").lines())
    {
        let fields: Vec<_> = row.split(' ').collect();
        let [owner, name, path] = fields.as_slice() else {
            panic!("invalid compiler resource {row}")
        };
        assert!(packages.contains(owner), "unselected resource {row}");
        assert!(
            names.insert((*owner, *name)),
            "duplicate resource function {row}"
        );
        assert!(
            paths.insert((*owner, *path)),
            "duplicate resource path {row}"
        );
        assert!(
            root.parent().unwrap().join(path).is_file(),
            "missing resource {row}"
        );
    }
}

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

#[test]
fn the_frontend_compiles_in_isolation_and_only_full_bodies_produce_a_program() {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut code = String::from("#![allow(dead_code, unused_imports)]\n");
    for module in ["diagnostic", "frontend", "ir", "stdlib"] {
        let path = if module == "diagnostic" {
            src.join("diagnostic.rs")
        } else {
            src.join(module).join("mod.rs")
        };
        code.push_str(&format!("#[path={path:?}] mod {module};\n"));
    }
    code.push_str(r#"
pub use diagnostic::Diagnostic;
pub use ir::Program;

fn compile(input: &str) -> Result<Program, Diagnostic> {
    frontend::compile(input)
}

fn link_only(source: &str) {
    let modules=[frontend::Module{package:Some(("app","1.0.0")),library:false,dependencies:&[],base:0,source}];
    let plan = frontend::bind(modules, Some(&mut |_,_,_,_|(true, ()))).unwrap();
    let (input, groups) = plan.parts();
    assert_eq!(input.functions.len(), 1);
    assert_eq!(groups.len(), 1);
}
"#);
    let check = |code: &str| {
        std::fs::write(dir.path().join("probe.rs"), code).unwrap();
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .current_dir(dir.path())
            .args([
                "--edition=2024",
                "--crate-type=lib",
                "--emit=metadata",
                "probe.rs",
            ])
            .output()
            .unwrap()
    };
    let ok = check(&code);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let invalid = check(&code.replace("assert_eq!(groups.len(), 1);", "let _: &Program = &input;"));
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("E0308"),
        "{invalid:?}"
    );
}

#[test]
fn output_names_follow_the_selected_format_even_when_the_stem_contains_a_dot() {
    use xeno::{ArtifactFormat as Format, NativeTarget as Native};
    for (format, expected) in [
        (Format::Native(Native::Executable), "tool.test"),
        (Format::Native(Native::Object), "tool.test.o"),
        (Format::Native(Native::ApplicationObject), "tool.test.o"),
        (Format::Native(Native::Freestanding), "tool.test.bare.o"),
        (Format::Native(Native::Static), "libtool.test.a"),
        (Format::Native(Native::Shared), "libtool.test.so"),
        (Format::Wasm, "tool.test.wasm"),
        (Format::C, "tool.test.c"),
        (Format::Header { library: false }, "tool.test.h"),
        (Format::Header { library: true }, "tool.test.xeno.h"),
    ] {
        assert_eq!(format.file_name("tool.test".as_ref()), expected);
    }
}
