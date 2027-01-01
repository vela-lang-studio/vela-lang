#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = r#"
fn distance(end:i64, start:i64) -> i64
    requires 0 <= start;
    requires start <= end;
    ensures result == end - start;
{
    return end - start;
}

pub extern "C" fn tail_room(used:i64, capacity:i64) -> i64
    requires 0 <= used;
    requires used < capacity;
    ensures result == capacity - (used + 1);
{
    return distance(capacity, used + 1);
}
"#;

#[test]
fn automatic_call_passes_transformed_arguments_and_resumes_in_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    assert_eq!(cert.symbol, "tail_room");
    assert!(cert.lean.contains("Calls.Preserves subject text"));
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("room.o"), cert.object).unwrap();
    fs::write(
        dir.path().join("caller.c"),
        r#"
        #include <stdint.h>
        int64_t tail_room(int64_t, int64_t);
        int main(void) {
            if (tail_room(0, 1) != 0) return 1;
            if (tail_room(3, 29) != 25) return 2;
            if (tail_room(0, INT64_MAX) != INT64_MAX - 1) return 3;
            if (tail_room(INT64_MAX - 1, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    )
    .unwrap();
    let linked = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "room.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}
