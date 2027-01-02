use std::io::Write;
use std::process::{Command, Stdio};

fn packed() -> String {
    let out = Command::new("scripts/bootstrap-native-source.py")
        .arg("--wasm")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn compiler() -> xeno::Program {
    let source = packed();
    xeno::compile(&source).unwrap_or_else(|err| panic!("{}", err.render("wasm", &source)))
}

fn compile(generator: &xeno::Program, source: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match generator.run(&mut source.as_bytes(), &mut out) {
        Ok(()) => Ok(out),
        Err(error) => {
            let text = String::from_utf8(out).unwrap();
            assert!(text.starts_with("\n#error byte "), "{error:?} {text}");
            Err(text)
        }
    }
}

fn node(bytes: &[u8], js: &str) -> Vec<u8> {
    let prefix = r#"const assert=require("node:assert/strict");
        const bytes=require("node:fs").readFileSync(0);
        const module=new WebAssembly.Module(bytes);
        assert(WebAssembly.validate(bytes));
        const api=new WebAssembly.Instance(module).exports;"#;
    let mut child = Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["-e", &format!("{prefix}\n{js}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn independent_engine_instantiates_checked_modules_without_imports() {
    let generator = compiler();
    for (source, value) in [
        ("fn main()->i64{return 42;}", "42n"),
        (
            "fn main()->i64{return -9223372036854775808;}",
            "-9223372036854775808n",
        ),
        ("fn main(){return;}", "undefined"),
    ] {
        let bytes = compile(&generator, source).unwrap();
        node(
            &bytes,
            &format!(
                "assert.deepEqual(WebAssembly.Module.imports(module),[]);assert.equal(api.main(),{value});"
            ),
        );
    }
    let invalid = "fn main()->i64{return 42;} fn bad()->i64{return false;}";
    assert!(
        compile(&generator, invalid)
            .unwrap_err()
            .contains("expected i64")
    );
}
