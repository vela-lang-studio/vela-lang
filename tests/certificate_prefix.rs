#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = r#"
fn packet_size(payload:i64, header:i64) -> i64
    requires 0 <= payload;
    requires payload <= 65535;
    requires 0 <= header;
    requires header <= 1024;
    ensures result == payload + header;
{ return payload + header; }

pub extern "C" fn framed_size(payload:i64, options:i64) -> i64
    requires 0 <= payload;
    requires payload <= 65535;
    requires 0 <= options;
    requires options <= 1020;
    ensures result == payload + (options + 4) + (options + 4);
{
    let mut header = options;
    header = header + 4;
    assert header <= 1024;
    let size = packet_size(payload, header);
    return size + header;
}
"#;

fn run_c(object: &[u8], caller: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), caller).unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status = Command::new(dir.path().join("run")).status().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn a_checked_prefix_passes_its_updated_local_and_retains_it_across_the_call() {
    let cert = certify(SOURCE, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t framed_size(int64_t, int64_t);
        int main(void) {
            if (framed_size(0, 0) != 8) return 1;
            if (framed_size(32, 6) != 52) return 2;
            if (framed_size(65535, 1020) != 67583) return 3;
            return 0;
        }
        "#,
    );
}
