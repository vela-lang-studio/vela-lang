#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

#[path = "support/axioms.rs"]
mod axioms;

#[path = "support/child.rs"]
mod child;

const REGION: &str = include_str!("../bootstrap/linker/region.xeno");
const EXPORTED: &str = concat!(
    "pub extern \"C\" ",
    include_str!("../bootstrap/linker/region.xeno")
);

fn range_cases() -> String {
    let mut source = String::from("fn main() {\n");
    let edges = [i64::MIN, -1, 0, 1, 2, 4096, i64::MAX - 1, i64::MAX];
    for limit in edges {
        for offset in edges {
            for size in edges {
                let end = i128::from(offset) + i128::from(size);
                let expected = if offset >= 0 && size >= 0 && end <= i128::from(limit) {
                    end
                } else {
                    -1
                };
                source.push_str(&format!(
                    "assert link_region_end({limit}, {offset}, {size}) == {expected};\n"
                ));
            }
        }
    }
    source.push_str("return; }");
    source
}

#[test]
fn link_ranges_accept_exact_ends_and_reject_overflowing_intervals() {
    xeno::compile(&format!("{REGION}{}", range_cases()))
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap();
}

#[test]
fn the_region_contract_rejects_false_positives_and_false_negatives() {
    let (contract, _) = EXPORTED.split_once('{').unwrap();
    for replacement in ["return -1;", "return 0;", "return offset;"] {
        let changed = format!("{contract}{{ {replacement} }}");
        let error = xeno::compile(&changed).unwrap().verify_total().unwrap_err();
        assert!(
            error
                .message
                .contains("postcondition obligation counterexample"),
            "{error:?}"
        );
    }
    xeno::compile(EXPORTED).unwrap().verify_total().unwrap();
}

#[test]
fn the_hand_proof_certifies_an_unconditional_range_check() {
    let proof = fs::read_to_string("proof/LinkRegion.lean").unwrap();
    let scope = fs::read_to_string("proof/LinkRegionSpec.lean").unwrap();
    let certificate = xeno::certify(EXPORTED, Some(&proof)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Range.lean");
    fs::write(&path, format!("{}\n{scope}", certificate.lean)).unwrap();
    let checked = child::output(Command::new("lean").arg("-DwarningAsError=true").arg(path));
    axioms::check(checked, &["Xeno.object_correct", "Xeno.regionResult"]);
}

fn run(dir: &Path, tool: &str, args: &[&str]) -> Output {
    child::output(
        Command::new(dir.join(tool))
            .current_dir(dir)
            .args(args)
            .env_clear()
            .env("PATH", "/nonexistent")
            .env("TMPDIR", dir)
            .env("XDG_CACHE_HOME", dir),
    )
}

fn exercise_linked_checker(dir: &Path) {
    let signature = REGION.lines().next().unwrap();
    let probe = format!("extern \"C\" {signature};\n{}", range_cases());
    fs::write(dir.join("probe.xeno"), probe).unwrap();
    let reject = format!("pub extern \"C\" {signature} {{ return -1; }}");
    fs::write(dir.join("reject.xeno"), reject).unwrap();
    for command in [
        &[
            "build",
            "probe.xeno",
            "--emit",
            "obj",
            "--allow-ffi",
            "-o",
            "probe.o",
        ][..],
        &[
            "link", "--emit", "exe", "probe.o", "region.o", "-o", "probe",
        ],
        &["build", "reject.xeno", "--emit", "obj", "-o", "reject.o"],
        &[
            "link", "--emit", "exe", "xeno.o", "reject.o", "-o", "reject",
        ],
    ] {
        let result = run(dir, "plain", command);
        assert!(result.status.success(), "{command:?} {result:?}");
    }
    let probe = run(dir, "probe", &[]);
    assert!(probe.status.success(), "{probe:?}");
    // Substituting the definition must affect an actual compiler link.
    let rejected = run(
        dir,
        "reject",
        &["link", "--emit", "exe", "probe.o", "region.o", "-o", "bad"],
    );
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert_eq!(rejected.stdout, b"#error link invalid link input range\n");
    assert!(!dir.join("bad").exists());
}

#[test]
fn the_rebuilt_tool_calls_the_certified_region_checker() {
    let dir = tempfile::tempdir().unwrap();
    let driver = dir.path().join("driver");
    let tool = dir.path().join("rebuild");
    let seed = env!("CARGO_BIN_EXE_xeno");
    let source = child::output(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
    assert!(source.status.success(), "{source:?}");
    fs::write(dir.path().join("driver.xeno"), source.stdout).unwrap();
    let built = child::output(Command::new(seed).current_dir(dir.path()).args([
        "build",
        "driver.xeno",
        "-o",
        "driver",
    ]));
    assert!(built.status.success(), "{built:?}");
    let replay = child::output(
        Command::new("python3")
            .arg("scripts/bootstrap-verified-core.py")
            .arg(driver)
            .args(["--seed", seed, "-o"])
            .arg(&tool),
    );
    assert!(replay.status.success(), "{replay:?}");
    for name in ["region.o", "Region.lean", "xeno.o", "xeno"] {
        let emitted = fs::read(tool.join(name)).unwrap();
        let repeated = fs::read(tool.join("rebuilt").join(name)).unwrap();
        assert!(emitted == repeated, "rebuilt {name} differs");
    }
    let mut replay = fs::read(tool.join("Region.lean")).unwrap();
    replay.extend_from_slice(include_bytes!("../proof/LinkRegionSpec.lean"));
    assert!(fs::read(tool.join("RegionSpec.lean")).unwrap() == replay);
    exercise_linked_checker(&tool);
    let application = child::output(
        Command::new(tool.join("xeno"))
            .env_remove("XENO_CACHE_DIR")
            .args(["build", "examples/offline", "--locked", "-o"])
            .arg(tool.join("answer")),
    );
    assert!(application.status.success(), "{application:?}");
    let answer = child::output(&mut Command::new(tool.join("answer")));
    assert!(answer.status.success(), "{answer:?}");
    assert_eq!(answer.stdout, b"42\n");
}
