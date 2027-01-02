use super::{Session, success};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

fn run(session: &Session, source: &str, client: &str) -> PathBuf {
    let object = session.client(source, client);
    let output = session.invoke("program", b"");
    assert!(output.status.success(), "{output:?}");
    object
}

fn listing(object: &Path) -> String {
    let listing = success(
        Command::new("objdump")
            .args(["-d", "-M", "att", "--no-show-raw-insn"])
            .arg(object),
    );
    String::from_utf8(listing).unwrap()
}

fn count_ops(object: &Path, ops: &[&str]) -> usize {
    listing(object)
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .filter(|op| ops.contains(op))
        .count()
}

#[test]
fn vector_lengths_need_no_runtime_calls_for_either_mapping_state() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn count()->i64 {
            let mut fresh=vec::new(u8);
            let empty=vec::len(&fresh);
            vec::push(&mut fresh,u8(19));
            let mut words=vec::new();
            vec::push(&mut words,42);
            let n=vec::len(&words);
            let last=vec::pop(&mut words);
            return empty*1000+vec::len(&fresh)*100+n*10+vec::len(&words);
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) { return count() != 110; }",
    );
    let control = source
        .replace("vec::len(&fresh)", "0")
        .replace("vec::len(&words)", "0");
    let calls = &["call"];
    assert_eq!(
        count_ops(&object, calls),
        count_ops(&session.object(&control, "control.o"), calls)
    );
}

#[test]
fn vector_reads_from_a_local_or_borrow_need_no_argument_stack_slots() {
    let session = Session::bootstrap();
    let source = r#"
        fn read(v:&Vec<i64>,index:i64)->i64 {return vec::get(v,index);}
        pub extern "C" fn inspect(index:i64)->i64 {
            let mut data=vec::new();
            vec::push(&mut data,41);
            vec::push(&mut data,37);
            let n=vec::len(&data);
            let x=vec::get(&data,0);
            let y=vec::get(&data,index);
            return read(&data,index)+n+x+y;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) { return inspect(0)!=125 || inspect(1)!=117; }",
    );
    let basic = source
        .replace("vec::get(v,index)", "index")
        .replace("vec::get(&data,index)", "index")
        .replace("vec::get(&data,0)", "0")
        .replace("vec::len(&data)", "2");
    let control = session.object(&basic, "control.o");
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&control, &["push"])
    );
}

#[test]
fn vector_growth_access_and_removal_use_short_branches_around_their_slow_paths() {
    fn short_bounds(object: &Path) -> usize {
        let bytes = success(Command::new("objdump").arg("-dw").arg(object));
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .filter(|line| {
                let mut words = line.split_whitespace().skip(1);
                matches!(words.next(), Some("72" | "73"))
                    && matches!(words.nth(1), Some("jb" | "jae"))
            })
            .count()
    }

    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn access(index:i64)->i64 {
            let mut data=vec::new();
            vec::push(&mut data,41);
            let n=vec::get(&data,index);
            vec::set(&mut data,index,n+1);
            return vec::pop(&mut data);
        }
    "#;
    let object = run(&session, source, "int main(void) { return access(0)!=42; }");
    let basic = session.object(
        r#"pub extern "C" fn access(index:i64)->i64 {return index;}"#,
        "control.o",
    );
    assert_eq!(short_bounds(&object), short_bounds(&basic) + 4);
}

#[test]
fn word_and_byte_access_check_the_unscaled_index_in_the_caller() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn access_at(index:i64)->i64 {
            let mut words=vec::new();
            let mut bytes=vec::new(i8);
            vec::push(&mut words,1);
            vec::push(&mut bytes,i8(2));
            vec::set(&mut words,index,-4294967297);
            vec::set(&mut bytes,index,i8(-111));
            return vec::get(&words,index)+i64(vec::get(&bytes,index));
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) { return access_at(0) != -INT64_C(4294967408); }",
    );
    let control = format!("{}return 0;}}", source.split("vec::set").next().unwrap());
    let bounds = &["jb", "jae"];
    assert_eq!(
        count_ops(&object, bounds),
        count_ops(&session.object(&control, "control.o"), bounds) + 4
    );
}

