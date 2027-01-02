use super::{Path, fs, run, success, tools};

#[test]
fn replay_requires_a_fresh_directory_and_a_real_proof_report() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let help = success(run(dir, &compiler, &["--help"]));
    assert!(String::from_utf8_lossy(&help).contains("bootstrap --replay-core"));
    let target = dir.join("复验 build");
    let root = target.to_str().unwrap();
    for args in [
        &["bootstrap", "--replay-core", "-o"][..],
        &["bootstrap", "--replay-core", "--lean", "lean", "-o", root],
        &[
            "bootstrap",
            "--replay-core",
            "--skip",
            "/bin/true",
            "-o",
            root,
        ],
        &[
            "bootstrap",
            "--replay-core",
            "--lean",
            "/bin/true",
            "-o",
            root,
            "--offline",
        ],
    ] {
        assert!(!run(checkout, &compiler, args).status.success(), "{args:?}");
        assert!(!target.exists());
    }
    let args = [
        "bootstrap",
        "--replay-core",
        "--lean",
        "/bin/true",
        "-o",
        root,
    ];
    let rejected = run(checkout, &compiler, &args);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("axiom"),
        "{rejected:?}"
    );
    assert!(target.is_dir());
    assert!(!target.join("xeno").exists());
    fs::write(target.join("xeno"), b"saved").unwrap();
    let duplicate = run(checkout, &compiler, &args);
    assert_eq!(duplicate.status.code(), Some(1), "{duplicate:?}");
    assert!(
        String::from_utf8_lossy(&duplicate.stdout).contains("cannot create new directory"),
        "{duplicate:?}"
    );
    assert_eq!(fs::read(target.join("xeno")).unwrap(), b"saved");
}

#[test]
fn missing_extended_theorem_fails_before_publishing_the_project_binary() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lean = dir.join("partial-lean");
    fs::write(&lean,
        "#!/bin/sh\n/bin/cat >/dev/null\necho \"'Xeno.object_correct' does not depend on any axioms\"\n"
    ).unwrap();
    fs::set_permissions(&lean, fs::Permissions::from_mode(0o700)).unwrap();
    let root = dir.join("partial");
    let result = run(
        checkout,
        &compiler,
        &[
            "bootstrap",
            "--replay-core",
            "--lean",
            lean.to_str().unwrap(),
            "-o",
            root.to_str().unwrap(),
        ],
    );
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("axiom"),
        "{result:?}"
    );
    assert!(!root.join("xeno").exists());
    assert!(!root.join("region.o").exists());
}

#[test]
fn both_loan_proofs_must_return_complete_ordered_reports_before_publication() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lean = dir.join("incomplete");
    for (case, defect, expected) in [
        ("chain", "/Borrow.Chain.numberedRefines/d", "axiom"),
        ("sites", "/Borrow.Adapter.linkedInputs/d", "axiom"),
        (
            "swapped",
            r"/Borrow.Adapter.adapterCall/{N;s/^\(.*\)\n\(.*\)$/\2\n\1/;}",
            "axiom",
        ),
        ("extra", "/Borrow.Chain.localBounds/p", "extra Lean output"),
        (
            "forbidden",
            "/Borrow.Adapter.linkedAccess/s/propext/sorryAx/",
            "unapproved Lean axiom",
        ),
    ] {
        let script = format!(
            r#"#!/bin/sh
/usr/bin/sed -n "s/^#print axioms \\(.*\\)$/'\\1' depends on axioms: [propext]/p" | /usr/bin/sed '{defect}'
"#
        );
        fs::write(&lean, script).unwrap();
        fs::set_permissions(&lean, fs::Permissions::from_mode(0o700)).unwrap();
        let root = dir.join(case);
        let result = run(
            checkout,
            &compiler,
            &[
                "bootstrap",
                "--replay-core",
                "--lean",
                lean.to_str().unwrap(),
                "-o",
                root.to_str().unwrap(),
            ],
        );
        assert_eq!(result.status.code(), Some(1), "{case}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(expected),
            "{case}: {result:?}"
        );
        for item in [
            "xeno",
            "xeno.o",
            "region.o",
            "loan.o",
            "address.o",
            "RegionSpec.lean",
            "AddressSpec.lean",
            "LoanSpec.lean",
            "LoanImage.lean",
            "LoanChainSpec.lean",
            "LoanAdapterSpec.lean",
        ] {
            assert!(!root.join(item).exists(), "{case} must not publish {item}");
        }
    }
}

