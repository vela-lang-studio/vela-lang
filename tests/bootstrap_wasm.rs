use std::io::Write;
use std::process::{Command, Stdio};

#[path = "bootstrap_wasm/pack.rs"]
mod pack;
use pack::packed;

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
        const input=[], output=[], offsets=[], errors=[], replies=[];
        const imports={xeno:{
          read(){offsets.push(api["xeno.fault"].value>>8n);return input.shift()??-1;},
          write(x){offsets.push(api["xeno.fault"].value>>8n);output.push(x);},
          write_err(x){offsets.push(api["xeno.fault"].value>>8n);errors.push(x);return replies.shift()??1;}
        }};
        const api=new WebAssembly.Instance(module,imports).exports;"#;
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

fn compare_fault(generator: &xeno::Program, source: &str) {
    let expected = xeno::compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap_err();
    let bytes = compile(generator, source).unwrap();
    let js = format!(
        r#"assert.throws(()=>api.main(),WebAssembly.RuntimeError);
        const fault=api["xeno.fault"].value;
        const messages=Buffer.from(WebAssembly.Module.customSections(module,"xeno.errors")[0]).toString().split("\0");
        assert.equal(fault>>8n,{}n);
        assert.equal(messages[Number(fault&255n)-1],{:?});"#,
        expected.offset.unwrap(),
        expected.message
    );
    node(&bytes, &js);
}

fn compare_number(generator: &xeno::Program, source: &str) {
    let mut expected = Vec::new();
    xeno::compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut expected)
        .unwrap();
    let bytes = compile(generator, source).unwrap();
    let actual = node(&bytes, "console.log(api.main().toString());");
    assert_eq!(actual, expected, "{source}");
}

#[test]
fn integer_math_checks_the_full_i64_range_before_a_wrapping_result_can_escape() {
    let generator = compiler();
    compare_number(&generator, include_str!("../examples/count.xeno"));
    compare_number(
        &generator,
        "fn fib(n:i64)->i64 {if n<2{return n;}return fib(n-1)+fib(n-2);}
        fn main()->i64 {assert true || 1/0==1;assert !(false && 1/0==1);return fib(9)+-(-8);}",
    );
    for expression in [
        "1/0",
        "-1%0",
        "9223372036854775807+1",
        "-9223372036854775808-1",
        "-9223372036854775808 * -1",
        "4611686018427387904 * 2",
        "-9223372036854775808 % -1",
        "-9223372036854775808 / -1",
        "-(-9223372036854775808)",
    ] {
        compare_fault(
            &generator,
            &format!("fn main()->i64{{return {expression};}}"),
        );
    }
}