#[test]
fn word_appends_and_removals_use_the_same_inline_capacity_and_length_checks_as_bytes() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn grow()->i64 {
            let mut v=vec::new();
            let mut i=0;
            while i<4097 {
                vec::push(&mut v,i);
                i=i+1;
            }
            return vec::pop(&mut v);
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) { return grow() != 4096; }",
    );
    let bytes = source
        .replace("vec::new()", "vec::new(u8)")
        .replace("v,i);", "v,u8(i & 255));")
        .replace("return vec::pop(&mut v);", "return i64(vec::pop(&mut v));");
    let checks = &["jb", "jae"];
    assert_eq!(
        count_ops(&object, checks),
        count_ops(&session.object(&bytes, "bytes.o"), checks)
    );
}

#[test]
fn mutable_loop_words_need_no_frame_accesses_between_calls() {
    let session = Session::bootstrap();
    let source = r#"
        fn delta(x:i64)->i64 {
            let mut first=20;
            let mut second=30;
            let mut third=40;
            while first<x {first=first+1;}
            if x<2 {return first+second+third-89;}
            return 1;
        }
        pub extern "C" fn sum(input:i64)->i64 {
            if input<0 {return -1;}
            let mut a=input;
            if a==0 {return 0;}
            let mut b=3;
            let mut c=5;
            while b>0 {a=a+b; c=c+a; b=b-delta(b);}
            return a+c;
        }
    "#;
    let object = run(
        &session,
        source,
        r#"
        extern int64_t checked_sum(int64_t);
        __asm__(".text\nchecked_sum:\n"
                "push %r13; push %r14; push %r15\n"
                "mov $101,%r13; mov $102,%r14; mov $103,%r15\n"
                "call sum\n"
                "cmp $101,%r13; jne 1f; cmp $102,%r14; jne 1f; cmp $103,%r15; je 2f\n"
                "1: mov $-100,%rax\n"
                "2: pop %r15; pop %r14; pop %r13; ret\n");
        int main(void) {
            return checked_sum(-1)!=-1 || checked_sum(0)!=0 ||
                   checked_sum(1)!=29 || checked_sum(4)!=41;
        }
        "#,
    );
    let basic = source.replace("while b>0 {a=a+b; c=c+a; b=b-delta(b);}", "while b>0 {}");
    let control = session.object(&basic, "control.o");
    let accesses = |file: &Path| listing(file).matches("(%rbp)").count();
    assert_eq!(accesses(&object), accesses(&control));
}

#[test]
fn operations_use_a_resident_local_directly_as_the_right_operand() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn calc(value:i64)->i64 {
            let mut index=0;
            let mut factor=3;
            let mut adjust=5;
            while index<0 {index=index+1;}
            let mut v=vec::new();
            vec::push(&mut v,factor);
            let x=vec::get(&v,index);
            assert x == factor;
            if value<factor {return value-adjust;}
            return (value*factor+adjust)^index;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) { return calc(4)!=17 || calc(1)!=-4; }",
    );
    let basic = source
        .replace("vec::push(&mut v,factor);", "")
        .replace("vec::get(&v,index)", "value")
        .replace("value<factor", "value<3")
        .replace("value-adjust", "value-5")
        .replace("(value*factor+adjust)^index", "value");
    let control = session.object(&basic, "control.o");
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&control, &["push"])
    );
}