#[test]
fn replaying_the_compiler_publishes_only_its_three_checked_functions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lean = super::executable("lean");
    let root = dir.join("三 核");
    let name = root.to_str().unwrap();
    let result = run(
        checkout,
        &compiler,
        &[
            "bootstrap",
            "--replay-core",
            "--lean",
            lean.to_str().unwrap(),
            "-o",
            name,
        ],
    );
    assert!(result.stderr.is_empty(), "{result:?}");
    let report = String::from_utf8(success(result)).unwrap();
    for (function, size) in [
        ("link_region_end", 897),
        ("link_address", 569),
        ("loan_action", 884),
    ] {
        assert!(
            report.contains(&format!("{function}: {size} linked bytes")),
            "{report}"
        );
    }
    let image = fs::read(root.join("xeno")).unwrap();
    use sha2::{Digest, Sha256};
    assert!(report.contains(&format!("linked image sha256 {:x}", Sha256::digest(&image))));
    for name in [
        "RegionSpec.lean",
        "AddressSpec.lean",
        "LoanSpec.lean",
        "LoanChainSpec.lean",
        "LoanAdapterSpec.lean",
        "project/Xeno.lock",
    ] {
        assert!(root.join(name).is_file(), "{name}");
    }
    let independent = success(
        std::process::Command::new("scripts/bootstrap-loan-adapter.py")
            .arg(&root)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .output()
            .unwrap(),
    );
    let evidence = fs::read(root.join("LoanImage.lean")).unwrap();
    assert!(
        evidence == independent,
        "linked caller, adapter or callee input differs"
    );
    let base = fs::read(root.join("LoanSpec.lean")).unwrap();
    let adapter = [
        &base[..],
        include_bytes!("../../../proof/PrivateABI.lean"),
        include_bytes!("../../../proof/LoanAdapter.lean"),
        include_bytes!("../../../proof/LoanSites.lean"),
        &independent,
        include_bytes!("../../../proof/LoanAdapterSpec.lean"),
    ]
    .concat();
    assert!(
        adapter == fs::read(root.join("LoanAdapterSpec.lean")).unwrap(),
        "the standalone proof must contain the same private ABI and observations"
    );
    let tool = root.join("xeno");
    let cmd = [
        "link",
        "--emit",
        "exe",
        "--keep-symbols",
        "xeno.o",
        "region.o",
        "address.o",
        "loan.o",
        "-o",
        "again",
    ];
    success(run(&root, &tool, &cmd));
    assert!(image == fs::read(root.join("again")).unwrap());
    success(run(
        &root,
        &tool,
        &[
            "build",
            "project",
            "--locked",
            "--offline",
            "--allow-ffi",
            "--emit",
            "obj",
            "-o",
            "again.o",
        ],
    ));
    assert!(fs::read(root.join("xeno.o")).unwrap() == fs::read(root.join("again.o")).unwrap());
}

#[test]
fn a_retained_address_call_cannot_disappear_behind_a_valid_function_proof() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    for folder in ["bootstrap", "std"] {
        super::copy_project(Path::new(folder), &dir.join(folder));
    }
    super::super::copy_compiler_resources(dir);
    let file = dir.join("bootstrap/linker/elf64/retained.xeno");
    let source = fs::read_to_string(&file).unwrap();
    let changed = source.replace("link_address(global.address, bss.start)", "global.address");
    assert_ne!(source, changed);
    fs::write(file, changed).unwrap();
    let rejected = |output: &str, reason: &str| {
        let result = run(
            dir,
            &compiler,
            &[
                "bootstrap",
                "--replay-core",
                "--lean",
                "/bin/false",
                "-o",
                output,
            ],
        );
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(reason),
            "{result:?}"
        );
        assert!(!dir.join(output).join("xeno").exists());
    };
    rejected("broken", "unexpected certified call count");

    // Restore the total with a second call in the wrong function.
    let relocations = dir.join("bootstrap/linker/elf64/relocations.xeno");
    let source = fs::read_to_string(&relocations).unwrap();
    let changed = source.replace(
        "link_patch(out, kind,",
        "let extra = link_address(operand, bss);\n        link_patch(out, kind,",
    );
    assert_ne!(source, changed);
    fs::write(relocations, changed).unwrap();
    rejected("misplaced", "unexpected certified caller");
}

#[test]
fn the_linker_checks_signed_displacements_and_ignores_literal_call_bytes_independently() {
    let mut source = String::new();
    for file in include_str!("../../../bootstrap/linker/sources").lines() {
        source.push_str(&fs::read_to_string(format!("bootstrap/linker/{file}")).unwrap());
        source.push('\n');
    }
    source.push_str(include_str!("call_sites.xeno"));
    let program =
        xeno::compile(&source).unwrap_or_else(|e| panic!("{}", e.render("calls", &source)));
    let mut output = Vec::new();
    program.run(&mut &[0][..], &mut output).unwrap();
    assert!(output.is_empty());
    for (mode, message) in [
        (1, "unexpected internal call target"),
        (2, "unexpected internal call target"),
        (3, "unexpected internal call target"),
        (4, "expected a direct call"),
        (5, "unexpected certified call count"),
        (6, "unexpected replay argument forwarding"),
        (7, "unexpected replay argument forwarding"),
    ] {
        output.clear();
        assert!(
            program.run(&mut &[mode][..], &mut output).is_err(),
            "{mode}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output),
            format!("#error link {message}\n"),
            "{mode}"
        );
    }
}

#[test]
fn a_complete_call_sequence_must_stay_inside_its_named_body() {
    let driver = success(
        std::process::Command::new("scripts/bootstrap-native-source.py")
            .arg("--driver")
            .output()
            .unwrap(),
    );
    let driver = String::from_utf8(driver).unwrap();
    let mut probe = driver.replacen("\nfn main() {", "\nfn original_main() {", 1);
    probe.push_str(
        r#"
fn main() {
    let mut labels=vec::new();
    vec::push(&mut labels,3);
    vec::push(&mut labels,10);
    vec::push(&mut labels,97);
    vec::push(&mut labels,0);
    vec::push(&mut labels,67);
    let mut calls=vec::new();
    vec::push(&mut calls,54);
    vec::push(&mut calls,90);
    assert native_caller(&labels,&calls,"a",90,44,8)==10;
    vec::set(&mut labels,1,11);
    assert native_caller(&labels,&calls,"a",90,44,8)==-1;
    assert native_caller(&labels,&calls,"a",90,0,0)==11;
    vec::set(&mut labels,1,10);
    vec::set(&mut labels,4,66);
    assert native_caller(&labels,&calls,"a",90,44,8)==-1;
    vec::set(&mut labels,4,100);
    vec::push(&mut calls,85);
    vec::push(&mut calls,90);
    assert native_caller(&labels,&calls,"a",90,44,8)==-1;
    return;
}
"#,
    );
    let program = xeno::compile(&probe).unwrap_or_else(|e| panic!("{}", e.render("probe", &probe)));
    program.run(&mut &[][..], &mut Vec::new()).unwrap();
}
