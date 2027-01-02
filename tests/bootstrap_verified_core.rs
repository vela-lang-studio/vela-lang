#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, Output},
};

#[path = "support/axioms.rs"]
mod axioms;

#[path = "support/child.rs"]
mod child;

const ADDRESS: &str = include_str!("../bootstrap/linker/elf64/address.xeno");
const LOAN: &str = include_str!("../bootstrap/frontend/loan.xeno");
const REGION: &str = include_str!("../bootstrap/linker/region.xeno");

fn address_cases() -> String {
    let mut source = String::new();
    for address in [i64::MIN, -2147483648, -4097, -2, -1, 0, 1, i64::MAX] {
        for bss in [i64::MIN, -1, 0, 1, 4096, 2147483647, i64::MAX - 1, i64::MAX] {
            let expected = if address >= 0 {
                address
            } else {
                let offset = -(i128::from(address) + 1);
                let Ok(target) = i64::try_from(i128::from(bss) + offset) else {
                    continue;
                };
                if bss < 0 {
                    continue;
                }
                target
            };
            source.push_str(&format!(
                "assert link_address({address}, {bss}) == {expected};\n"
            ));
        }
    }
    source
}

#[test]
fn link_addresses_include_the_last_representable_bss_byte() {
    xeno::compile(&format!("{ADDRESS}fn main(){{{}return;}}", address_cases()))
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap();
}

#[test]
fn bss_addresses_reject_negative_bases_and_unrepresentable_sums() {
    for (code, base) in [(-1, -1), (-2, i64::MAX), (i64::MIN, 1)] {
        let source =
            format!("{ADDRESS}fn main() -> i64 {{ return link_address({code}, {base}); }}");
        let error = xeno::compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(error.message, "precondition failed");
    }
}

#[test]
fn address_contract_preserves_absolute_targets_and_decodes_bss_offsets() {
    check_contract(ADDRESS, &["return address;", "return bss;", "return 0;"]);
}

fn range_cases() -> String {
    let mut source = String::new();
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
    source
}

#[test]
fn link_ranges_accept_exact_ends_and_reject_overflowing_intervals() {
    xeno::compile(&format!("{REGION}fn main(){{{}return;}}", range_cases()))
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap();
}

#[test]
fn the_region_contract_rejects_false_positives_and_false_negatives() {
    check_contract(REGION, &["return -1;", "return 0;", "return offset;"]);
}

fn check_contract(source: &str, replacements: &[&str]) {
    let exported = format!("pub extern \"C\" {source}");
    let (contract, _) = exported.split_once('{').unwrap();
    for replacement in replacements {
        let changed = format!("{contract}{{ {replacement} }}");
        let error = xeno::compile(&changed).unwrap().verify_total().unwrap_err();
        assert!(
            error
                .message
                .contains("postcondition obligation counterexample"),
            "{error:?}"
        );
    }
    xeno::compile(&exported).unwrap().verify_total().unwrap();
}

