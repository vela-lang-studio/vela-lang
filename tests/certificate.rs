#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, path::PathBuf, process::Command};
use vela::certify;

struct Build(PathBuf);

impl Build {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vela-cert-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn link(&self, object: &[u8], c: &str) -> Command {
        fs::write(self.0.join("entry.o"), object).unwrap();
        fs::write(self.0.join("caller.c"), c).unwrap();
        let output = Command::new("cc")
            .current_dir(&self.0)
            .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Command::new(self.0.join("run"))
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn an_exported_argument_is_returned_for_real_c_callers() {
    let source =
        r#"pub extern "C" fn sixth(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 { return f; }"#;
    let cert = certify(source, None).unwrap();
    assert_eq!(cert.symbol, "sixth");
    let dir = Build::new("sixth");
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
    let dir = Build::new("replay");
    fs::write(dir.0.join("Replay.lean"), &cert.lean).unwrap();
    let checked = Command::new("lean")
        .current_dir(&dir.0)
        .arg("Replay.lean")
        .output()
        .unwrap();
    let output = String::from_utf8(checked.stdout).unwrap();
    assert!(checked.status.success(), "{output}");
    assert!(output.contains("Vela.object_correct"), "{output}");
    assert!(!output.contains("sorryAx"));
    let changed = cert
        .lean
        .replace("[72, 137, 248, 195]", "[72, 137, 240, 195]");
    assert_ne!(cert.lean, changed);
    fs::write(dir.0.join("Changed.lean"), changed).unwrap();
    let tampered = Command::new("lean")
        .current_dir(&dir.0)
        .arg("Changed.lean")
        .output()
        .unwrap();
    assert!(!tampered.status.success());
}

#[test]
fn rechecking_rejects_stale_sources_changed_code_and_changed_elf_tables() {
    let source = r#"pub extern "C" fn first(x:i64,y:i64) -> i64 { return x; }"#;
    let cert = certify(source, None).unwrap();
    vela::check_certificate(source, &cert.object, None).unwrap();
    for edited in [
        source.replace("return x", "return y"),
        format!("{source}\n// new revision"),
    ] {
        let err = vela::check_certificate(&edited, &cert.object, None).unwrap_err();
        assert!(err.message.contains("object mismatch"), "{err:?}");
    }
    for offset in [66, 18, cert.object.len() - 1] {
        let mut bytes = cert.object.clone();
        bytes[offset] ^= 8;
        let err = vela::check_certificate(source, &bytes, None).unwrap_err();
        assert!(err.message.contains("object mismatch"), "{err:?}");
    }
    assert!(vela::check_certificate(source, &cert.object[..40], None).is_err());
}

#[test]
fn little_endian_immediates_reach_the_c_caller_without_sign_loss() {
    let source = r#"pub extern "C" fn marker() -> i64 { return 81985529216486895; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new("immediate");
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
    let dir = Build::new("arithmetic");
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
        ensures result == x + 1;
        ensures result > x;
    { return x + 1; }"#;
    let cert = certify(source, None).unwrap();
    let dir = Build::new("succ");
    let mut command = dir.link(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t succ(int64_t);
        int main(int argc, char **argv) {
            if (argc > 1) return succ(INT64_MAX) == 0;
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
    vela::check_certificate(source, &cert.object, Some(proof)).unwrap();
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
    let source = std::fs::read_to_string("proof/examples/successor.vela").unwrap();
    let proof = std::fs::read_to_string("proof/examples/successor.lean").unwrap();
    let report = certify(&source, Some(&proof)).unwrap();
    let dir = Build::new("manual");
    let command = dir
        .link(
            &report.object,
            r#"
        #include <stdint.h>
        int64_t successor(int64_t);
        int main(void) {
            if (successor(INT64_MIN) != INT64_MIN + 1) return 1;
            if (successor(INT64_MAX - 1) != INT64_MAX) return 2;
            if (successor(-1) != 0) return 3;
            return 0;
        }
    "#,
        )
        .status()
        .unwrap();
    assert!(command.success());
    fs::write(dir.0.join("Replay.lean"), &report.lean).unwrap();
    let result = Command::new("lean")
        .current_dir(&dir.0)
        .arg("Replay.lean")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}
