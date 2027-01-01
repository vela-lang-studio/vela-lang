#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use vela::compile;

static START: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn compare(source: &str, input: &[u8]) -> usize {
    let program = compile(source).unwrap_or_else(|e| panic!("{}", e.render("input", source)));
    let mut expected = Vec::new();
    let status = program.run(&mut &input[..], &mut expected);
    let bytes = program.emit_elf().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("test");
    let stdin = dir.path().join("input");
    fs::write(&stdin, input).unwrap();
    let output = {
        let _lock = START.lock().unwrap();
        fs::write(&executable, &bytes).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        Command::new(executable)
            .stdin(fs::File::open(stdin).unwrap())
            .output()
            .unwrap()
    };
    assert_eq!(output.stdout, expected, "{source}");
    match status {
        Ok(()) => {
            assert!(output.status.success(), "{source}\n{output:?}");
            assert!(output.stderr.is_empty(), "{output:?}");
        }
        Err(d) => {
            assert_eq!(output.status.code(), Some(1), "{source}\n{output:?}");
            let reason = format!("error at byte {}: {}\n", d.offset.unwrap(), d.message);
            assert_eq!(String::from_utf8_lossy(&output.stderr), reason, "{source}");
        }
    }
    bytes.len()
}

#[test]
fn a_checked_addition_to_a_leaf_operand_has_a_small_code_footprint() {
    let size = |expr: &str| {
        compare(
            &format!(
                "fn add(a:i64,b:i64)->i64 {{return {expr};}}
         fn main()->i64{{return add(9223372036854775806,io::read());}}"
            ),
            &[2],
        )
    };
    let base = size("a");
    for expr in ["a + 1", "a + b", "a + 2147483647"] {
        let added = size(expr) - base;
        assert!(added <= 19, "{expr} added {added} bytes to the ELF");
    }
}

#[test]
fn compact_scalar_updates_survive_calls_recursion_and_early_returns() {
    let size = |update: &str| {
        compare(
            &format!(
                "fn accumulate(n:i64)->i64 ensures result >= 0; {{
             let mut a=1; let b=2; let c=3; let mut d=4;
             if n < 1 {{return d;}}
             {update}
             d=accumulate(n-1)+d;
             if n == 1 {{return a + b + d;}}
             return a + b + c + d;
         }}
         fn main()->i64{{return accumulate(io::read());}}"
            ),
            &[8],
        )
    };
    let growth = size("a=a+b;") - size("");
    assert!(growth <= 24, "local update added {growth} bytes");
    compare(
        "fn main()->i64 {
            let mut v=vec::new(); let x=io::read(); let y=io::read();
            let z=io::read(); let enabled=io::read()!=0;
            vec::push(&mut v, x*y+z);
            io::println(vec::get(&v,0));
            if enabled {return vec::pop(&mut v) + x + y + z;}
            return 0;
        }",
        &[100, 2, 3, 1],
    );
}

#[test]
fn branch_comparisons_use_the_operand_flags_and_preserve_read_order() {
    let size = |test: &str| {
        compare(
            &format!(
                "fn choose(x:i64,y:i64,flag:bool)->i64 {{
             if {test} {{return x;}} return y;
         }}
         fn main()->i64{{return choose(io::read(),io::read(),true);}}"
            ),
            &[3, 7],
        )
    };
    let flag = size("flag");
    for op in ["==", "!=", "<", "<=", ">", ">="] {
        assert!(size(&format!("x {op} 0")) <= flag);
        let added = size(&format!("x {op} y")) - flag;
        assert!(added <= 5, "comparison {op} added {added} bytes");
        compare(
            &format!(
                "fn main()->i64 {{
            if io::read() {op} io::read() {{return 1;}} return 2;
        }}"
            ),
            &[2, 1],
        );
        compare(
            &format!(
                "fn main()->i64 {{
            if u64(1)<<63 {op} u64(io::read()) {{return 1;}} return 2;
        }}"
            ),
            &[2],
        );
    }
}

#[test]
fn division_selects_a_width_from_both_operands_without_losing_traps() {
    let mut source = String::from(
        "fn signed(x:i64, y:i64) {io::println(x/y); io::println(x%y); return;}
         fn unsigned(x:u64, y:u64, q:u64, r:u64) {assert x/y==q; assert x%y==r; return;}
         fn main(){",
    );
    for a in [
        i64::MIN,
        -4294967296,
        -3,
        0,
        1,
        2147483648,
        4294967295,
        4294967296,
        i64::MAX,
    ] {
        for b in [-4294967296i64, -2, 1, 7, 2147483648, 4294967295, 4294967296] {
            source.push_str(&format!("signed({a},{b});"));
            let (x, y) = (a as u64, b as u64);
            source.push_str(&format!(
                "unsigned(u64({x}),u64({y}),u64({}),u64({}));",
                x / y,
                x % y
            ));
        }
    }
    source.push_str("return;}");
    compare(&source, b"");
    for op in ["/", "%"] {
        let src = format!(
            "fn main()->i64 {{
            let x=io::read(); let y=io::read();
            return (-9223372036854775808 + x) {op} (y-1);
        }}"
        );
        for input in [[0, 0], [1, 0], [1, 1], [0, 2]] {
            compare(&src, &input);
        }
    }
}