#[test]
fn fixed_width_operations_use_declared_signedness_and_checked_conversions() {
    let generator = compiler();
    compare_number(&generator, include_str!("../examples/integers.xeno"));
    compare_number(
        &generator,
        include_str!("../examples/verified/bitfield.xeno"),
    );
    for (ty, bits, high) in [
        ("u8", 8, 255),
        ("i8", 8, 127),
        ("u16", 16, 65535),
        ("i16", 16, 32767),
        ("u32", 32, 4294967295i64),
        ("i32", 32, 2147483647),
    ] {
        compare_number(
            &generator,
            &format!(
                "fn main()->i64 {{
            let high={ty}(1)<<{};assert (high<<1)=={ty}(0);assert ((high|{ty}(7))^{ty}(7))==high;
            let x={ty}(7);return i64((x*{ty}(6))+{ty}(2)-x/{ty}(3));
        }}",
                bits - 1
            ),
        );
        for expr in [
            format!("{ty}({high})+{ty}(1)"),
            format!("{ty}({high})*{ty}({high})"),
            format!("{ty}(1)>>{bits}"),
            format!("{ty}(1)<<-1"),
            format!("{ty}({})", high + 1),
        ] {
            compare_fault(
                &generator,
                &format!("fn main()->i64{{return i64({expr});}}"),
            );
        }
    }
    let source = "fn pass(x:u8)->u8 {return x;}fn main()->i64 {
        let top=u64(0xffffffffffffffff);let high=u64(0x8000000000000000);
        assert top>high && high>u64(0) && (high>>63)==u64(1);
        assert top-high==u64(0x7fffffffffffffff);
        assert top/u64(3)==u64(0x5555555555555555);
        assert high+u64(0x7fffffffffffffff)==top;
        return i64(pass(u8(42)));
    }";
    compare_number(&generator, source);
    let bytes = compile(&generator, source).unwrap();
    node(
        &bytes,
        "assert.throws(()=>api.pass(256n),WebAssembly.RuntimeError);assert.equal(api.pass(42n),42n);",
    );
    for expr in [
        "u64(-1)",
        "u64(0xffffffffffffffff)+u64(1)",
        "u64(0)-u64(1)",
        "u64(0x8000000000000000)*u64(2)",
        "u64(0x8000000000000000)",
        "i8(-128)%i8(-1)",
        "-u8(1)",
    ] {
        compare_fault(
            &generator,
            &format!("fn main()->i64{{return i64({expr});}}"),
        );
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "bootstrap_project/fixture.rs"]
mod fixture;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "bootstrap_project/stages.rs"]
mod stages;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn second_generations_emit_identical_modules_with_no_external_tools() {
    let generator = compiler();
    let loader = format!(
        "{}\n{}{}",
        fixture::project_source(),
        include_str!("bootstrap_project/files.xeno"),
        include_str!("bootstrap_project/bundle.xeno")
    );
    let (input, expected) = fixture::offline();
    let bundle = fixture::run(&loader, &input).unwrap();
    assert_eq!(bundle, expected);
    let mut programs = vec![
        include_str!("../examples/count.xeno").to_owned(),
        include_str!("../examples/integers.xeno").to_owned(),
        String::from_utf8(bundle).unwrap(),
    ];
    let mut examples: Vec<_> = std::fs::read_dir("examples/verified")
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "xeno"))
        .collect();
    examples.sort();
    for path in examples {
        programs.push(std::fs::read_to_string(path).unwrap());
    }
    let images: Vec<_> = programs
        .iter()
        .map(|s| {
            let image = compile(&generator, s).unwrap();
            node(&image, "assert.equal(api.main(),42n);");
            image
        })
        .collect();
    let mut cases: Vec<_> = programs
        .iter()
        .zip(&images)
        .map(|(s, image)| (s.as_bytes(), 0, image.as_slice()))
        .collect();
    let invalid = "fn main()->i64{return env::count();}";
    let rejection = compile(&generator, invalid).unwrap_err();
    cases.push((invalid.as_bytes(), 1, rejection.as_bytes()));
    stages::generations(&packed(), &cases);
}

