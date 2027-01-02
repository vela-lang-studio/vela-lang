#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "bootstrap_interpreter/bytes.rs"]
mod bytes;
#[path = "bootstrap_interpreter/pack.rs"]
mod pack;
use pack::packed;

fn interpreter() -> xeno::Program {
    let source = packed();
    xeno::compile(&source).unwrap_or_else(|err| panic!("{}", err.render("interpreter", &source)))
}

fn run(vm: &xeno::Program, source: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    match vm.run(&mut source.as_bytes(), &mut output) {
        Ok(()) => Ok(output),
        Err(error) => {
            let text = String::from_utf8(output).unwrap();
            assert!(text.contains("#error byte "), "{error:?} {text}");
            Err(text)
        }
    }
}

#[test]
fn runs_a_checked_entry_and_only_prints_nonempty_results() {
    let vm = interpreter();
    assert_eq!(run(&vm, "fn main()->i64 {return 42;}").unwrap(), b"42\n");
    assert_eq!(run(&vm, "fn main() {return;}").unwrap(), b"");
    let invalid = "fn main()->i64 {return 42;} fn bad()->i64 {return false;}";
    let err = run(&vm, invalid).unwrap_err();
    assert!(
        err.contains("expected i64") && !err.starts_with("42"),
        "{err}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn guest_locks_neither_unlock_the_driver_nor_survive_normal_return() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().as_os_str().as_encoded_bytes();
    for (setup, guest, finish) in [
        (
            "assert fs::lock(&dir,false);",
            "assert !fs::unlock();assert !fs::lock(&dir,true);",
            "assert fs::unlock();",
        ),
        (
            "",
            "assert !fs::unlock();assert fs::lock(&dir,true);assert !fs::lock(&dir,true);assert fs::unlock();assert fs::lock(&dir,false);",
            "assert !fs::unlock();assert fs::lock(&dir,false);assert fs::unlock();",
        ),
    ] {
        let main = format!(
            "fn main() {{let dir=env::arg(0);{setup}interpret_source(read_source(),0);{finish}return;}}"
        );
        let source = format!("fn main()->i64 {{let dir=env::arg(0);{guest}return 42;}}");
        let driver = packed().replace(
            include_str!("../bootstrap/backends/interpreter/stream.xeno"),
            &main,
        );
        let vm = xeno::compile(&driver).unwrap();
        let mut output = Vec::new();
        vm.run_with_args(&mut source.as_bytes(), &mut output, &[path])
            .unwrap_or_else(|err| panic!("{err:?} {}", String::from_utf8_lossy(&output)));
        assert_eq!(output, b"42\n");
        std::fs::File::open(root.path())
            .unwrap()
            .try_lock()
            .unwrap();
    }
}

#[test]
fn driver_argument_prefix_is_not_visible_to_the_program() {
    let driver = packed().replace(
        include_str!("../bootstrap/backends/interpreter/stream.xeno"),
        "fn main(){interpret_source(read_source(),2);return;}",
    );
    let vm = xeno::compile(&driver).unwrap();
    let source = b"fn main()->i64 {assert env::count()==1;let arg=env::arg(0);return i64(vec::get(&arg,0));}";
    let mut output = Vec::new();
    vm.run_with_args(&mut &source[..], &mut output, &[b"run", b"program", b"*"])
        .unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn c_imports_and_entryless_exports_are_rejected_before_guest_output() {
    let vm = interpreter();
    seed_failure(
        &vm,
        r#"extern "C" fn external(x:i64)->i64;fn main(){io::print(99);return;}"#,
    );
    seed_failure(&vm, r#"pub extern "C" fn answer()->i64{return 42;}"#);
    let source = r#"pub extern "C" fn answer()->i64{return 42;} fn main()->i64{return answer();}"#;
    same(&vm, source);
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn bulk_operations_cannot_hide_unbounded_work_behind_one_instruction() {
    let source = "fn main() {
        let mut i=0;
        while i<128 {let a=[u8(0);65536];i=i+1;}
        return;
    }";
    let out = native_run::execute(&interpreter(), true, source.as_bytes());
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let output = String::from_utf8(out.stdout).unwrap();
    let at = source.find("a=[").unwrap();
    assert_eq!(
        output,
        format!("\n#error byte {at} interpreter work limit exceeded\n")
    );
}

#[test]
fn records_preserve_layout_nested_copies_and_field_evaluation_order() {
    let vm = interpreter();
    stream_input(include_str!("../examples/record_io.xeno"), &[2, 39]);
    for source in [
        include_str!("../examples/verified/packet.xeno"),
        include_str!("../examples/verified/inline_frame.xeno"),
        "struct Inner { x:[u16;3], flag:u64 }
         struct Frame { tag:u8, data:Inner }
         fn set(w:&mut [u16]) {w[0]=u16(42);return;}
         fn main()->i64 {
            assert mem::offset_of(Frame,data.x)==8;
            let inner=Inner{x:[u16(5);3], flag:u64(0xffffffffffffffff)};
            let mut f=Frame{data:inner,tag:u8(1)};
            f.data.x=[u16(9);3];assert inner.x[1]==u16(5);
            f.data=inner;set(&mut f.data.x[1..]);
            assert f.data.flag==~u64(0) && inner.x[1]==u16(5);
            let snapshot=f.data.x; f.data.x[1]=u16(0);
            return i64(snapshot[1]);
         }",
    ] {
        same(&vm, source);
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn window_limits_apply_to_the_selected_range_before_the_next_argument() {
    let vm = interpreter();
    let source = "fn len(v:&[i64],ignored:i64)->i64 {return v.len();}
    fn main()->i64 {
        let mut v=vec::new();
        while vec::len(&v)<8193 {vec::push(&mut v,42);}
        assert len(&v[1..],0)==8192;
        return len(&v[..],1/0);
    }";
    let at = source.find("[..]").unwrap();
    let out = native_run::execute(&vm, true, source.as_bytes());
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("\n#error byte {at} slice out of bounds\n")
    );
}

#[test]
fn slices_reborrow_checked_subranges_of_vectors_and_arrays() {
    let vm = interpreter();
    for source in [
        include_str!("../examples/verified/vector_window.xeno"),
        include_str!("../examples/verified/packed_frame.xeno"),
        include_str!("../examples/verified/byte_order.xeno"),
        include_str!("../examples/verified/write_range.xeno"),
        "fn adjust(a:&mut [i64]) requires a.len()==2; ensures a[1]==old(a[1])+2;
             {a[1]=a[1]+2;return;}
         fn main()->i64 {let mut a=[0,1,40,2];adjust(&mut a[1..3]);return a[2];}",
        "fn empty(a:&[u8])->i64{return a.len();}
         fn main()->i64 {let x=vec::new(u8);return empty(&x[..]);}",
    ] {
        same(&vm, source);
    }
    for body in ["f(&a[-1..])", "f(&a[3..2])", "f(&a[..5])", "f(&a[2..2])"] {
        seed_failure(
            &vm,
            &format!(
                "fn f(v:&[i64])->i64{{return v[0];}}fn main()->i64{{let a=[1;4];return {body};}}"
            ),
        );
    }
}

#[test]
fn arrays_copy_on_assignment_calls_old_and_return() {
    let vm = interpreter();
    for source in [
        "fn make(n:i64)->[i64;3] {return [n,n+1,n+2];}
         fn change(x:[i64;3])->[i64;3] ensures result[1]==old(x[1])+1; {
             let mut y=x;y[1]=x[1]+1;return y;
         }
         fn main()->i64 {
             let mut a=make(40);let b=a;a[1]=0;
             let c=change(b);assert b[1]==41;
             assert a[1]==0 && c.len()==3;
             return c[1];
         }",
        "fn main()->i64 {let mut a=[u64(0xffffffffffffffff);4];
             a[1]=u64(42);assert a[3]==~u64(0);return i64(a[1]);}",
        "fn main()->i64 {let mut i=0;while i<20 {let mut x=[i,i+1];x[1]=x[0]+2;i=x[1];} return [i,42][1];}",
    ] {
        same(&vm, source);
    }
    for source in [
        "fn main()->i64 {return [41,42][-1];}",
        "fn main()->i64 {let a=[1;2];return a[2];}",
        "fn main(){let mut a=[1;2];a[2]=1/0;return;}",
    ] {
        seed_failure(&vm, source);
    }
}

#[test]
fn host_arguments_are_owned_byte_vectors_without_the_executable_name() {
    let vm = interpreter();
    let source = b"fn main()->i64 {
        let mut a=env::arg(0);
        vec::set(&mut a,0,u8(42));
        let b=env::arg(0);
        assert vec::get(&b,0)==u8(255);
        assert vec::len(&b)==3;
        return env::count()+i64(vec::get(&a,0));
    }";
    let mut output = Vec::new();
    vm.run_with_args(&mut &source[..], &mut output, &[b"\xff\0x", b""])
        .unwrap_or_else(|err| panic!("{err:?} {}", String::from_utf8_lossy(&output)));
    assert_eq!(output, b"44\n");
    for index in ["-1", "0"] {
        seed_failure(
            &vm,
            &format!("fn main(){{let v=env::arg({index});return;}}"),
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn host_paths_and_binary_data_obey_the_same_create_and_read_contract() {
    let vm = interpreter();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("sub");
    let file = dir.join("bytes");
    let source = b"fn main()->i64 {
        let dir=env::arg(0);let file=env::arg(1);let data=env::arg(2);
        let mut output=vec::new(u8);
        assert fs::cwd(&mut output);
        assert vec::get(&output,0)==u8(47);
        assert fs::mkdir(&dir);
        assert !fs::mkdir(&dir);
        assert fs::create(&file,&data,false);
        assert !fs::create(&file,&data,false);
        assert fs::list(&dir,&mut output);
        assert vec::len(&output)==6;
        assert vec::get(&output,5)==u8(0);
        assert fs::read(&file,&mut output);
        assert !fs::read(&dir,&mut output);
        assert vec::len(&output)==3;
        io::write(i64(vec::get(&output,1)));
        let next=vec::new(u8);
        assert !fs::replace(&file,&next,&next);
        assert fs::replace(&file,&output,&next);
        assert !fs::replace(&file,&data,&next);
        assert fs::replace(&file,&next,&data);
        assert !fs::publish(&dir,&data,true);
        assert fs::publish(&file,&next,false);
        assert fs::publish(&file,&data,true);
        assert fs::same_file(&file,&file) && !fs::same_file(&dir,&file);
        return 42;
    }";
    let data = b"\0\xffX";
    let mut output = Vec::new();
    vm.run_with_args(
        &mut &source[..],
        &mut output,
        &[
            dir.as_os_str().as_encoded_bytes(),
            file.as_os_str().as_encoded_bytes(),
            data,
        ],
    )
    .unwrap_or_else(|err| panic!("{err:?} {}", String::from_utf8_lossy(&output)));
    assert_eq!(output, b"\xff42\n");
    assert_eq!(std::fs::read(&file).unwrap(), data);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn heap_reuses_dropped_vectors_and_reports_growth_limits_at_push() {
    let vm = interpreter();
    let transient = b"fn main()->i64 {
        let mut i=0;
        while i<42000 {
            let mut v=vec::new();
            vec::push(&mut v,1);vec::push(&mut v,2);vec::push(&mut v,3);
            i=i+1;
        }
        return i;
    }";
    let out = native_run::execute(&vm, true, transient);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42000\n");
    let source = "fn main(){let mut v=vec::new();while true{vec::push(&mut v,0);}return;}";
    let at = source.find("vec::push").unwrap();
    let out = native_run::execute(&vm, true, source.as_bytes());
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("\n#error byte {at} interpreter heap limit exceeded\n")
    );
}

#[test]
fn vectors_keep_ownership_and_checked_borrows_across_calls() {
    let vm = interpreter();
    stream_input(include_str!("../examples/bytes.xeno"), b"\0Xeno\xff!\n");
    for ty in ["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"] {
        let source = format!(
            "fn bump(values:&mut Vec<{ty}>) requires vec::len(values)>0;
            ensures vec::get(values,0)==old(vec::get(values,0))+{ty}(2);
            {{let n=vec::get(values,0);vec::set(values,0,n+{ty}(2));return;}}
            fn moved(v:Vec<{ty}>)->Vec<{ty}> {{return v;}}
            fn main()->i64 {{
                let mut v=vec::new({ty});
                let mut i=0;
                while i<40 {{vec::push(&mut v,{ty}(40));i=i+1;}}
                v=moved(v);
                bump(&mut v);
                let last=vec::pop(&mut v);
                assert last=={ty}(40);
                assert vec::len(&v)==39;
                return i64(vec::get(&v,0));
            }}"
        );
        same(&vm, &source);
    }
    for body in [
        "return vec::pop(&mut v);",
        "return vec::get(&v,-1);",
        "vec::set(&mut v,0,1);return 1;",
    ] {
        seed_failure(
            &vm,
            &format!("fn main()->i64 {{let mut v=vec::new();{body}}}"),
        );
    }
}

fn stream_input(source: &str, input: &[u8]) {
    let driver = format!(
        "fn main() {{
        let mut source=vec::new();
        while vec::len(&source)<{} {{vec::push(&mut source,io::read());}}
        compile_source(source);
        return;
    }}",
        source.len()
    );
    let vm = xeno::compile(&packed().replace(
        include_str!("../bootstrap/backends/interpreter/stream.xeno"),
        &driver,
    ))
    .unwrap();
    let mut expected = Vec::new();
    xeno::compile(source)
        .unwrap()
        .run(&mut &input[..], &mut expected)
        .unwrap();
    let mut actual = Vec::new();
    let stream = [source.as_bytes(), input].concat();
    vm.run(&mut stream.as_slice(), &mut actual)
        .unwrap_or_else(|err| panic!("{err:?} {}", String::from_utf8_lossy(&actual)));
    assert_eq!(actual, expected);
}

#[test]
fn guest_stdin_is_distinct_from_the_checked_source() {
    stream_input(
        "fn main()->i64 {io::write(io::read());io::write(io::read());return io::read();}",
        b"\0\xff",
    );
}

#[test]
fn text_and_byte_io_handle_utf8_zero_bytes_and_eof() {
    let vm = interpreter();
    for source in [
        r#"fn main()->i64 {
              let s="A\0β"; io::print(s); io::println(text::len(s));
              io::write(text::byte(s,2)); io::write(text::byte(s,3));
              return io::read();
        }"#,
        r#"fn echo(x:str)->str {io::print(-42);return x;}
           fn main(){io::println(echo(" hello\tλ")); io::write(255);return;}"#,
        r#"fn main()->i64 {
              io::print(""); io::print("12345678");
              let s="1234567β\0abcdefλ"; io::println(s);
              let mut i=0;
              while i<text::len(s) { io::write(text::byte(s,i)); i=i+1; }
              return text::len(s);
        }"#,
    ] {
        same(&vm, source);
    }
    for source in [
        "fn main(){io::write(256);return;}",
        "fn main(){io::write(-1);return;}",
        r#"fn main()->i64{return text::byte("A",-1);}"#,
        r#"fn main()->i64{return text::byte("β",2);}"#,
        r#"fn main()->i64{return text::byte("1234567β",9);}"#,
    ] {
        seed_failure(&vm, source);
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn literal_storage_counts_words_while_text_counts_bytes() {
    let vm = interpreter();
    let run = |len| {
        let source = format!(
            r#"fn main()->i64{{return text::len("{}");}}"#,
            "a".repeat(len)
        );
        native_run::execute(&vm, true, source.as_bytes())
    };
    let words = 1_048_576;
    let fits = run(words);
    assert!(fits.status.success(), "{fits:?}");
    assert_eq!(fits.stdout, b"1048576\n");
    let full = run(8 * words);
    assert_eq!(full.status.code(), Some(1), "{full:?}");
    assert_eq!(
        full.stdout,
        b"\n#error byte 3 interpreter program limit exceeded\n"
    );
}

#[test]
fn bitwise_and_shift_semantics_use_the_left_operand_width() {
    let vm = interpreter();
    same(&vm, include_str!("../examples/integers.xeno"));
    for (ty, bits) in [
        ("u8", 8),
        ("i8", 8),
        ("u16", 16),
        ("i16", 16),
        ("u32", 32),
        ("i32", 32),
        ("u64", 64),
        ("i64", 64),
    ] {
        let msb = format!("({ty}(1)<<{})", bits - 1);
        let expected = if ty.starts_with('u') { 1 } else { -1 };
        same(
            &vm,
            &format!(
                "fn main()->i64 {{
            let high={msb}; assert (high<<1)=={ty}(0);
            assert (~{ty}(0)^high)==~high;
            assert (high|{ty}(2))&high==high;
            assert i64(high>>{})=={expected};
            return i64((~high)&{ty}(42));
        }}",
                bits - 1
            ),
        );
        for n in [-1, bits] {
            seed_failure(&vm, &format!("fn main() {{let x={ty}(1)>>{n}; return;}}"));
        }
    }
}