#[test]
fn narrow_vector_reads_extend_the_loaded_value_in_one_instruction() {
    let session = Session::bootstrap();
    let mut source = String::new();
    let mut client = String::from("int main(void) {");
    for (ty, expected) in [
        ("i8", -128i64),
        ("u8", 255),
        ("i16", -32768),
        ("u16", 65535),
        ("i32", -2147483648),
        ("u32", 4294967295),
    ] {
        source.push_str(&format!(
            r#"pub extern "C" fn read_{ty}(x:{ty})->i64 {{
                let mut v=vec::new({ty});
                vec::push(&mut v,x);
                let a=vec::get(&v,0);
                return i64(a)+i64(vec::pop(&mut v));
            }}"#
        ));
        client.push_str(&format!(
            "if (read_{ty}({expected}) != {}) return 1;",
            expected * 2
        ));
    }
    client.push_str("return 0;}");
    let object = run(&session, &source, &client);
    let reads = listing(&object);
    for op in ["movsbq", "movzbl", "movswq", "movzwl", "movslq"] {
        assert_eq!(
            reads
                .lines()
                .filter(|line| { line.contains(op) && line.contains("0x10(%rax,%rsi,") })
                .count(),
            2,
            "{op}"
        );
    }
}

#[test]
fn text_and_io_keep_the_last_argument_in_the_accumulator() {
    let session = Session::bootstrap();
    let source = r#"
        fn output(s:str)->i64 {
            io::write(text::byte(s,0));
            io::print(s);
            io::println(text::len(s));
            return text::byte(s,text::len(s)-1);
        }
        pub extern "C" fn display()->i64 {return output("hi");}
    "#;
    let object = session.client(source, "int main(void) {return display()!=105;}");
    let output = session.invoke("program", b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"hhi2\n");
    let basic = session.object(
        r#"fn output(s:str)->i64 {return 105;} pub extern "C" fn display()->i64 {return output("hi");}"#,
        "control.o",
    );
    // Each byte lookup still saves the string while evaluating the index.
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&basic, &["push"]) + 2
    );
}

#[test]
fn far_owners_and_overflowing_register_sets_keep_their_frame_slots() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn run(x:i64)->i64 {
            let mut a=x;
            let mut b=x+1;
            let mut c=x+2;
            let mut d=x+3;
            let padding=[x;12];
            let mut e=x+4;
            while a<x {a=a+1;}
            let mut v=vec::new();
            vec::push(&mut v,a);
            vec::push(&mut v,d);
            e=e+padding[10];
            d=d+vec::get(&v,1);
            return a+b+c+d+e+vec::len(&v)+vec::pop(&mut v);
        }
        pub extern "C" fn later(x:i64)->i64 {
            let padding=[x;14];
            let mut at=x+1;
            let mut past=x+2;
            while at<x {at=at+1;}
            at=at+1;
            past=past+2;
            return padding[13]+at+past;
        }
    "#;
    run(
        &session,
        source,
        "int main(void) {return run(2)!=34 || run(-2)!=2 || later(5)!=21;}",
    );
}

#[test]
fn straight_line_mutation_and_conditional_loops_pay_no_register_save_cost() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn step(x:i64)->i64 {
            let mut a=x;
            let mut b=x+1;
            let mut c=x+2;
            if x<0 {while a<0 {a=a+1;}}
            a=a+1; b=b+1; c=c+1;
            return a-b+c;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) {return step(13)!=15 || step(-7)!=2;}",
    );
    let base = session.object(
        r#"pub extern "C" fn step(x:i64)->i64 {return x;}"#,
        "control.o",
    );
    for reg in ["%r13", "%r14", "%r15"] {
        assert_eq!(
            listing(&object).matches(reg).count(),
            listing(&base).matches(reg).count()
        );
    }
}