#[test]
fn positive_literal_divisors_are_compact_and_round_towards_zero() {
    let mut source = String::from("fn check(x:i64){");
    let mut inputs = vec![i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX];
    for d in [
        1,
        2,
        3,
        4,
        5,
        7,
        10,
        31,
        32,
        33,
        2047,
        4097,
        32749,
        2147483647,
        2147483648,
        4294967295,
        4294967297,
        1 << 61,
        (1 << 62) + 1,
        i64::MAX,
    ] {
        source.push_str(&format!("io::println(x/{d});io::println(x%{d});"));
        let multiple = i64::MAX / d * d;
        for value in [d - 1, d, multiple - 1, multiple] {
            inputs.extend([value, -value]);
        }
    }
    source.push_str("return;} fn main(){");
    for x in inputs {
        source.push_str(&format!("check({x});"));
    }
    source.push_str("return;}");
    compare(&source, b"");
    let bytes = |expr: &str| {
        compare(
            &format!("fn main()->i64{{let x=io::read();return {expr};}}"),
            &[246],
        )
    };
    let base = bytes("x");
    for expr in ["x/3", "x%11", "x%4294967297", "x/9223372036854775807"] {
        let growth = bytes(expr) - base;
        assert!(growth <= 56, "{expr} added {growth} bytes");
    }
}

#[test]
fn reading_a_local_vectors_length_is_compact_even_after_growth_and_move() {
    let size = |expr: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
            let mut xs=vec::new(); assert vec::len(&xs)==0;
            let mut i=0;
            while i<1600 {{vec::push(&mut xs,i); i=i+1;}}
            let ys=xs;
            return {expr};
        }}"
            ),
            b"",
        )
    };
    assert!(size("vec::len(&ys)") <= size("1600") + 8);
}

#[test]
fn mutating_two_vectors_in_a_call_preserves_both_lengths_and_the_result() {
    compare(
        "fn modify(x:&mut Vec<i64>, y:&mut Vec<i64>)->i64 {
             vec::push(x,10); vec::push(y,20); vec::push(y,22); return 42;
         }
         fn main()->i64 {
             let mut a=vec::new(); let mut b=vec::new();
             assert modify(&mut a,&mut b)==42;
             assert vec::len(&a)==1 && vec::len(&b)==2;
             a=b;
             b=vec::new();
             assert vec::len(&a)==2 && vec::len(&b)==0;
             return vec::pop(&mut a) + vec::pop(&mut a);
         }",
        b"",
    );
}

#[test]
fn vector_append_and_pop_preserve_effects_and_bounds_across_growth() {
    let source = "fn number(k:i64)->i64 {return k * 3 + io::read();}
        fn indirect(v:&mut Vec<i64>)->i64 {return vec::pop(v);}
        fn main()->i64 {
            let mut v=vec::new(); let mut i=0;
            while i<2050 {vec::push(&mut v,number(i)); i=i+1;}
            let mut total=indirect(&mut v);
            while vec::len(&v)>0 {total=total+vec::pop(&mut v);}
            io::println(total);
            return vec::pop(&mut v);
        }";
    compare(
        source,
        &(0..2050).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
    );
    compare(
        "fn main(){
        let mut x=vec::new();
        vec::push(&mut x,io::read()+9223372036854775807);
        return;
    }",
        &[1],
    );
}

