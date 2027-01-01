#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/direct_elf.rs"]
mod direct_elf;
use direct_elf::compare;

#[test]
fn strict_loop_bounds_keep_unit_steps_compact_but_do_not_cover_later_writes() {
    let bytes = |step: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
                let mut i=io::read();
                while i<20 {{{step}}}
                return i;
            }}"
            ),
            &[25],
        )
    };
    let extra = bytes("i=i+1;") - bytes("");
    assert!(extra <= 4, "one bounded increment added {extra} bytes");
    for updates in [
        "i=i+2;",
        "i=i+1; i=i+1;",
        "if i>0 {i=9223372036854775807;} i=i+1;",
        "while i<9223372036854775807 {i=i+1;} i=i+1;",
    ] {
        compare(
            &format!(
                "fn main()->i64 {{
                let mut i=9223372036854775806;
                while i<9223372036854775807 {{ {updates} }}
                return i;
            }}"
            ),
            &[],
        );
    }
}

#[test]
fn a_scaled_counter_plus_an_input_byte_uses_only_the_accumulator_check() {
    let size = |value: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
                let x=io::read(); let mut sum=0; let mut i=2;
                while i<53 {{sum=sum+({value}); i=i+3;}}
                return sum;
            }}"
            ),
            &[255],
        )
    };
    let extra = size("i*19+x") - size("i");
    assert!(extra <= 10, "bounded multiply and add added {extra} bytes");
}

#[test]
fn an_input_range_includes_all_bytes_and_eof_and_never_survives_assignment() {
    let input: Vec<u8> = (0..=255).collect();
    compare(
        "fn main(){
            let mut i=0;
            while i<257 {
                let b=io::read();
                io::println(b*11-i);
                io::println(b*(-17)+i);
                io::println(b*36028797018963968);
                i=i+1;
            }
            return;
        }",
        &input,
    );
    for term in [
        "x+9223372036854775553",
        "x*9223372036854775807",
        "-9223372036854775808+x",
        "9223372036854775807-x",
    ] {
        for bytes in [&[][..], &[0], &[254], &[255]] {
            compare(
                &format!(
                    "fn main()->i64{{let x=io::read();let i=0;
                    while i<1 {{return {term};}} return 0;}}"
                ),
                bytes,
            );
        }
    }
    compare(
        "fn main()->i64{
            let mut x=io::read(); let mut i=0;
            while i<3 {
                io::println(x*2);
                if i==0 {x=9223372036854775807;}
                i=i+1;
            }
            return x;
        }",
        &[2],
    );
}

#[test]
fn guards_do_not_escape_loops_or_assume_unchecked_casts_and_back_edges() {
    for body in [
        "let mut i=9223372036854775807; while i<1 {i=i+1;} return i+1;",
        "let mut i=9223372036854775806; while i<9223372036854775807 {
            io::println(i*2); i=i+1;
        } return i;",
        "let mut i=0; while i<2 {
            io::println(i*2);
            if i==0 {i=-9223372036854775808;}
            i=i+1;
        } return i;",
        "let mut i=0; while i<2 {
            io::println(i*2);
            while i==0 {i=-9223372036854775808;}
            i=i+1;
        } return i;",
        "let mut i=0; while i<3 {
            if i>0 && i*9223372036854775807>0 {io::println(i);}
            i=i+1;
        } return i;",
        "let mut n=u64(18446744073709551614);
            while n<u64(18446744073709551615) {n=n+u64(2);} return i64(n);",
        "let mut n=i8(125); while n<i8(127) {n=n+i8(4);} return i64(n);",
        "let x=io::read(); while x<128 {return i64(u8(x));} return x;",
        "let mut i=0; let mut s=9223372036854775806;
            while i<2 {s=s+1; i=i+1;} return s;",
    ] {
        compare(&format!("fn main()->i64{{{body}}}"), &[]);
    }
}

#[test]
fn testing_a_vector_before_one_pop_shares_the_current_length() {
    let bytes = |body: &str| {
        compare(
            &format!(
                "fn drain(v:&mut Vec<i64>)->i64 {{
                let mut sum=0;
                {body}
                return sum;
            }}
            fn main()->i64 {{
                let mut data=vec::new();
                let empty=drain(&mut data);
                vec::push(&mut data,23); vec::push(&mut data,19);
                return empty+drain(&mut data);
            }}"
            ),
            &[],
        )
    };
    let base = bytes("");
    for cond in ["vec::len(v)>0", "vec::len(v)!=0"] {
        let extra = bytes(&format!("while {cond} {{sum=sum+vec::pop(v);}}")) - base;
        assert!(extra <= 62, "a checked drain loop added {extra} bytes");
    }
}

#[test]
fn the_nonempty_guard_does_not_cover_two_pops_a_different_vector_or_a_call() {
    for action in [
        "s=vec::pop(v)+vec::pop(v);",
        "s=vec::pop(other);",
        "s=take(v)+vec::pop(v);",
        "s=vec::pop(v); io::println(s); s=vec::pop(v);",
    ] {
        compare(
            &format!(
                "fn take(v:&mut Vec<i64>)->i64{{return vec::pop(v);}}
                fn drain(v:&mut Vec<i64>,other:&mut Vec<i64>)->i64 {{
                    let mut s=0;
                    while vec::len(v)>0 {{{action}}}
                    return s;
                }}
                fn main()->i64 {{
                    let mut a=vec::new(); let mut b=vec::new();
                    vec::push(&mut a,42);
                    return drain(&mut a,&mut b);
                }}"
            ),
            &[],
        );
    }
    compare(
        "fn main()->i64 {
            let mut v=vec::new();
            vec::push(&mut v,0); vec::push(&mut v,1);
            let mut s=0;
            while vec::len(&v)>0 {
                s=s+vec::len(&v)+vec::pop(&mut v)+vec::len(&v);
            }
            return s;
        }",
        &[],
    );
}