#[test]
fn project_exports_follow_the_selected_root_and_host_operations_fail_before_publication() {
    let generator = compiler();
    let dependency = "pub fn double(x:i64)->i64{return x*2;}";
    let public = "pub fn answer()->i64{return scale::double(21);} fn hidden(){return;}";
    for (kind, entry, name) in [
        ("library", "", "answer"),
        ("project", "fn main()->i64{return answer();}", "main"),
    ] {
        let root = format!("{public}{entry}");
        let source = format!(
            "#!xeno-{kind}-v1\n2\nscale {} 0\n{dependency}\napp {} 1 0\n{root}\n",
            dependency.len(),
            root.len()
        );
        let bytes = compile(&generator, &source).unwrap();
        node(
            &bytes,
            &format!(
                "assert.deepEqual(Object.keys(api).sort(),['{name}','xeno.fault']);assert.equal(api.{name}(),42n);"
            ),
        );
    }
    for (source, needle) in [
        (
            "fn f()->i64{return env::count();}fn main(){return;}",
            "host operations",
        ),
        (
            "fn main()->i64{let args=vec::new(u8);let mut out=vec::new(u8);return process::run(&args,&args,&mut out);}",
            "host operations",
        ),
        (
            "fn main()->i64{let args=vec::new(u8);let mut out=vec::new(u8);return process::run_quiet(&args,&args,&mut out);}",
            "host operations",
        ),
        (
            "fn main()->i64{let image=vec::new(u8);let mut out=vec::new(u8);return process::run_image(&image,&image,&mut out);}",
            "host operations",
        ),
        (
            "fn main(){let a=vec::new(u8);assert process::write_stderr(&a);return;}",
            "host operations",
        ),
        (r#"pub extern "C" fn f()->i64{return 42;}"#, "C ABI"),
    ] {
        let err = compile(&generator, source).unwrap_err();
        assert!(err.contains(needle), "{err}");
    }
}

#[test]
fn byte_streams_are_selected_by_use_and_guarded_at_the_guest_call_site() {
    let generator = compiler();
    for (source, imports) in [
        ("fn main(){io::write(255);return;}", "['write']"),
        ("fn main()->i64{return io::read();}", "['read']"),
    ] {
        let image = compile(&generator, source).unwrap();
        node(
            &image,
            &format!(
                "assert.deepEqual(WebAssembly.Module.imports(module).map(x=>x.name),{imports});api.main();"
            ),
        );
    }
    let source =
        "fn send(x:i64){io::write(x);return;}fn main()->i64{send(io::read());return io::read();}";
    let image = compile(&generator, source).unwrap();
    node(
        &image,
        &format!(
            r#"input.push(255);
        assert.equal(api.main(),-1n);
        assert.deepEqual(output,[255]);
        assert.deepEqual(offsets,[{}n,{}n,{}n]);
        assert.equal(api["xeno.fault"].value,0n);
        for(const bad of [-2,256]){{
            input.push(bad);
            assert.throws(()=>api.main(),WebAssembly.RuntimeError);
            assert.equal(api["xeno.fault"].value>>8n,{}n);
        }}"#,
            source.find("io::read").unwrap(),
            source.find("io::write").unwrap(),
            source.rfind("io::read").unwrap(),
            source.find("io::read").unwrap()
        ),
    );
    compare_fault(&generator, "fn main(){io::write(256);return;}");
    compare_fault(&generator, "fn main(){io::write(-1);return;}");
}

fn diagnostic_images(source: &str) -> [Vec<u8>; 2] {
    [
        compile(&compiler(), source).unwrap(),
        xeno::compile(source).unwrap().emit_wasm().unwrap(),
    ]
}

#[test]
fn diagnostic_writes_use_a_separate_optional_import_and_return_the_host_status() {
    let source = "pub fn send(x:i64)->bool{return io::write_err(x);}";
    for image in diagnostic_images(source) {
        node(
            &image,
            &format!(
                r#"assert.deepEqual(WebAssembly.Module.imports(module),
              [{{module:'xeno',name:'write_err',kind:'function'}}]);
            replies.push(0,1);
            assert.equal(api.send(0n),0);
            assert.equal(api.send(255n),1);
            assert.deepEqual(errors,[0,255]);
            assert.deepEqual(output,[]);
            assert.deepEqual(offsets,[{pos}n,{pos}n]);
            assert.equal(api["xeno.fault"].value,0n);"#,
                pos = source.find("io::write_err").unwrap(),
            ),
        );
    }
}

#[test]
fn diagnostic_writes_trap_at_the_call_for_invalid_bytes_or_non_boolean_replies() {
    let source = "pub fn send(x:i64)->bool{return io::write_err(x);}";
    for image in diagnostic_images(source) {
        node(
            &image,
            &format!(
                r#"const messages=Buffer.from(WebAssembly.Module.customSections(module,"xeno.errors")[0]).toString().split("\0");
            function trap(byte,reason){{
                assert.throws(()=>api.send(byte),WebAssembly.RuntimeError);
                const tag=api["xeno.fault"].value;
                assert.equal(tag>>8n,{pos}n);
                assert.equal(messages[Number(tag&255n)-1],reason);
            }}
            for(const byte of [-9223372036854775808n,-1n,256n,4294967296n,9223372036854775807n])trap(byte,"byte out of range");
            assert.deepEqual(errors,[]);
            for(const reply of [-1,2,2147483647,-2147483648]){{
                replies.push(reply);
                trap(65n,"invalid write_err result");
            }}
            assert.deepEqual(errors,[65,65,65,65]);
            assert.equal(api.send(66n),1);
            assert.equal(api["xeno.fault"].value,0n);"#,
                pos = source.find("io::write_err").unwrap(),
            ),
        );
    }
}

#[test]
fn diagnostic_imports_keep_user_calls_gc_types_and_decimal_output_distinct() {
    let generator = compiler();
    for (body, ports, expected) in [
        (
            "if send(io::read()){return 42;}",
            "['read','write_err']",
            "[]",
        ),
        (
            "if send(255){io::write(65);return 42;}",
            "['write','write_err']",
            "[65]",
        ),
        (
            r#"let mut bytes=vec::new(u8);
            vec::push(&mut bytes,u8(io::read()));
            if send(i64(vec::get(&bytes,0))){
                io::println(42);
                io::print("β");
                return 42;
            }"#,
            "['read','write','write_err']",
            "[52,50,10,206,178]",
        ),
    ] {
        let source = format!(
            "fn send(x:i64)->bool{{return io::write_err(x);}}fn main()->i64{{{body}return 0;}}"
        );
        let image = compile(&generator, &source).unwrap();
        node(
            &image,
            &format!(
                r#"
            assert.deepEqual(WebAssembly.Module.imports(module).map(x=>x.name),{ports});
            input.push(255,255);
            replies.push(0,1);
            assert.equal(api.main(),0n);
            assert.deepEqual(output,[]);
            assert.equal(api.main(),42n);
            assert.deepEqual(output,{expected});
            assert.deepEqual(errors,[255,255]);
            assert.equal(api["xeno.fault"].value,0n);
        "#
            ),
        );
    }
}