fn check_proof(source: &str, title: &str, expected: &[&str]) {
    let proof = fs::read_to_string(format!("proof/Link{title}.lean")).unwrap();
    let scope = fs::read_to_string(format!("proof/Link{title}Spec.lean")).unwrap();
    let exported = format!("pub extern \"C\" {source}");
    let certificate = xeno::certify(&exported, Some(&proof)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{title}.lean"));
    fs::write(&path, format!("{}\n{scope}", certificate.lean)).unwrap();
    let checked = child::output(Command::new("lean").arg("-DwarningAsError=true").arg(path));
    axioms::check(checked, expected);
}

#[test]
fn the_hand_proof_certifies_an_unconditional_range_check() {
    check_proof(
        REGION,
        "Region",
        &["Xeno.object_correct", "Xeno.regionResult"],
    );
}

#[test]
fn the_address_proof_covers_relocation_slots_and_invalid_encodings() {
    check_proof(
        ADDRESS,
        "Address",
        &[
            "Xeno.object_correct",
            "Xeno.addressResult",
            "Xeno.bssSymbol",
        ],
    );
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

fn plain(dir: &Path, args: &[&str]) {
    let result = run(dir, "plain", args);
    assert!(result.status.success(), "{args:?} {result:?}");
}

fn exercise_linked_checker(dir: &Path) {
    let region = REGION.lines().next().unwrap();
    let address = ADDRESS.lines().next().unwrap();
    let probe = format!(
        r#"
        extern "C" {region};
        extern "C" {address};
        fn main() {{
            if env::count()!=0 {{ assert link_address(-2, 9223372036854775807)==0; }}
            {}
            {}
            return;
        }}"#,
        range_cases(),
        address_cases()
    );
    fs::write(dir.join("probe.xeno"), probe).unwrap();
    plain(
        dir,
        &[
            "build",
            "probe.xeno",
            "--emit",
            "obj",
            "--allow-ffi",
            "-o",
            "probe.o",
        ],
    );
    plain(
        dir,
        &[
            "link",
            "--emit",
            "exe",
            "probe.o",
            "region.o",
            "address.o",
            "-o",
            "probe",
        ],
    );
    let valid = run(dir, "probe", &[]);
    assert!(valid.status.success(), "{valid:?}");
    let invalid = run(dir, "probe", &["overflow"]);
    assert_eq!(invalid.status.signal(), Some(4), "{invalid:?}");

    // Substitute one definition at a time in an otherwise identical compiler.
    for (tool, signature, body, other) in [
        ("reject", region, "return -1;", "address.o"),
        (
            "collapse",
            address,
            "if address<0 {return bss;} return address;",
            "region.o",
        ),
    ] {
        let file = format!("{tool}.xeno");
        let obj = format!("{tool}.o");
        let source = format!("pub extern \"C\" {signature} {{ {body} }}");
        fs::write(dir.join(&file), source).unwrap();
        plain(dir, &["build", &file, "--emit", "obj", "-o", &obj]);
        plain(
            dir,
            &[
                "link", "--emit", "exe", "xeno.o", &obj, other, "loan.o", "-o", tool,
            ],
        );
    }
    let rejected = run(
        dir,
        "reject",
        &[
            "link",
            "--emit",
            "exe",
            "probe.o",
            "region.o",
            "address.o",
            "-o",
            "bad",
        ],
    );
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert_eq!(rejected.stdout, b"#error link invalid link input range\n");
    assert!(!dir.join("bad").exists());
}

fn exercise_borrow_check(dir: &Path) {
    let signature = LOAN.lines().next().unwrap();
    for (name, decision) in [("ignore", 0), ("deny", -1)] {
        let source = format!("pub extern \"C\" {signature} {{ return {decision}; }}");
        fs::write(dir.join("policy.xeno"), source).unwrap();
        let obj = format!("{name}.o");
        plain(dir, &["build", "policy.xeno", "--emit", "obj", "-o", &obj]);
        plain(
            dir,
            &[
                "link",
                "--emit",
                "exe",
                "xeno.o",
                "region.o",
                "address.o",
                &obj,
                "-o",
                name,
            ],
        );
    }
    for (test, parameters, arguments, conflict) in [
        ("valid.xeno", "s:&mut [i64], n:i64", "&mut a,b[0]", false),
        ("conflict.xeno", "s:&mut [i64], n:i64", "&mut a,a[0]", true),
        ("shared.xeno", "s:&[i64], t:&[i64]", "&a,&a", false),
        ("upgrade.xeno", "s:&[i64], t:&mut [i64]", "&a,&mut a", true),
    ] {
        let source = format!(
            "fn pick({parameters})->i64 {{ return 1; }}
             fn main()->i64 {{ let mut a=[1]; let b=[2]; return pick({arguments}); }}"
        );
        fs::write(dir.join(test), source).unwrap();
        for (tool, rejected) in [("xeno", conflict), ("ignore", false), ("deny", true)] {
            for args in [
                &["check", test][..],
                &["run", test],
                &["build", test, "--emit", "wasm", "-o", "probe.wasm"],
                &["build", test, "--emit", "c", "-o", "probe.c"],
            ] {
                let result = run(dir, tool, args);
                assert_eq!(
                    result.status.code(),
                    Some(i32::from(rejected)),
                    "{tool} {args:?} {result:?}"
                );
                assert_eq!(
                    String::from_utf8_lossy(&result.stdout).contains("conflicting borrow"),
                    rejected,
                    "{tool} {args:?} {result:?}"
                );
                if let ["build", _, _, _, _, output] = args {
                    if rejected {
                        assert!(!dir.join(output).exists());
                    } else {
                        fs::remove_file(dir.join(output)).unwrap();
                    }
                }
            }
            let solver = run(dir, tool, &["verify", test, "--solver", "/nonexistent"]);
            assert_eq!(solver.status.code(), Some(1), "{tool} {test} {solver:?}");
            let report = String::from_utf8(solver.stdout).unwrap();
            assert!(
                report.contains(if rejected {
                    "conflicting borrow"
                } else {
                    "solver execution failed"
                }),
                "{tool} {test} {report}"
            );
        }
    }
}

fn exercise_bss_symbols(dir: &Path) {
    // The second section starts at 32 after alignment. Its symbol is 8 bytes in.
    let slots = r#"
        .text
        .global main
        .type main, @function
        main:
            lea last(%rip), %rax
            lea first(%rip), %rdx
            sub %rdx, %rax
            ret
        .size main, . - main
        .bss
        .global first
        .type first, @object
        first: .zero 24
        .size first, . - first
        .section .bss.tail,"aw",@nobits
        .balign 16
        .zero 8
        .global last
        .type last, @object
        last: .zero 8
        .size last, . - last
    "#;
    fs::write(dir.join("slots.s"), slots).unwrap();
    let assembled = child::output(
        Command::new("as")
            .current_dir(dir)
            .args(["--64", "slots.s", "-o", "slots.o"]),
    );
    assert!(assembled.status.success(), "{assembled:?}");
    for (tool, output, distance) in [("xeno", "slots", 40), ("collapse", "collapsed", 0)] {
        let linked = run(
            dir,
            tool,
            &[
                "link",
                "--emit",
                "exe",
                "--keep-symbols",
                "slots.o",
                "-o",
                output,
            ],
        );
        assert!(linked.status.success(), "{linked:?}");
        let actual = run(dir, output, &[]);
        assert_eq!(actual.status.code(), Some(distance), "{actual:?}");
        let image = fs::read(dir.join(output)).unwrap();
        let bss = 64 + 56 + 16; // p_vaddr of the second PT_LOAD
        let base = u64::from_le_bytes(image[bss..bss + 8].try_into().unwrap());
        let names = child::output(
            Command::new("nm")
                .args(["-P", "-S", "--defined-only"])
                .arg(dir.join(output)),
        );
        assert!(names.status.success(), "{names:?}");
        let names = String::from_utf8(names.stdout).unwrap();
        let last = base + u64::try_from(distance).unwrap();
        assert!(
            names.lines().any(|s| s == format!("first B {base:x} 18")),
            "{names}"
        );
        assert!(
            names.lines().any(|s| s == format!("last B {last:x} 8")),
            "{names}"
        );
    }
}

#[test]
fn the_rebuilt_tool_calls_the_certified_linker_and_borrow_checks() {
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
            .args(["--address", "--loan", "--seed", seed, "-o"])
            .arg(&tool),
    );
    assert!(replay.status.success(), "{replay:?}");
    let calls = String::from_utf8(replay.stdout).unwrap();
    assert_eq!(calls.matches("link_region_end call ").count(), 1);
    assert_eq!(calls.matches("link_address call ").count(), 1);
    assert_eq!(calls.matches("link_region_end caller ").count(), 1);
    assert_eq!(calls.matches("link_address caller ").count(), 2);
    assert_eq!(calls.matches("loan_action call ").count(), 1);
    assert_eq!(calls.matches("loan_action caller ").count(), 1);
    assert_eq!(calls.matches("loan_action frontend ").count(), 6);
    assert_eq!(
        fs::read(tool.join("project/Xeno.lock")).unwrap(),
        fs::read(tool.join("rebuilt/project/Xeno.lock")).unwrap(),
    );
    for name in [
        "region.o",
        "Region.lean",
        "address.o",
        "Address.lean",
        "loan.o",
        "Loan.lean",
        "xeno.o",
        "xeno",
    ] {
        let emitted = fs::read(tool.join(name)).unwrap();
        let repeated = fs::read(tool.join("rebuilt").join(name)).unwrap();
        assert!(emitted == repeated, "rebuilt {name} differs");
    }
    for title in ["Region", "Address"] {
        let mut replay = fs::read(tool.join(format!("{title}.lean"))).unwrap();
        replay.extend(fs::read(format!("proof/Link{title}Spec.lean")).unwrap());
        assert!(fs::read(tool.join(format!("{title}Spec.lean"))).unwrap() == replay);
    }
    let mut scope = fs::read(tool.join("Loan.lean")).unwrap();
    let model = include_bytes!("../proof/Borrow.lean");
    scope.extend(model.strip_prefix(b"import Std\n").unwrap());
    scope.extend(include_bytes!("../proof/LoanActionSpec.lean"));
    let file = tool.join("LoanSpec.lean");
    assert!(fs::read(&file).unwrap() == scope);
    let checked = child::output(Command::new("lean").arg("-DwarningAsError=true").arg(file));
    axioms::check(
        checked,
        &[
            "Xeno.object_correct",
            "Xeno.loanResult",
            "Borrow.loanDecision",
        ],
    );
    exercise_borrow_check(&tool);
    exercise_linked_checker(&tool);
    exercise_bss_symbols(&tool);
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
