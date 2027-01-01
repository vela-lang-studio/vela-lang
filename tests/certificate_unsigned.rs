#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

fn run_c(object: &[u8], source: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), source).unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args([
            "-std=c11", "-O2", "-Wall", "-Werror", "caller.c", "entry.o", "-o", "run",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status = Command::new(dir.path().join("run")).status().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn full_width_unsigned_literals_and_logic_keep_the_high_bit_across_c() {
    let source = r#"
        pub extern "C" fn toggle(data:u64, mask:u64) -> u64
            ensures result == (((~data & mask) | (data & ~mask)) ^ u64(0x8000_0000_0000_0000));
        {
            let parity = data ^ mask;
            return parity ^ u64(0x8000_0000_0000_0000);
        }
    "#;
    let cert = certify(source, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t toggle(uint64_t, uint64_t);
        int main(void) {
            const uint64_t top = UINT64_C(1) << 63;
            if (toggle(0, 0) != top) return 1;
            if (toggle(top, UINT64_MAX) != UINT64_MAX) return 2;
            if (toggle(UINT64_MAX, 0) != INT64_MAX) return 3;
            if (toggle(UINT64_MAX, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    );
}

#[test]
fn both_modes_reject_narrow_signatures_and_unmodeled_conversions() {
    for (source, reason) in [
        (
            r#"pub extern "C" fn f(x:u32)->u64 {return u64(0);}"#,
            "certified parameters must be",
        ),
        (
            r#"pub extern "C" fn f(x:u64)->u32 {return u32(1);}"#,
            "unsupported certified function",
        ),
        (
            r#"pub extern "C" fn f(x:u64)->u64 {return u64(i64(x));}"#,
            "unsupported certified expression",
        ),
        (
            r#"pub extern "C" fn f(x:u64)->u64 {if false && u8(1) < u8(2) {return u64(0);} return x;}"#,
            "unsupported certified expression",
        ),
    ] {
        for proof in [None, Some("by decide")] {
            let error = certify(source, proof).unwrap_err();
            assert!(error.message.contains(reason), "{error:?}");
        }
    }
}

const CAP: &str = include_str!("../proof/examples/cap_size.vela");

#[test]
fn unsigned_comparisons_order_both_halves_of_the_word_as_c_does() {
    let cert = certify(CAP, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t cap_size(uint64_t, uint64_t);
        int main(void) {
            const uint64_t values[] = {0, 1, INT64_MAX, UINT64_C(1)<<63, UINT64_MAX-1, UINT64_MAX};
            for (unsigned i = 0; i < 6; ++i)
                for (unsigned j = 0; j < 6; ++j)
                    if (cap_size(values[i], values[j]) != values[i < j ? i : j]) return 1;
            return 0;
        }
        "#,
    );
}

#[path = "support/axioms.rs"]
mod axioms;

const PROOF: &str = include_str!("../proof/examples/cap_size.lean");

#[test]
fn hand_proof_covers_all_unsigned_values_and_rejects_signed_substitutions() {
    let cert = certify(CAP, Some(PROOF)).unwrap();
    let checks = include_str!("../proof/examples/cap_size_scope.lean");
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Checks.lean"),
        format!("{}\n{checks}", cert.lean),
    )
    .unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    axioms::check(
        checked,
        &[
            "Vela.object_correct",
            "Vela.cannotCompareSigned",
            "Vela.cannotAssertSignedBound",
        ],
    );
}
