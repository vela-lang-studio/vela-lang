#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use vela::compile;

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
        static START: std::sync::Mutex<()> = std::sync::Mutex::new(());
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
    let growth = size("vec::len(&ys)") - size("1600");
    assert!(
        growth <= 8,
        "reading the length added {growth} bytes over the literal"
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