#[test]
fn unsigned_high_bits_are_values_in_comparisons_arithmetic_and_casts() {
    let vm = interpreter();
    let declaration = "let high=u64(0x8000000000000000); let top=u64(0xffffffffffffffff);";
    same(
        &vm,
        &format!(
            "fn main()->i64 {{{declaration}
        assert top>high && high>u64(0) && u64(12)<top;
        assert high>=high && high<=top && top!=high;
        assert top-high==u64(0x7fffffffffffffff);
        assert high+u64(0x7fffffffffffffff)==top;
        assert top/u64(3)==u64(0x5555555555555555);
        assert top%high==u64(0x7fffffffffffffff);
        assert u64(0x4000000000000000)*u64(2)==high;
        return i64((top-u64(42))%u64(100));
    }}"
        ),
    );
    for expression in [
        "top+u64(1)",
        "high+high",
        "high-top",
        "top*u64(2)",
        "top/u64(0)",
        "top%u64(0)",
        "-top",
        "u64(-1)",
        "i64(high)",
        "i8(top)",
    ] {
        seed_failure(
            &vm,
            &format!("fn main() {{{declaration} let x={expression}; return;}}"),
        );
    }
}

#[test]
fn narrow_arithmetic_and_checked_casts_preserve_signed_ranges() {
    let vm = interpreter();
    for (ty, lo, hi) in [
        ("i8", -128_i64, 127_i64),
        ("u8", 0, 255),
        ("i16", -32768, 32767),
        ("u16", 0, 65535),
        ("i32", -2147483648, 2147483647),
        ("u32", 0, 4294967295),
    ] {
        same(
            &vm,
            &format!("fn main()->i64 {{return i64({ty}({hi})+{ty}({lo}));}}"),
        );
        for expression in [
            format!("{ty}({})", hi + 1),
            format!("{ty}({})", lo - 1),
            format!("{ty}({hi})+{ty}(1)"),
            format!("{ty}({lo})-{ty}(1)"),
            format!("{ty}({hi})*{ty}({hi})"),
        ] {
            seed_failure(
                &vm,
                &format!("fn main()->i64 {{return i64({expression});}}"),
            );
        }
        if lo < 0 {
            for op in ["/", "%"] {
                seed_failure(
                    &vm,
                    &format!("fn main()->i64 {{return i64({ty}({lo}){op}{ty}(-1));}}"),
                );
            }
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn deep_recursion_and_wide_frames_fail_at_the_guest_call_site() {
    let vm = interpreter();
    for (count, reason) in [(0, "stack"), (800, "memory")] {
        let mut source = String::from("fn again()->i64 {");
        for n in 0..count {
            source.push_str(&format!("let x{n}={n};"));
        }
        source.push_str("return again();}fn main()->i64{return again();}");
        let at = source.find("again();").unwrap();
        let out = native_run::execute(&vm, true, source.as_bytes());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("\n#error byte {at} interpreter {reason} limit exceeded\n")
        );
    }
}

#[test]
fn contracts_guard_calls_and_keep_old_values_through_return() {
    let vm = interpreter();
    same(&vm, "fn inc(x:i64)->i64 requires x>=0; ensures result==old(x)+1; decreases 1/0; {
        if x==0 {return 1;} return x+1;
    } fn main()->i64 {let mut i=0; while i<42 invariant i<=42; decreases 1/0; {i=inc(i);} assert i==42; return i;}");
    for source in [
        "fn main(){assert 2<1; return;}",
        "fn main()->i64 requires false; {return 42;}",
        "fn main()->i64 ensures result==1; {return 42;}",
        "fn main(){let mut x=0;while x<1 invariant x==0; {x=1;}return;}",
        "fn f(x:i64)->i64 requires x>0; ensures result==old(1/x); {return 1;} fn main()->i64{return f(0);}",
        "fn f(x:i64)->i64 ensures result==old(1/x); {return 1;} fn main()->i64{return f(0);}",
    ] {
        seed_failure(&vm, source);
    }
}

#[test]
fn nested_and_recursive_calls_keep_their_arguments_and_return_to_the_right_expression() {
    let vm = interpreter();
    for source in [
        "fn main()->i64 {return plus(twice(8),twice(13));}
         fn plus(x:i64,y:i64)->i64{return x+y;} fn twice(x:i64)->i64{return x*2;}",
        "fn main()->i64 {return fib(9)+8;}
         fn fib(n:i64)->i64 {if n<2 {return n;} return fib(n-1)+fib(n-2);}",
        "fn nop(){return;} fn main()->i64 {nop();return 42;}",
        "fn even(n:i64)->bool {return n==0 || odd(n-1);}
         fn odd(n:i64)->bool {return n!=0 && even(n-1);}
         fn main()->i64 {if even(12){return 42;} return 0;}",
    ] {
        same(&vm, source);
    }
}

#[test]
fn inline_arguments_text_and_array_items_resume_at_the_next_instruction() {
    let vm = interpreter();
    same(
        &vm,
        r#"fn pick(a:i64,b:i64,c:i64)->i64 requires a==1; ensures result==42; {return a+b+c;}
        fn main(){
            let v=[1,2,39];
            let a=[7;3];
            if text::byte("123456789",8)==57 && a[2]==7 {
                let val=pick(v[0],v[1],v[2]);
                assert val==42;
                io::write(val);
            } else {assert false;}
            io::write(65);
            return;
        }"#,
    );
}

#[test]
fn loops_reenter_the_condition_and_preserve_only_live_bindings() {
    let vm = interpreter();
    same(
        &vm,
        "fn main()->i64 {
        let mut n=0; let mut i=0;
        while i<6 {
            let mut j=0;
            while j<7 {n=n+1; j=j+1;}
            i=i+1;
        }
        return n;
    }",
    );
    same(
        &vm,
        "fn main()->i64 {while false {return 0;} while true {return 42;} return 1;}",
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "support/native_run.rs"]
mod native_run;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn runaway_loops_fail_at_the_execution_limit() {
    let result = native_run::execute(&interpreter(), true, b"fn main(){while true {} return;}");
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        result.stdout,
        b"\n#error byte 3 interpreter instruction limit exceeded\n"
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn the_last_allowed_instruction_precedes_a_rejected_output_call() {
    let vm = interpreter();
    // Two initial instructions, nine per iteration and four for the final test.
    // Each write takes two instructions, including the byte constant.
    for n in [111108, 111109] {
        let source = format!(
            "fn main(){{let mut i=0;while i<{n}{{i=i+1;}}
             io::write(65);io::write(66);io::write(67);io::write(68);
             io::write(69);io::write(70);io::write(71);return;}}"
        );
        let out = native_run::execute(&vm, true, source.as_bytes());
        if n == 111108 {
            assert!(out.status.success(), "{out:?}");
            assert_eq!(out.stdout, b"ABCDEFG");
        } else {
            let at = source.rfind("io::write").unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(
                out.stdout,
                format!("ABCDEF\n#error byte {at} interpreter instruction limit exceeded\n")
                    .as_bytes()
            );
        }
    }
}

fn same(vm: &xeno::Program, source: &str) {
    let mut expected = vec![];
    xeno::compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut expected)
        .unwrap();
    assert_eq!(run(vm, source).unwrap(), expected, "{source}");
}