#[test]
fn text_output_and_decimal_extremes_work_through_the_standard_host() {
    let source = r#"fn greet(x:str)->str{return x;}
        fn main()->i64 {
            io::print(-9223372036854775808);io::println(9223372036854775807);
            let s=greet("β\0X");io::println(s);
            io::write(text::byte(s,1));io::print("");io::println(0);return text::len(s);
        }"#;
    let generator = compiler();
    let mut expected = Vec::new();
    xeno::compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut expected)
        .unwrap();
    let image = compile(&generator, source).unwrap();
    node(
        &image,
        "assert.deepEqual(Object.keys(api).sort(),['main','xeno.fault']);",
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("guest.wasm");
    std::fs::write(&file, image).unwrap();
    let actual = Command::new("node")
        .args(["--liftoff-only", "scripts/wasm.cjs"])
        .arg(file)
        .output()
        .unwrap();
    assert!(actual.status.success(), "{actual:?}");
    assert_eq!(actual.stdout, expected);
    for index in [-1, 2] {
        compare_fault(
            &generator,
            &format!(r#"fn main()->i64 {{return text::byte("β",{index});}}"#),
        );
    }
}

#[test]
fn typed_vectors_share_growth_through_loans_and_stay_private_to_wasm() {
    let generator = compiler();
    for source in [
        include_str!("../examples/verified/owned_bytes.xeno"),
        include_str!("../examples/verified/returned.xeno"),
        include_str!("../examples/verified/drain.xeno"),
        include_str!("../examples/verified/take.xeno"),
        include_str!("../examples/verified/text_bytes.xeno"),
    ] {
        compare_number(&generator, source);
    }
    let source = "fn grow(v:&mut Vec<u16>,n:i64) {
            let mut i=0;
            while i<n {vec::push(v,u16(i%65536));i=i+1;}
            return;
        }
        fn move(v:Vec<u16>)->Vec<u16>{return v;}
        fn size(n:i64)->i64 {
            let mut v=vec::new(u16);grow(&mut v,n);v=move(v);
            let last=vec::pop(&mut v);vec::set(&mut v,0,last);
            return i64(vec::get(&v,0))+vec::len(&v);
        }";
    let image = compile(&generator, source).unwrap();
    node(
        &image,
        r#"assert.deepEqual(Object.keys(api).sort(),["size","xeno.fault"]);
        assert.equal(api.size(100000n),134462n);"#,
    );
    for body in [
        "return vec::pop(&mut v);",
        "return vec::get(&v,0);",
        "vec::set(&mut v,-1,0);return 0;",
    ] {
        compare_fault(
            &generator,
            &format!("fn main()->i64{{let mut v=vec::new();{body}}}"),
        );
    }
}

#[test]
fn array_values_copy_independently_and_check_the_full_index_before_assignment() {
    let generator = compiler();
    for source in [
        "fn make(x:i64)->[i64;3]{return [x,x+1,x+2];}
         fn main()->i64 {
            let mut a=make(40);let b=a;a[2]=0;
            assert a[2]==0 && b[2]==42;
            assert make(1).len()==3;
            return b[2];
         }",
        "fn main()->i64 {let mut a=[u16(42);16];let b=a;a[2]=u16(0);return i64(b[2]);}",
        "fn main()->i64 {return [42,24][0];}",
    ] {
        compare_number(&generator, source);
    }
    for source in [
        "fn main()->i64{return [42,24][-1];}",
        "fn main()->i64{let a=[42,24];return a[4294967296];}",
        "fn main(){let mut a=[42,24];a[2]=1/0;return;}",
    ] {
        compare_fault(&generator, source);
    }
}

