use super::{fs, run, success, tools};

#[test]
fn the_error_stream_requires_a_single_integer_and_returns_a_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let program = "fn main() -> i64 { if io::write_err(65) { return 42; } return 1; }";
    let path = dir.join("stream.xeno");
    fs::write(&path, program).unwrap();
    success(run(dir, &compiler, &["check", "stream.xeno"]));
    for bad in ["", "65, 66", "true", "u8(65)"] {
        fs::write(&path, program.replace("65", bad)).unwrap();
        let rejected = run(dir, &compiler, &["check", "stream.xeno"]);
        assert_eq!(rejected.status.code(), Some(1), "{bad:?} {rejected:?}");
    }
}