#[test]
fn short_circuit_conditions_skip_dead_traps_and_select_one_branch() {
    let vm = interpreter();
    for source in [
        "fn main()->i64 {if true || (1 / 0 == 0) {return 42;} return 0;}",
        "fn main()->i64 {if false && 1 / 0 == 0 {return 1;} else {return 42;}}",
        "fn main()->i64 {let mut a=0; if (false || (2 < 3 && !false)) && true != false { a=5; } else {a=9;} return a;}",
        "fn main()->i64 {if -2 <= -3 || 1 >= 2 {return 0;} if 2 > 1 && 4 == 4 {return 42;} return 1;}",
    ] {
        same(&vm, source);
    }
    seed_failure(&vm, "fn main(){if false || 1 / 0 == 0 {return;} return;}");
}

fn seed_failure(vm: &xeno::Program, source: &str) {
    let program = xeno::compile(source).unwrap();
    let mut output = vec![];
    let error = program.run(&mut &b""[..], &mut output).unwrap_err();
    let pos = error.offset.unwrap();
    let actual = run(vm, source).unwrap_err();
    let expected = format!("\n#error byte {pos} {}\n", error.message);
    assert_eq!(actual, expected, "{source}");
}

#[test]
fn arithmetic_errors_point_at_the_guest_operator() {
    let vm = interpreter();
    for expression in [
        "1 / 0",
        "5 % 0",
        "9223372036854775807 + 1",
        "-9223372036854775808 + -1",
        "-9223372036854775808 - 1",
        "9223372036854775807 - -1",
        "9223372036854775807 * 2",
        "-4611686018427387905 * 2",
        "-9223372036854775808 * -1",
        "4611686018427387905 * -2",
        "-9223372036854775808 / -1",
        "-9223372036854775808 % -1",
        "-(-9223372036854775808)",
    ] {
        seed_failure(&vm, &format!("fn main()->i64 {{return {expression};}}"));
    }
}

