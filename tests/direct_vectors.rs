#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

fn compare(source: &str, input: &[u8]) -> usize {
    let program =
        vela::compile(source).unwrap_or_else(|err| panic!("{}", err.render("test", source)));
    let bytes = program.emit_elf().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("program");
    let stdin = dir.path().join("input");
    fs::write(&stdin, input).unwrap();
    static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let output = {
        let _guard = SPAWN.lock().unwrap();
        fs::write(&path, &bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Command::new(path)
            .stdin(fs::File::open(stdin).unwrap())
            .output()
            .unwrap()
    };
    let mut expected = Vec::new();
    let result = program.run(&mut &input[..], &mut expected);
    assert_eq!(output.stdout, expected, "{source}");
    let error = match result {
        Ok(()) => {
            assert!(output.status.success(), "{output:?}");
            String::new()
        }
        Err(e) => {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            format!("error at byte {}: {}\n", e.offset.unwrap(), e.message)
        }
    };
    assert_eq!(output.stderr, error.as_bytes(), "{source}");
    bytes.len()
}

#[test]
fn comparing_a_local_to_a_small_bound_costs_no_more_than_a_boolean_test() {
    let size = |cond: &str, x: u8| {
        compare(
            &format!(
                "fn main()->i64 {{
            let i=io::read();
            while {cond} {{return 11;}}
            return 22;
        }}"
            ),
            &[x],
        )
    };
    let limit = size("true", 0);
    for n in [1, 127, 128, 1_000_000, 2_147_483_647] {
        for x in [0, 1, 127, 128, 255] {
            let bytes = size(&format!("i < {n}"), x);
            assert!(
                bytes <= limit,
                "bound {n} used {bytes} bytes, budget {limit}"
            );
        }
    }
    for bound in [2_147_483_648, 4_294_967_295, u64::MAX] {
        compare(
            &format!(
                "fn main()->i64 {{
                let x=u64(1)<<63;
                if x < u64({bound}) {{return 1;}}
                return 0;
            }}"
            ),
            &[],
        );
    }
}

#[test]
fn local_accumulation_retains_overflow_positions_and_right_operand_effects() {
    let size = |update: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
            let mut count=io::read();
            {update}
            return count;
        }}"
            ),
            &[3],
        )
    };
    for update in ["count=count+1;", "count=count-1;"] {
        let growth = size(update) - size("");
        assert!(growth <= 15, "checked counter update added {growth} bytes");
    }
    let program = "fn next(x:i64)->i64 {io::write(x);return io::read();}
        fn main()->i64{
            let mut s=9223372036854775805;
            s=s-next(65);
            s=s+next(66);
            return s;
        }";
    compare(program, &[3, 5]);
    compare(program, &[3, 6]);
    compare(
        "fn main(){
        let mut n=u64(1);
        n=n+u64(18446744073709551615);
        return;
    }",
        &[],
    );
}

#[test]
fn compact_loops_check_invariants_then_conditions_before_every_iteration() {
    let source = "fn step()->bool {io::write(65);return io::read()!=0;}
        fn main()->i64 {
            let mut i=0;
            while step() invariant i<2; {io::write(66);i=i+1;}
            return i;
        }";
    for input in [&[0][..], &[1, 0], &[1, 1, 0]] {
        compare(source, input);
    }
    let base = compare("fn main(){return;}", &[]);
    let empty = compare("fn main(){while false {} return;}", &[]);
    assert!(
        empty - base <= 15,
        "empty loop added {} bytes",
        empty - base
    );
    for count in [2, 4, 6, 8, 10, 16] {
        let statements = "sum=sum+1;".repeat(count);
        let loop_body = format!(
            "fn main()->i64 {{
            let mut n=io::read(); let mut sum=0;
            while n>0 {{
                if n==3 {{return sum;}}
                {statements}
                n=n-1;
            }}
            return sum;
        }}"
        );
        compare(&loop_body, &[2]);
        compare(&loop_body, &[4]);
    }
}

#[test]
fn indirect_vector_access_survives_growth_reborrowing_and_moves() {
    let size = |expr: &str| {
        compare(
            &format!(
                "fn length(v:&Vec<i64>)->i64 {{return {expr};}}
         fn main()->i64{{let a=vec::new();return length(&a);}}"
            ),
            &[],
        )
    };
    let growth = size("vec::len(v)") - size("0");
    assert!(
        growth <= 10,
        "reading a borrowed length added {growth} bytes"
    );

    compare(
        "fn append(v:&mut Vec<i64>, x:i64)
        ensures vec::len(v)==old(vec::len(v))+1;
        {vec::push(v,x);return;}
        fn remove(v:&mut Vec<i64>)->i64
            requires vec::len(v)>0;
            ensures result==old(vec::get(&v,vec::len(&v)-1));
            ensures vec::len(v)==old(vec::len(v))-1;
        {return vec::pop(v);}
        fn read(v:&Vec<i64>,i:i64)->i64{return vec::get(v,i);}
        fn main()->i64 {
            let mut a=vec::new(); let mut i=0;
            while i<8192 {
                if i==0 || i==510 || i==1022 || i==2046 || i==4094 || i==8190 {
                    append(&mut a,i);
                } else {vec::push(&mut a,i);}
                assert vec::len(&a)==i+1 && read(&a,i)==i;
                i=i+1;
            }
            let mut b=a;
            while i>0 {
                i=i-1;
                if i%2==0 {assert vec::pop(&mut b)==i;}
                else {assert remove(&mut b)==i;}
                assert vec::len(&b)==i;
            }
            return 42;
        }",
        &[],
    );
    compare(
        "fn take(v:&mut Vec<i64>)->i64{return vec::pop(v);}
        fn forward(v:&mut Vec<i64>)->i64{return take(v);}
        fn main()->i64 {
            let mut v=vec::new();
            io::println(vec::len(&v));
            return forward(&mut v);
        }",
        &[],
    );
    compare(
        "fn fill(v:&mut Vec<i64>, a:&mut Vec<i64>) {
            vec::push(v,vec::pop(a)+1);
            return;
        }
        fn main()->i64 {
            let mut v=vec::new(); let mut a=vec::new();
            vec::push(&mut a,9223372036854775807);
            fill(&mut v,&mut a);
            return vec::len(&v);
        }",
        &[],
    );
}

#[test]
fn borrowed_push_and_pop_keep_growing_and_empty_paths_compact() {
    let size = |body: &str| {
        compare(
            &format!(
                "fn drain(v:&mut Vec<i64>)->i64 {{
            {body}
            return vec::len(v);
        }}
        fn main()->i64 {{let mut v=vec::new();return drain(&mut v);}}"
            ),
            &[42],
        )
    };
    let extra = size("vec::push(v,io::read());let n=vec::pop(v);") - size("");
    assert!(extra <= 123, "push and pop added {extra} bytes");
}
