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

#[test]
fn parameter_calls_and_nested_return_paths_are_runtime_values() {
    let source = "fn main()->i64{return choose(42,7);}
        fn choose(x:i64,y:i64)->i64{
            let mut z=y;
            if x>y {z=x;}
            while z==0 {if y==0{return 77;} z=99;}
            return pick(z,y,x<=y || !(y!=x));
        }
        fn pick(x:i64,y:i64,b:bool)->i64{if b{return y;}else{return x;}}";
    let bytes = compile(&compiler(), source).unwrap();
    node(
        &bytes,
        r#"assert.equal(api.main(),42n);
        assert.equal(api.choose(12n,22n),22n);
        assert.equal(api.choose(0n,0n),77n);
        assert.equal(api.pick(1n,2n,0),1n);
        assert.equal(api.pick(1n,2n,1),2n);"#,
    );
}

#[test]
fn contract_faults_and_invalid_external_bools_keep_source_positions() {
    let source = "fn f(x:i64,b:bool)->i64 requires x>=0; ensures result==old(x); {
        if b{return x;}while true invariant x>0; {return 0;}return x;
    }fn main()->i64{return f(42,true);}";
    let bytes = compile(&compiler(), source).unwrap();
    node(
        &bytes,
        &format!(
            r#"
        const messages=Buffer.from(WebAssembly.Module.customSections(module,"xeno.errors")[0]).toString().split("\0");
        function trap(args,pos,reason){{
            assert.throws(()=>api.f(...args),WebAssembly.RuntimeError);
            const tag=api["xeno.fault"].value;
            assert.equal(tag>>8n,BigInt(pos));
            assert.equal(messages[Number(tag&255n)-1],reason);
        }}
        assert.equal(api.main(),42n);
        trap([-1n,0],{},"precondition failed");
        trap([0n,0],{},"loop invariant failed");
        trap([1n,0],{},"postcondition failed");
        trap([0n,2],{},"invalid boolean");
        assert.equal(api.f(77n,1),77n);
    "#,
            source.find(">=").unwrap(),
            source.find(">0").unwrap(),
            source.find("==").unwrap(),
            source.find("f(").unwrap()
        ),
    );
}
