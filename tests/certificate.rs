#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use xeno::certify;

struct Build(tempfile::TempDir);

impl Build {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn link(&self, object: &[u8], c: &str) -> Command {
        fs::write(self.0.path().join("entry.o"), object).unwrap();
        fs::write(self.0.path().join("caller.c"), c).unwrap();
        let output = Command::new("cc")
            .current_dir(self.0.path())
            .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut run = Command::new(self.0.path().join("run"));
        run.current_dir(self.0.path());
        run
    }
}

#[test]
fn an_unused_parameter_still_binds_its_type_and_rejects_unmodeled_abi_values() {
    let source = r#"pub extern "C" fn fixed(x:u8)->i64 { return 42; }"#;
    let cert = certify(source, None).unwrap();
    let changed = source.replace("u8", "u16");
    let error = xeno::check_certificate(&changed, &cert.object, None).unwrap_err();
    assert!(error.message.contains("certified object mismatch"));

    let unsupported =
        r#"pub struct Tag { x:u8 } pub extern "C" fn fixed(x:Tag)->i64 { return 42; }"#;
    let error = certify(unsupported, Some("by decide")).unwrap_err();
    assert_eq!(error.offset, unsupported.find("fixed"));
    assert_eq!(error.message, "certified parameters must be integers");
}