#[test]
fn a_loop_condition_observes_the_current_locals_and_runs_once_per_test() {
    let session = Session::bootstrap();
    let source = r#"
        fn more(v:&mut Vec<i64>,limit:i64)->bool {
            let previous=vec::get(v,0);
            vec::set(v,0,previous+1);
            return previous<limit;
        }
        pub extern "C" fn count(n:i64)->i64
            ensures result==old(n)*4+1;
        {
            let mut k=n;
            let mut v=vec::new();
            vec::push(&mut v,45);
            v=vec::new();
            vec::push(&mut v,0);
            if n<0 {return n*4+1;}
            while more(&mut v,n) {k=k+1;}
            let mut sum=vec::get(&v,0);
            if n==0 {return sum;}
            let mut i=0;
            while i<n {
                let mut j=1;
                while j>0 {sum=sum+j; j=j-1;}
                i=i+1;
            }
            return sum+k;
        }
    "#;
    run(
        &session,
        source,
        "int main(void) {return count(-1)!=-3 || count(0)!=1 || count(9)!=37;}",
    );
}

#[test]
fn frame_offsets_on_both_sides_of_the_signed_byte_limit_stay_distinct() {
    let session = Session::bootstrap();
    let parameters = (0..15).map(|i| format!("p{i}:i64,")).collect::<String>();
    let locals = (0..16)
        .map(|i| format!("let mut v{i}={i};"))
        .collect::<String>();
    // p0 and p1 are at +128 and +120. v14 and v15 are at -128 and -136.
    let source = format!(
        r#"
        pub extern "C" fn frame({parameters})->i64 {{
            {locals}
            v14=p1+v14;
            v15=p0+v15;
            assert v14==21 && v15==118;
            return p1+v14+p1+v14+p1+v14;
        }}
    "#
    );
    let object = run(
        &session,
        &source,
        "int main(void) {return frame(103,7,0,0,0,0,0,0,0,0,0,0,0,0,0)!=84;}",
    );
    let far = source.replace("p1+v14+p1+v14+p1+v14", "p0+v15+p0+v15+p0+v15");
    let far_object = session.object(&far, "far.o");
    assert!(object.metadata().unwrap().len() < far_object.metadata().unwrap().len());
}

#[test]
fn binary_operations_with_nonnegative_signed_word_immediates_need_no_operand_push() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn calculate(x:i64)->i64 {
            if x==0 {return 5;}
            return ((((x+7)-9)&255)|512)^32;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) {return calculate(0)!=5 || calculate(43)!=521 || calculate(-4)!=730;}",
    );
    let control = session.object(
        r#"pub extern "C" fn calculate(x:i64)->i64 {return x;}"#,
        "base.o",
    );
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&control, &["push"])
    );
}

#[test]
fn binary_operations_can_read_a_nearby_word_without_a_temporary_stack_slot() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn combine(a:i64,b:i64)->i64 {
            if a<b {return 0;}
            return ((((a+b)-b)&b)|b)^a;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) {return combine(2,7)!=0 || combine(7,2)!=5 || combine(-1,-3)!=2;}",
    );
    let control = session.object(
        r#"pub extern "C" fn combine(a:i64,b:i64)->i64 {return a;}"#,
        "base.o",
    );
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&control, &["push"])
    );
}

#[test]
fn immediate_branches_use_the_comparison_flags() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn range(a:i64,b:i64)->i64 {
            let mut i=a;
            while i<b {i=i+1;}
            if i==a {return a;}
            return i;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) {return range(-8,15)!=15 || range(9,1)!=9;}",
    );
    let control = session.object(
        r#"pub extern "C" fn range(a:i64,b:i64)->i64 {return a;}"#,
        "base.o",
    );
    let flags = &["setl", "sete"];
    assert_eq!(count_ops(&object, flags), count_ops(&control, flags));
}

#[test]
fn signed_products_use_a_small_right_operand_directly() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn product(a:i64,b:i64)->i64 {
            return a*17*b*2147483647;
        }
    "#;
    let object = run(
        &session,
        source,
        "int main(void) {return product(-1,3)!=-INT64_C(109521665997);}",
    );
    let control = session.object(
        r#"pub extern "C" fn product(a:i64,b:i64)->i64 {return a;}"#,
        "base.o",
    );
    assert_eq!(
        count_ops(&object, &["push"]),
        count_ops(&control, &["push"])
    );
}
