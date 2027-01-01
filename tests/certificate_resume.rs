#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = r#"
fn grant(request:i64, available:i64) -> i64
    requires 0 <= request;
    requires 0 <= available;
    ensures 0 <= result;
    ensures result <= available;
{
    if request < available { return request; }
    return available;
}

pub extern "C" fn remaining(available:i64, request:i64) -> i64
    requires 0 <= available;
    requires 0 <= request;
    ensures 0 <= result;
    ensures result <= available;
{
    let taken = grant(request, available);
    return available - taken;
}
"#;

#[test]
fn returned_value_and_original_first_argument_are_both_available_to_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), cert.object).unwrap();
    fs::write(
        dir.path().join("caller.c"),
        r#"
        #include <stdint.h>
        int64_t remaining(int64_t, int64_t);
        int main(void) {
            if (remaining(5, 8) != 0) return 1;
            if (remaining(12, 5) != 7) return 2;
            if (remaining(INT64_MAX, 1) != INT64_MAX - 1) return 3;
            if (remaining(0, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    )
    .unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}