#[test]
fn a_signed_result_preserves_unsigned_literal_order_inside_a_branch() {
    let source = r#"pub extern "C" fn sample()->i64
        ensures result == 42;
    {
        if u64(0xffff_ffff_ffff_ffff) < u64(1) { return 0; }
        return 42;
    }"#;
    let cert = certify(source, None).unwrap();
    let result = Build::new()
        .link(
            &cert.object,
            "#include <stdint.h>\nint64_t sample(void); int main(void){return sample()!=42;}",
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn an_exported_argument_is_returned_for_real_c_callers() {
    let source =
        r#"pub extern "C" fn sixth(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 { return f; }"#;
    let cert = certify(source, None).unwrap();
    assert_eq!(cert.symbol, "sixth");
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t sixth(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t);
        int main(void) {
            if (sixth(0,1,2,3,4,INT64_MIN) != INT64_MIN) return 1;
            if (sixth(4,3,2,1,0,42) != 42) return 2;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn the_proof_replays_on_exact_machine_bytes() {
    let source = r#"pub extern "C" fn keep(x:i64) -> i64 { return x; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    assert!(
        cert.lean
            .contains("def text : List Nat := instructionBytes[72, 137, 248, 195]")
    );
    fs::write(dir.0.path().join("Replay.lean"), &cert.lean).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.0.path())
        .arg("Replay.lean")
        .output()
        .unwrap();
    let output = String::from_utf8(checked.stdout).unwrap();
    assert!(checked.status.success(), "{output}");
    assert!(output.contains("Xeno.object_correct"), "{output}");
    assert!(!output.contains("sorryAx"));
    let changed = cert
        .lean
        .replace("[72, 137, 248, 195]", "[72, 137, 240, 195]");
    assert_ne!(cert.lean, changed);
    fs::write(dir.0.path().join("Changed.lean"), changed).unwrap();
    let tampered = Command::new("lean")
        .current_dir(dir.0.path())
        .arg("Changed.lean")
        .output()
        .unwrap();
    assert!(!tampered.status.success());
}

#[test]
fn rechecking_rejects_stale_sources_changed_code_and_changed_elf_tables() {
    let source = r#"pub extern "C" fn first(x:i64,y:i64) -> i64 { return x; }"#;
    let cert = certify(source, None).unwrap();
    xeno::check_certificate(source, &cert.object, None).unwrap();
    for edited in [
        source.replace("return x", "return y"),
        format!("{source}\n// new revision"),
    ] {
        let err = xeno::check_certificate(&edited, &cert.object, None).unwrap_err();
        assert!(err.message.contains("object mismatch"), "{err:?}");
    }
    for offset in [66, 18, cert.object.len() - 1] {
        let mut bytes = cert.object.clone();
        bytes[offset] ^= 8;
        let err = xeno::check_certificate(source, &bytes, None).unwrap_err();
        assert!(err.message.contains("object mismatch"), "{err:?}");
    }
    assert!(xeno::check_certificate(source, &cert.object[..40], None).is_err());
}

#[test]
fn little_endian_immediates_reach_the_c_caller_without_sign_loss() {
    let source = r#"pub extern "C" fn marker() -> i64 { return 81985529216486895; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t marker(void);
        int main(void) { return marker() != INT64_C(0x123456789abcdef); }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn checked_arithmetic_preserves_a_live_argument_across_nested_pushes() {
    let source = r#"pub extern "C" fn mix(x:i64, y:i64) -> i64 {
        return (y - y) + (1 * (x - 0));
    }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t mix(int64_t,int64_t);
        int main(void) {
            if (mix(INT64_MIN, INT64_MAX) != INT64_MIN) return 1;
            if (mix(42, -30) != 42) return 2;
            if (mix(-9, 11) != -9) return 3;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn a_c_call_outside_the_proved_domain_traps_at_the_precondition() {
    use std::os::unix::process::ExitStatusExt;
    let source = r#"pub extern "C" fn succ(x:i64) -> i64
        requires x < 9223372036854775807;
        requires x != 99;
        ensures result == x + 1;
        ensures result > x;
    { return x + 1; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let mut command = dir.link(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t succ(int64_t);
        int main(int argc, char **argv) {
            if (argc > 1) return succ(99) == 0;
            if (succ(INT64_MIN) != INT64_MIN + 1) return 1;
            if (succ(41) != 42) return 2;
            if (succ(INT64_MAX - 1) != INT64_MAX) return 3;
            return 0;
        }
    "#,
    );
    assert!(command.status().unwrap().success());
    assert_eq!(command.arg("violate").status().unwrap().signal(), Some(4));
}

#[test]
fn manual_proofs_discharge_a_fixed_contract_and_replay_with_the_actual_object() {
    let source = r#"pub extern "C" fn pass(x:i64) -> i64 ensures result == x; { return x; }"#;
    let proof = r#"by
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval]
    intro v
    split <;> simp
"#;
    let cert = certify(source, Some(proof)).unwrap();
    assert!(cert.lean.contains("Certified subject text"));
    xeno::check_certificate(source, &cert.object, Some(proof)).unwrap();
    let changed = source.replace("result == x", "result != x");
    let err = certify(&changed, Some(proof)).unwrap_err();
    assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
}

#[test]
fn holes_toplevel_commands_and_executable_tactics_cannot_supply_contracts() {
    let source = r#"pub extern "C" fn ident(x:i64) -> i64 ensures result == x; { return x; }"#;
    for proof in [
        r#"by
  run_tac pure ()
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Op.eval, CC.eval]
    intro v
    split <;> simp"#,
        "by sorry",
        "by exact sorryAx _ true",
        "by admit",
        "by exact True.intro",
        "axiom forged : Meets subject",
        r##"by sorry"#
def subject := True"##,
    ] {
        let err = certify(source, Some(proof)).expect_err("accepted inadmissible proof");
        assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
        if proof.contains("run_tac") {
            assert!(err.message.contains("unsupported proof syntax"), "{err:?}");
        }
    }
}

#[test]
fn a_handwritten_overflow_argument_proves_the_returned_word_is_larger() {
    let source = std::fs::read_to_string("proof/examples/successor.xeno").unwrap();
    let proof = std::fs::read_to_string("proof/examples/successor.lean").unwrap();
    let report = certify(&source, Some(&proof)).unwrap();
    let dir = Build::new();
    let command = dir
        .link(&report.object, include_str!("../proof/examples/caller.c"))
        .status()
        .unwrap();
    assert!(command.success());
    fs::write(dir.0.path().join("Replay.lean"), &report.lean).unwrap();
    let result = Command::new("lean")
        .current_dir(dir.0.path())
        .arg("Replay.lean")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn logical_operations_preserve_the_full_twos_complement_word() {
    let source = r#"pub extern "C" fn mask(x:i64, y:i64, z:i64) -> i64
        ensures result == ((x & ~y) | (z ^ y));
    { return (x & ~y) | (z ^ y); }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t mask(int64_t,int64_t,int64_t);
        int main(void) {
            if (mask(0x3c,0x0f,0xf0) != 0xff) return 1;
            if (mask(INT64_MIN,1,1) != INT64_MIN) return 2;
            if (mask(INT64_MAX,-1,0) != -1) return 3;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn shift_counts_are_checked_before_x86_masks_them_and_rcx_survives() {
    use std::os::unix::process::ExitStatusExt;
    let source = r#"pub extern "C" fn shift(x:i64, y:i64, n:i64, keep:i64) -> i64
        requires n >= 0;
        requires n < 64;
    { return ((x << n) ^ (y >> n)) | keep; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let mut run = dir.link(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t shift(int64_t,int64_t,int64_t,int64_t);
        int main(int argc, char **argv) {
            if (argc > 1) return shift(1,0,argv[argc-1][0]=='-' ? -1 : 64,0) != 0;
            if (shift(1,0,63,3) != INT64_MIN + 3) return 1;
            if (shift(INT64_MIN,-1,63,0) != -1) return 2;
            if (shift(16,-32,2,16) != -72) return 3;
            if (shift(4,2,0,1) != 7) return 4;
            return 0;
        }
    "#,
    );
    assert!(run.status().unwrap().success());
    for (n, guard) in [("64", "requires n < 64;"), ("-1", "requires n >= 0;")] {
        assert_eq!(run.arg(n).status().unwrap().signal(), Some(4));
        let err = certify(&source.replace(guard, ""), None).unwrap_err();
        assert!(err.message.contains("shift"), "{err:?}");
    }
}

#[test]
fn signed_division_uses_the_full_dividend_and_restores_rdx() {
    let source = r#"pub extern "C" fn parts(x:i64,y:i64,live:i64) -> i64
        requires y != 0;
        requires y != -1;
    { return (x / y) ^ (x % y) ^ live; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t parts(int64_t,int64_t,int64_t);
        int main(void) {
            if (parts(-11, 3, 15) != ((-3) ^ (-2) ^ 15)) return 1;
            if (parts(11, -3, 1) != ((-3) ^ 2 ^ 1)) return 2;
            if (parts(INT64_MIN, 1, 0) != INT64_MIN) return 3;
            if (parts(INT64_MAX, INT64_MIN, 12) != (INT64_MAX ^ 12)) return 4;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
    for op in ["/", "%"] {
        let unsafe_case = format!("pub extern \"C\" fn bad(x:i64) -> i64 {{ return x {op} -1; }}");
        let err = certify(&unsafe_case, None).unwrap_err();
        assert!(err.message.contains("overflow"), "{err:?}");
    }
}

#[test]
fn boolean_constants_and_unary_operators_keep_their_checked_semantics() {
    let source = r#"pub extern "C" fn opposite(x:i64) -> i64
        requires !(x == -9223372036854775808);
        ensures (result == 0 - x) == true;
        ensures !(result == x) == (x != 0);
    { return -x; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t opposite(int64_t);
        int main(void) {
            if (opposite(-1) != 1) return 1;
            if (opposite(0) != 0) return 2;
            if (opposite(INT64_MAX) != INT64_MIN + 1) return 3;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
    let unsafe_case = r#"pub extern "C" fn opposite(x:i64) -> i64 { return -x; }"#;
    let err = certify(unsafe_case, None).unwrap_err();
    assert!(err.message.contains("overflow"), "{err:?}");
}

#[test]
fn short_circuit_guards_skip_a_trapping_right_operand() {
    let source = r#"pub extern "C" fn keep(x:i64) -> i64
        requires x == 0 || 100 / x <= 100;
        ensures (result != 0 && 100 / result > 100) == false;
    { return x; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t keep(int64_t);
        int main(void) {
            if (keep(0) != 0) return 1;
            if (keep(1) != 1) return 2;
            if (keep(INT64_MIN) != INT64_MIN) return 3;
            if (keep(-1) != -1) return 4;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn several_independent_postconditions_replay_without_lowering_the_check() {
    let source = format!(
        "pub extern \"C\" fn cond(x:i64) -> i64 {} {{ return x; }}",
        "ensures result == x; ".repeat(12)
    );
    let cert = certify(&source, None).unwrap();
    assert!(cert.lean.contains("object_correct"));
}

#[test]
fn nested_conditionals_return_early_without_running_the_other_arm() {
    let source = r#"pub extern "C" fn ratio(x:i64,y:i64) -> i64
        ensures y != 0 || result == 0;
    {
        if y == 0 { return 0; }
        if y == -1 {
            if x == -9223372036854775808 { return 9223372036854775807; }
            return -x;
        } else {
            return x / y;
        }
    }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t ratio(int64_t,int64_t);
        int main(void) {
            if (ratio(-23,7) != -3) return 1;
            if (ratio(100,0) != 0) return 2;
            if (ratio(INT64_MIN,-1) != INT64_MAX) return 3;
            if (ratio(INT64_MIN,1) != INT64_MIN) return 4;
            if (ratio(42,-1) != -42) return 5;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn assertions_require_a_proof_on_each_reached_path() {
    let source = r#"pub extern "C" fn magnitude(x:i64) -> i64
        requires x != -9223372036854775808;
        ensures result >= 0;
    {
        if x < 0 {
            assert x != -9223372036854775808;
            return -x;
        }
        assert x >= 0;
        return x;
    }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t magnitude(int64_t);
        int main(void) {
            if (magnitude(INT64_MIN + 1) != INT64_MAX) return 1;
            if (magnitude(-42) != 42) return 2;
            if (magnitude(0) != 0) return 3;
            if (magnitude(12) != 12) return 4;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
    let bad = source.replace("assert x >= 0;", "assert x > 0;");
    let err = certify(&bad, None).unwrap_err();
    assert!(err.message.contains("assert"), "{err:?}");
}

#[test]
fn a_hand_proof_establishes_both_branches_return_the_maximum() {
    let source = fs::read_to_string("proof/examples/maximum.xeno").unwrap();
    let term = fs::read_to_string("proof/examples/maximum.lean").unwrap();
    let cert = certify(&source, Some(&term)).unwrap();
    let dir = Build::new();
    let output = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t maximum(int64_t,int64_t);
        int main(void) {
            if (maximum(INT64_MIN, INT64_MAX) != INT64_MAX) return 1;
            if (maximum(42, -1) != 42) return 2;
            if (maximum(7,7) != 7) return 3;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(output.success());
    let changed = source.replace("x >= y", "x <= y");
    let err = certify(&changed, Some(&term)).unwrap_err();
    assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
}

#[test]
fn long_statement_sequences_are_rejected_before_recursive_lowering() {
    let source = format!(
        "pub extern \"C\" fn identity(x:i64) -> i64 {{ {} return x; }}",
        "assert true; ".repeat(260)
    );
    let err = certify(&source, None).unwrap_err();
    assert!(
        err.message.contains("certificate statement depth"),
        "{err:?}"
    );
}

#[test]
fn missing_failed_or_inconclusive_lean_never_issues_a_certificate() {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(expected) = std::env::var("XENO_EXPECT_CERT_ERROR") {
        let source = r#"pub extern "C" fn identity(x:i64) -> i64 { return x; }"#;
        let err = certify(source, Some("by sorry")).expect_err("certificate was accepted");
        assert!(err.message.contains(&expected), "{err:?}");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let lean = tmp.path().join("lean");
    for (body, expected) in [
        ("", "cannot check Lean certificate"),
        ("echo unknown", "Lean certificate rejected"),
        ("/usr/bin/head -c 65537 /dev/zero", "Lean output limit"),
        ("/usr/bin/head -c 65537 /dev/zero >&2", "Lean output limit"),
        (
            r#"echo "'Xeno.object_correct' depends on axioms: [sorryAx]""#,
            "Lean certificate rejected",
        ),
        (
            r#"echo "'Xeno.object_correct' depends on axioms: [propext]"; exit 1"#,
            "Lean certificate rejected",
        ),
        (
            r#"echo "'Xeno.object_correct' depends on axioms: [propext]"; echo "timeout" >&2"#,
            "Lean certificate rejected",
        ),
    ] {
        if !body.is_empty() {
            fs::write(&lean, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&lean, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "missing_failed_or_inconclusive_lean_never_issues_a_certificate",
            ])
            .env("XENO_EXPECT_CERT_ERROR", expected)
            .env("PATH", tmp.path())
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
    }
}

#[test]
fn stalled_lean_and_inherited_pipes_have_a_deadline() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let lean = tmp.path().join("lean");
    fs::write(
        &lean,
        r#"#!/bin/sh
/bin/sleep 32 &
echo "'Xeno.object_correct' depends on axioms: [propext]"
"#,
    )
    .unwrap();
    fs::set_permissions(&lean, fs::Permissions::from_mode(0o755)).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "missing_failed_or_inconclusive_lean_never_issues_a_certificate",
        ])
        .env("XENO_EXPECT_CERT_ERROR", "Lean timeout")
        .env("PATH", tmp.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
}

#[test]
fn the_certificate_abi_requires_six_or_fewer_i64_parameters() {
    for (source, expected) in [
        (
            r#"pub extern "C" fn f(x:bool) -> i64 { return 1; }"#,
            "C ABI requires integer parameters",
        ),
        (
            r#"pub extern "C" fn f(x:str) -> i64 { return 1; }"#,
            "C ABI requires integer parameters",
        ),
        (
            r#"pub extern "C" fn f(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64,g:i64) -> i64 { return g; }"#,
            "unsupported certified",
        ),
        (
            r#"pub extern "C" fn f(x:i64) { return; }"#,
            "unsupported certified",
        ),
        (
            r#"fn f(x:i64) -> i64 { return x; }"#,
            "unsupported certified",
        ),
        (
            r#"pub extern "C" fn f(x:i64) -> i64 { while x > 0 { return x; } return x; }"#,
            "unsupported certified",
        ),
    ] {
        let err = certify(source, Some("by sorry")).unwrap_err();
        assert!(err.message.contains(expected), "{err:?}");
    }
}

#[test]
fn local_reads_use_the_right_slot_even_under_temporary_pushes() {
    let source = r#"pub extern "C" fn mix_slots(x:i64,y:i64,n:i64) -> i64
        requires n >= 0;
        requires n < 64;
        ensures result == ((x ^ (y >> n)) & ~(x | y));
    {
        let first = x | y;
        let second = y >> n;
        let third = x ^ second;
        return third & ~first;
    }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let mut caller = dir.link(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t mix_slots(int64_t,int64_t,int64_t);
        int main(void) {
            if (mix_slots(8,31,2) != 0) return 1;
            if (mix_slots(0,32,4) != 2) return 2;
            if (mix_slots(1,INT64_MIN,63) != INT64_MAX - 1) return 3;
            return 0;
        }
    "#,
    );
    assert!(caller.status().unwrap().success());
}

#[test]
fn assignment_reads_the_old_value_then_updates_only_its_binding() {
    let source = r#"pub extern "C" fn mix_assign(x:i64,y:i64) -> i64
        ensures result == (x ^ (y & 255));
    {
        let mut state = y;
        let previous = state;
        state = state & 255;
        let odd = (state & 1) == 1;
        if odd {
            state = x ^ state;
            assert previous == y;
            return state;
        }
        state = (state ^ previous) ^ previous;
        return state ^ x;
    }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t mix_assign(int64_t,int64_t);
        int main(void) {
            int64_t inputs[] = {INT64_MIN, INT64_MAX, -1, 0, 1, 0x123456789abcde};
            for (int i = 0; i < 6; ++i) {
                for (int y = -512; y < 512; ++y) {
                    if (mix_assign(inputs[i], y) != (inputs[i] ^ (y & 255))) return 1;
                }
            }
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn a_hand_proof_tracks_swapped_bindings_and_detects_offset_changes() {
    let source = fs::read_to_string("proof/examples/swap.xeno").unwrap();
    let proof = fs::read_to_string("proof/examples/swap.lean").unwrap();
    let cert = certify(&source, Some(&proof)).unwrap();
    let dir = Build::new();
    let result = dir
        .link(
            &cert.object,
            r#"
        #include <stdint.h>
        int64_t swap(int64_t, int64_t);
        int main(void) {
            if (swap(INT64_MIN, INT64_MAX) != INT64_MIN) return 1;
            if (swap(-7, 3) != -7) return 2;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(result.success());
    let bad = source.replace("right = saved;", "right = left;");
    let err = certify(&bad, Some(&proof)).unwrap_err();
    assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
    let changed = cert.lean.replacen(
        "72, 139, 132, 36, 8, 0, 0, 0",
        "72, 139, 132, 36, 0, 0, 0, 0",
        1,
    );
    assert_ne!(changed, cert.lean);
    fs::write(dir.0.path().join("Changed.lean"), changed).unwrap();
    let tampered = Command::new("lean")
        .current_dir(dir.0.path())
        .arg("Changed.lean")
        .output()
        .unwrap();
    assert!(!tampered.status.success());
    let out = String::from_utf8_lossy(&tampered.stdout);
    assert!(out.contains("rfl"), "{out}");
}

#[test]
fn replay_rejects_naturals_that_cannot_represent_instruction_bytes() {
    let dir = Build::new();
    let model = concat!(
        include_str!("../proof/Compiler.lean"),
        r#"
example : decode [72, 139, 132, 36, 0, 1, 0, 0] = some [.readStack 256] := by rfl
example : decode [72, 139, 132, 36, 256, 0, 0, 0] = none := by rfl
example : decode [72, 184, 0, 0, 0, 0, 0, 0, 0, 256] = none := by rfl
example : decode [15, 132, 256, 0, 0, 0] = none := by rfl
example : decode [233, 256, 0, 0, 0] = none := by rfl
end Xeno
"#
    );
    let values = (0..=255).chain([255, 0, 17, 0]).collect::<Vec<u8>>();
    let checks = format!(
        "example : instructionBytes{values:?} = {values:?} := by rfl\n\
         example : instructionBytes[] = [] := by rfl\n\
         example : True := by\n  fail_if_success have : List Nat := instructionBytes[0, 256, 0]\n  trivial\n"
    );
    let model = model.replace("end Xeno\n", &format!("{checks}end Xeno\n"));
    fs::write(dir.0.path().join("Bytes.lean"), model).unwrap();
    let out = Command::new("lean")
        .current_dir(dir.0.path())
        .args(["-DwarningAsError=true", "Bytes.lean"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn unmodeled_function_measures_cannot_disappear_from_a_certificate_request() {
    for rank in ["x", "i64(u8(256))"] {
        let source =
            format!(r#"pub extern "C" fn ranked(x:i64)->i64 decreases {rank}; {{return x;}}"#);
        let error = certify(&source, None).unwrap_err();
        assert!(error.message.contains("decreases"), "{error:?}");
        assert_eq!(error.offset, source.find(&format!("{rank};")));
        let check = xeno::check_certificate(&source, b"", None).unwrap_err();
        assert_eq!(error.message, check.message);
    }
}