#[test]
fn cached_arithmetic_relocates_branches_and_traps_after_a_dependency_edit() {
    use vela::project::{LockMode, resolve};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, deps) in [("app", "lib={path='../lib'}"), ("lib", "")] {
        fs::create_dir_all(root.join(name).join("src")).unwrap();
        fs::write(
            root.join(name).join("Vela.toml"),
            format!("[package]\nname='{name}'\nversion='1.0.0'\n[dependencies]\n{deps}"),
        )
        .unwrap();
    }
    let source = "fn main()->i64 {
        let mut xs=vec::new();
        let d=lib::divisor();
        vec::push(&mut xs,100%11);
        let x=vec::pop(&mut xs);
        if d<0 { return vec::pop(&mut xs); }
        return x+42/d;
    }";
    fs::write(root.join("app/src/main.vela"), source).unwrap();
    let exe = root.join("app/.vela/app");
    let _lock = START.lock().unwrap();
    for (index, body) in ["2", "0+0", "-1", "4294967296"].iter().enumerate() {
        let dep = format!("pub fn divisor()->i64 {{return {body};}}");
        fs::write(root.join("lib/src/lib.vela"), &dep).unwrap();
        let build = Command::new(env!("CARGO_BIN_EXE_vela"))
            .current_dir(root)
            .env("VELA_CACHE_DIR", root.join("cache"))
            .args(["build", "app"])
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        let counts = if index == 0 {
            "compiled=2 reused=0"
        } else {
            "compiled=1 reused=1"
        };
        assert!(
            String::from_utf8_lossy(&build.stderr).contains(counts),
            "{build:?}"
        );
        let project = resolve(&root.join("app/Vela.toml"), LockMode::Locked).unwrap();
        let clean = project.compile().unwrap().emit_elf().unwrap();
        assert_eq!(fs::read(&exe).unwrap(), clean);
        let out = Command::new(&exe).output().unwrap();
        if index == 0 || index == 3 {
            assert!(out.status.success(), "{out:?}");
            assert_eq!(
                out.stdout,
                if index == 0 {
                    b"22\n".as_slice()
                } else {
                    b"1\n"
                }
            );
        } else {
            let (token, message) = if index == 1 {
                ("/", "division by zero")
            } else {
                ("vec::pop", "cannot pop an empty vector")
            };
            let offset = dep.len() + 1 + source.rfind(token).unwrap();
            assert_eq!(out.status.code(), Some(1));
            assert_eq!(
                out.stderr,
                format!("error at byte {offset}: {message}\n").as_bytes()
            );
        }
    }
}

#[test]
fn a_scalar_next_to_a_call_needs_no_extra_stack_pair() {
    let size = |expr: &str| {
        compare(
            &format!("fn main()->i64{{let n=io::read();return {expr};}}"),
            &[43, 1],
        )
    };
    assert!(size("n - io::read()") <= size("io::read() - n") + 3);
    compare(
        "fn read(x:i64)->i64{io::write(x); return io::read();}
        fn main()->i64 {return read(65) - read(66);}",
        &[43, 1],
    );
    compare(
        "fn main()->i64 {
        let n=io::read(); return (n + 9223372036854775807) - (1 / 0);
    }",
        &[1],
    );
}

#[test]
fn checked_small_constants_stay_compact_without_sign_extending_large_values() {
    let size = |expr: &str| {
        compare(
            &format!("fn main()->i64{{let x=io::read(); return {expr};}}"),
            &[120],
        )
    };
    let base = size("x");
    for expr in ["x+1", "x-127", "x*-128"] {
        assert!(size(expr) <= base + 15, "{expr}");
    }
    for expr in [
        "x+2147483648",
        "x-4294967295",
        "x*4294967296",
        "x+-2147483648",
        "x * -2147483649",
    ] {
        size(expr);
    }
    compare(
        "fn main(){
        assert u64(1) + u64(18446744073709551615) == u64(0);
        return;
    }",
        b"",
    );
}

#[test]
fn local_and_argument_addresses_cross_signed_byte_displacements() {
    let mut params = Vec::new();
    let mut arguments = Vec::new();
    let mut locals = String::new();
    let mut terms = Vec::new();
    for i in 0..25 {
        params.push(format!("x{i}:i64"));
        arguments.push(format!("{}", i + 1));
        locals.push_str(&format!("let y{i}=x{i}*{};", i + 3));
        terms.push(format!("y{i}"));
    }
    let source = format!(
        "fn join({})->i64 {{ {locals} return {}; }}
         fn main()->i64{{ return join({}); }}",
        params.join(","),
        terms.join("+"),
        arguments.join(",")
    );
    compare(&source, b"");
}

#[test]
fn entry_values_and_caller_slots_survive_recursive_record_returns() {
    compare(
        "struct Pair { a:i64, b:u64 }
        fn dive(x:i64)->Pair
            requires x >= 0;
            ensures result.a == old(x);
            ensures result.b == old(u64(x)) + u64(42);
        {
            let a = x+1;
            let b = x*2;
            let active = x!=0;
            let c = u64(x);
            if !active { return Pair { a:0, b:u64(42) }; }
            assert dive(x-1).a == x-1;
            assert a==x+1 && b==x*2 && active==true && c==u64(x);
            return Pair { b:c+u64(42), a:b-x };
        }
        fn preserve(t:i64)->i64
            ensures result == old(t);
            ensures old(t*2) == result*2;
            ensures old(t>0) == (result>0);
            ensures old(t/5) == result/5;
        { return dive(t).a; }
        fn main()->i64 {
            let a=1; let b=2; let c=3; let d=4;
            return a+preserve(32)+b+c+d;
        }",
        &[],
    );
}