#[test]
fn slice_windows_share_reborrows_and_isolate_existing_array_copies() {
    let generator = compiler();
    for source in [
        include_str!("../examples/verified/packed_frame.xeno"),
        include_str!("../examples/verified/vector_window.xeno"),
        include_str!("../examples/verified/byte_order.xeno"),
        include_str!("../examples/verified/write_range.xeno"),
        "fn set(w:&mut [i64]){w[0]=42;return;}
         fn edit(w:&mut [i64]){set(&mut w[1..]);return;}
         fn main()->i64{let mut a=[0;4];let b=a;edit(&mut a[1..]);assert b[2]==0;return a[2];}",
        "fn len(x:&[i64])->i64{return x.len();}
         fn main()->i64{let mut a=vec::new();while vec::len(&a)<8193{vec::push(&mut a,0);}return len(&a[1..]);}",
    ]{compare_number(&generator,source);}
    for expr in ["&a[-1..]", "&a[3..2]", "&a[0..4]", "&a[..0]"] {
        compare_fault(
            &generator,
            &format!(
                "fn first(v:&[i64])->i64{{return v[0];}}
            fn main()->i64{{let a=[1;3];return first({expr});}}"
            ),
        );
    }
    compare_fault(&generator,"fn len(v:&[i64],x:i64)->i64{return v.len();}
        fn main()->i64{let mut a=vec::new();while vec::len(&a)<8193{vec::push(&mut a,0);}return len(&a[..],1/0);}");
}

#[test]
fn record_fields_follow_evaluation_order_and_updates_rebuild_only_the_selected_path() {
    let generator = compiler();
    for source in [
        include_str!("../examples/verified/inline_frame.xeno"),
        include_str!("../examples/verified/packet.xeno"),
        "struct Pair {low:i64,high:i64}
         fn take(p:Pair)->i64{return p.high;}
         fn main()->i64 {let p=Pair{high:2,low:take(Pair{low:0,high:40})};return p.high+p.low;}",
        "struct Inner{x:[u8;3],tag: u32} struct Outer{n:i64,inner:Inner}
         fn set(a:&mut [u8]){a[0]=u8(42);return;}
         fn main()->i64 {
            let inner=Inner{tag:u32(7),x:[u8(1);3]};
            let mut a=Outer{inner:inner,n:4};let b=a;
            a.inner.x=[u8(2);3];a.inner.x[0]=u8(3);
            set(&mut a.inner.x[1..]);
            assert b.inner.x[1]==u8(1) && a.inner.x[0]==u8(3);
            assert a.inner.tag==inner.tag && a.n==4;
            return i64(a.inner.x[1]);
         }",
    ] {
        compare_number(&generator, source);
    }
    let bytes = compile(&generator, include_str!("../examples/record_io.xeno")).unwrap();
    node(
        &bytes,
        "input.push(2,39);assert.equal(api.main(),42n);assert.deepEqual(Object.keys(api).sort(),['main','xeno.fault']);",
    );
}

#[test]
fn shared_stream_entry_publishes_only_finalized_module_bytes() {
    let source = "fn main()->i64 {return helper(21);}fn helper(n:i64)->i64{return n*2;}";
    let alternate = pack::with_entry(include_str!("../bootstrap/cli/stream.xeno"));
    let generic = xeno::compile(&alternate).unwrap();
    let mut bytes = Vec::new();
    let status = generic.run(&mut source.as_bytes(), &mut bytes);
    assert!(status.is_ok(), "{status:?}");
    assert_eq!(bytes, compile(&compiler(), source).unwrap());
}

#[test]
fn file_metadata_never_allocates_binding_slots_in_the_emitter() {
    let probe = pack::with_entry(
        r#"
        fn main() {
            let mut table=type_table();
            let mut source=declared_source(read_source(), &mut table);
            let mut plain=vec::new();
            begin_program(&mut plain,&source,&table,-1);
            let mut files=vec::new();
            let mut i=0;
            while i<1024 {vec::push(&mut files,97);i=i+1;}
            vec::push(&mut files,1024);
            vec::push(&mut files,source_length(&source));
            attach_files(&mut source,&files);
            let mut located=vec::new();
            begin_program(&mut located,&source,&table,-1);
            assert vec::len(&plain)==vec::len(&located);
            return;
        }
    "#,
    );
    let program = xeno::compile(&probe).unwrap();
    let source = "fn main()->i64{return mem::align_up(41,2);}";
    program
        .run(&mut source.as_bytes(), &mut Vec::new())
        .unwrap();
}