#[test]
fn local_writes_and_expression_order_match_the_seed() {
    let vm = interpreter();
    for source in [
        "fn main()->i64 {let x=40;let mut y=x; y=42; return y;}",
        "fn main()->i64 {let x=8;let mut y=5; y=x*y; return y+6/3;}",
        "fn main()->i64 {let x=-16;return -x+(-9%7)-3;}",
    ] {
        same(&vm, source);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn guest_standard_error_preserves_bytes_and_leaves_stdout_separate() {
    let vm = interpreter();
    let source = b"fn main()->i64 {
        let mut bytes=vec::new(u8);
        assert process::write_stderr(&bytes);
        vec::push(&mut bytes,u8(0));
        vec::push(&mut bytes,u8(255));
        assert process::write_stderr(&bytes);
        assert vec::len(&bytes)==2;
        return 42;
    }";
    for direct in [true, false] {
        let result = native_run::execute(&vm, direct, source);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, b"42\n");
        assert_eq!(result.stderr, b"\0\xff");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn host_inputs_obey_the_guest_heap_budget_and_keep_the_old_bytes_on_failure() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("interpreter");
    let source = dir.path().join("input");
    std::fs::write(
        &source,
        b"fn main()->i64{
        let mut bytes=vec::new(u8);
        vec::push(&mut bytes,u8(42));
        let mut ok=false;
        if env::count()==0 {
            ok=process::image(&mut bytes);
        } else {
            let path=env::arg(0);
            ok=fs::read_private(&path,&mut bytes);
        }
        if ok {
            assert vec::get(&bytes,0)==u8(127);
            if vec::len(&bytes)==262144 {
                let mut key=vec::new(u8);
                vec::push(&mut key,u8(65));
                let mut first=vec::new(u8);
                assert env::var(&key,&mut first);
                assert vec::len(&first)==65537;
                let mut second=vec::new(u8);
                vec::push(&mut second,u8(42));
                assert !env::var(&key,&mut second);
                assert vec::len(&second)==1 && vec::get(&second,0)==u8(42);
            }
            return vec::len(&bytes);
        }
        assert vec::len(&bytes)==1;
        return i64(vec::get(&bytes,0));
    }",
    )
    .unwrap();
    let mut image = interpreter().emit_elf().unwrap();
    let len = image.len();
    // One 262144-cell image leaves space for only one 131072-cell environment value.
    for (wanted, result) in [(len, len), (262144, 262144), (262145, 42), (4194304, 42)] {
        image.resize(wanted, 0);
        std::fs::write(&exe, &image).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        for file in [None, Some(&exe)] {
            let out = Command::new(&exe)
                .env("A", "v".repeat(65537))
                .args(file)
                .stdin(std::fs::File::open(&source).unwrap())
                .output()
                .unwrap();
            assert!(out.status.success(), "{file:?}: {out:?}");
            assert_eq!(out.stdout, format!("{result}\n").as_bytes());
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn interpreted_processes_preserve_raw_bytes_and_unchanged_output_on_launch_failure() {
    let vm = interpreter();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("application");
    let guest = xeno::compile(
        "fn main()->i64{assert env::count()==0;io::write(io::read());return io::read();}",
    )
    .unwrap()
    .emit_elf()
    .unwrap();
    std::fs::write(&file, guest).unwrap();
    let source = b"fn main()->i64 {
        let mut args=env::arg(0);
        vec::push(&mut args,u8(0));
        let mut data=vec::new(u8);
        vec::push(&mut data,u8(0));
        vec::push(&mut data,u8(255));
        let mut out=vec::new(u8);
        vec::push(&mut out,u8(7));
        assert process::run(&args,&data,&mut out)==0;
        assert vec::len(&out)==2 && vec::get(&out,0)==u8(0);
        let bad=vec::new(u8);
        assert process::run(&bad,&data,&mut out)<0;
        let mut noisy=env::arg(1);
        vec::push(&mut noisy,u8(0));
        assert process::run_quiet(&noisy,&data,&mut out)==-4096;
        assert vec::get(&out,1)==u8(255);
        assert process::run_quiet(&args,&bad,&mut out)==0;
        assert vec::len(&out)==0;
        let mut image=vec::new(u8);
        let file=env::arg(2);
        assert fs::read(&file,&mut image);
        assert process::run_image(&image,&data,&mut out)==0;
        assert vec::len(&out)==5 && vec::get(&out,0)==u8(0);
        assert process::run_image(&bad,&data,&mut out)==-8;
        assert vec::len(&out)==5 && vec::get(&out,1)==u8(50);
        vec::push(&mut args,u8(0));
        assert process::run_files(&args,&data,&mut out)==-22;
        assert vec::len(&out)==5;
        let mut files=vec::new(u8);
        vec::push(&mut files,u8(1));
        while vec::len(&files)<8 {vec::push(&mut files,u8(0));}
        vec::push(&mut files,u8(42));
        assert process::run_files(&args,&files,&mut out)==0;
        assert vec::len(&out)==1 && vec::get(&out,0)==u8(42);
        return i64(vec::get(&data,1));
    }";
    let mut output = Vec::new();
    vm.run_with_args(
        &mut &source[..],
        &mut output,
        &[
            b"/bin/cat",
            b"/bin/cat\0/dev/null/not-a-directory",
            file.as_os_str().as_encoded_bytes(),
        ],
    )
    .unwrap_or_else(|err| panic!("{err:?} {}", String::from_utf8_lossy(&output)));
    assert_eq!(output, b"255\n");
}
