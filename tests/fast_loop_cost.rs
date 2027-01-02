#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/direct_elf.rs"]
mod direct_elf;
use direct_elf::compare;

#[test]
fn lean_checks_the_mask_identities_and_detects_a_changed_low_bit() {
    use std::{fs, process::Command};
    let path = "proof/Mask.lean";
    let source = fs::read_to_string(path).unwrap();
    let replay = |file: &std::path::Path| Command::new("lean").arg(file).output().unwrap();
    let valid = replay(path.as_ref());
    assert!(valid.status.success(), "{valid:?}");
    let changed = source.replace("x &&& 0xff :=", "x &&& 0xfe :=");
    assert_ne!(changed, source);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Changed.lean");
    fs::write(&file, changed).unwrap();
    let invalid = replay(&file);
    assert!(!invalid.status.success(), "{invalid:?}");
}

#[test]
fn a_low_word_mask_needs_only_one_instruction_and_evaluates_the_input_once() {
    let size = |suffix: &str| {
        compare(
            &format!("fn main()->i64 {{let a=io::read(){suffix};return a+io::read();}}"),
            &[255, 5],
        )
    };
    let base = size("");
    for (mask, cost) in [(255, 3), (65535, 3), (4294967295u64, 2), (4294967280, 5)] {
        assert!(size(&format!(" & {mask}")) <= base + cost, "{mask}");
        compare(
            &format!("fn main()->i64{{return io::read() & {mask};}}"),
            &[],
        );
    }
    for mask in ["-1", "4294967296", "9223372036854775807"] {
        compare(
            &format!("fn main()->i64{{return io::read() & {mask};}}"),
            &[],
        );
    }
}

#[test]
fn a_masked_value_already_in_range_needs_no_narrowing_trap() {
    for (ty, mask) in [
        ("u8", 255),
        ("i8", 127),
        ("u16", 65535),
        ("u32", 4294967295u64),
    ] {
        let size = |term: &str| {
            compare(
                &format!(
                    "fn main()->i64 {{
                    let mut i=0; let mut total=0;
                    while i<3 {{
                        let b=io::read() & {mask};
                        total=total+{term};
                        i=i+1;
                    }}
                    return total;
                }}"
                ),
                &[255, 1],
            )
        };
        assert_eq!(size(&format!("i64({ty}(b))")), size("b"), "{ty}");
    }
}

#[test]
fn masking_preserves_inner_traps_and_does_not_protect_an_unrelated_value() {
    for body in [
        "return i64(u8((9223372036854775807+io::read()) & 255));",
        "return i64(u8(255 & (9223372036854775807+io::read())));",
        "return i64(u8(io::read() & -1));",
        "return i64(i8(io::read() & 255));",
        "return i64(u8(511 & (io::read()+256)));",
        "let mut a=io::read() & 255; a=256; return i64(u8(a));",
        "let mut a=io::read() & 255; let mut i=0;
         while i<2 {io::println(i64(u8(a))); while a<256 {a=257;} i=i+1;} return 0;",
        "let a=io::read() & 255; return i64(u8(a+1));",
        "let x=io::read(); if x<0 {let y=x & 255;io::println(y);} return i64(u64(x));",
    ] {
        for input in [&[][..], &[255]] {
            compare(&format!("fn main()->i64{{{body}}}"), input);
        }
    }
}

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
fn a_short_circuit_keeps_the_guarded_element_until_the_pop_executes() {
    for decision in [
        "let ok = i < 3 || vec::pop(v) == 42; assert ok;",
        "let done = i >= 3 && vec::pop(v) == 42; assert done == (i == 3);",
    ] {
        compare(
            &format!(
                "fn drain(v:&mut Vec<i64>)->i64 {{
                    let mut i=0;
                    while vec::len(v)>0 {{
                        i=i+1;
                        assert i<=3;
                        {decision}
                    }}
                    assert i==3;
                    return i;
                }}
                fn main()->i64 {{
                    let mut v=vec::new();
                    vec::push(&mut v,42);
                    return drain(&mut v);
                }}"
            ),
            &[],
        );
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

#[test]
fn append_loops_can_reuse_length_even_across_multiple_mapping_growths() {
    let bytes = |length: &str| {
        compare(
            &format!(
                "fn fill(v:&mut Vec<i64>, x:i64)->i64 {{
                while {length}<4097 {{vec::push(v,x);}}
                return vec::len(v);
            }}
            fn main()->i64 {{
                let mut a=vec::new();
                let count=fill(&mut a,13);
                assert count==vec::len(&a);
                if count>0 {{return vec::get(&a,4096);}}
                return count;
            }}"
            ),
            &[],
        )
    };
    let literal = bytes("4097");
    let current = bytes("vec::len(v)");
    assert!(
        current <= literal,
        "using the current length cost {current} bytes vs {literal}"
    );
}

#[test]
fn growth_reload_keeps_old_values_recursion_and_scalar_temporaries_distinct() {
    compare(
        "fn fill(v:&mut Vec<i64>, n:i64)
            ensures vec::len(v)==old(vec::len(v))+n;
        {
            let mut i=0;
            while i<n {
                vec::push(v, (i*17+n)%65521);
                i=i+1;
            }
            return;
        }
        fn visit(v:&mut Vec<i64>,depth:i64)->i64 {
            let a=depth+1; let b=depth+2; let c=depth+3; let d=depth+4;
            if depth==0 {fill(v,0);return vec::len(v);}
            fill(v,510);
            let n=visit(v,depth-1);
            assert a+b+c+d==depth*4+10;
            return n;
        }
        fn main()->i64 {
            let mut a=vec::new(); let n=visit(&mut a,9);
            let mut b=a;
            assert n==4590;
            let mut i=0;
            while vec::len(&b)>0 {
                assert vec::pop(&mut b)==(509-i%510)*17+510;
                i=i+1;
            }
            return i;
        }",
        &[],
    );
    compare(
        "fn main()->i64 {
            let mut v=vec::new(); let mut i=0;
            while i<511 {vec::push(&mut v,9223372036854775298+i);i=i+1;}
            return vec::len(&v);
        }",
        &[],
    );
}

#[test]
fn calls_and_slice_updates_in_a_vector_loop_keep_the_original_order() {
    compare(
        "struct Data { slot:[i64;2] }
        fn tick(s:&mut [i64])->i64 {
            s[0]=s[0]+1;
            io::write(s[0]);
            return s[0];
        }
        fn fill(v:&mut Vec<i64>,s:&mut [i64]){
            let mut i=0;
            while i<4 {
                vec::push(v,tick(s));
                s[1]=vec::len(v);
                i=i+1;
            }
            return;
        }
        fn main()->i64{
            let mut data=Data {slot:[64,0]};
            let mut a=vec::new();
            fill(&mut a,&mut data.slot);
            assert data.slot[0]==68 && data.slot[1]==4;
            return vec::pop(&mut a);
        }",
        &[],
    );
    compare(
        "fn main()->i64 {
            let mut v=vec::new();
            while vec::len(&v)<3 invariant vec::len(&v)<2; {
                vec::push(&mut v,io::read());
            }
            return vec::len(&v);
        }",
        &[1, 2, 3],
    );
}

#[test]
fn immediate_products_use_the_local_directly_without_a_temporary_copy() {
    let size = |term: &str| {
        compare(
            &format!("fn main()->i64{{let x=io::read();return {term};}}"),
            &[3],
        )
    };
    let base = size("x");
    for (term, max) in [("x*7", 12), ("x*2147483647", 15)] {
        let growth = size(term) - base;
        assert!(growth <= max, "{term} added {growth} bytes");
    }
    for multiplier in [1, 128, 32768, i32::MAX] {
        for tail in [
            "",
            "let b=2;",
            "let b=2;let c=3;",
            "let b=2;let c=3;let d=4;",
        ] {
            compare(
                &format!(
                    "fn main()->i64{{let x=9223372036854775807;
                    {tail} return x*{multiplier};}}"
                ),
                &[],
            );
        }
    }
}

#[test]
fn two_operand_arithmetic_can_consume_an_existing_local_or_parameter_in_place() {
    let size = |term: &str| {
        compare(
            &format!(
                "fn diff(a:i64,b:i64)->i64 {{return {term};}}
                  fn main()->i64{{return diff(9223372036854775807, io::read());}}"
            ),
            &[1],
        )
    };
    let base = size("a");
    for term in ["a+b", "a-b"] {
        let growth = size(term) - base;
        assert!(growth <= 15, "{term} added {growth} bytes");
    }
    compare(
        "fn left()->i64 {io::write(65);return io::read();}
         fn main()->i64 {let right=io::read();return left()-right;}",
        &[9, 4],
    );
}

#[test]
fn descending_induction_uses_the_entry_ceiling_and_strict_lower_bound() {
    let bytes = |term: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
                let x=io::read(); let mut s=0; let mut j=101;
                while j>0 {{s=s-({term}); j=j-3;}}
                return s;
            }}"
            ),
            &[42],
        )
    };
    let extra = bytes("j*11+x") - bytes("j");
    assert!(
        extra <= 6,
        "bounded descending multiply and add added {extra} bytes"
    );
    for updates in ["j=j-2;", "j=j-1;j=j-1;"] {
        compare(
            &format!(
                "fn main()->i64 {{
                let mut j=-9223372036854775807;
                while j > -9223372036854775808 {{ {updates} }}
                return j;
            }}"
            ),
            &[],
        );
    }
}

#[test]
fn signed_unit_steps_fit_three_bytes_and_still_detect_both_signed_extremes() {
    for (test, op, start) in [("i<0", "+", i64::MAX), ("i>0", "-", i64::MIN)] {
        let size = |step: &str| {
            compare(
                &format!("fn main()->i64{{let mut i=io::read();while {test}{{{step}}}return i;}}"),
                &[0],
            )
        };
        let growth = size(&format!("i=i{op}1;")) - size("");
        assert!(growth <= 3, "signed unit step added {growth} bytes");
        compare(
            &format!("fn main()->i64{{let mut i={start};i=i{op}1;return i;}}"),
            &[],
        );
    }
    for stmt in [
        "let mut i=u64(0);i=i-u64(1);",
        "let mut i=u64(18446744073709551615);i=i+u64(1);",
    ] {
        compare(&format!("fn main(){{{stmt}return;}}"), &[]);
    }
}

#[test]
fn safe_scaled_additions_fit_an_address_operation_and_preserve_operand_order() {
    let size = |term: &str| {
        compare(
            &format!(
                "fn main()->i64 {{
            let x=io::read(); let mut s=0; let mut i=1;
            while i<51 {{s=s+({term}); i=i+1;}}
            return s;
        }}"
            ),
            &[255],
        )
    };
    let base = size("i");
    for term in ["i*2+x", "x+i*4", "8*i+x", "x+2*i"] {
        let growth = size(term) - base;
        assert!(growth <= 1, "{term} added {growth} bytes");
    }
}

#[test]
fn scaled_operands_cover_all_saved_register_pairs_and_do_not_cancel_a_trap() {
    let mut source = String::from(
        "fn main(){
        let a=io::read();let b=io::read();let c=io::read();let mut d=0;
        while d<2 {",
    );
    for base in ["a", "b", "c", "d"] {
        for index in ["a", "b", "c", "d"] {
            for scale in 0..=10 {
                source.push_str(&format!("io::println({base}+{index}*{scale});"));
            }
        }
    }
    source.push_str("d=d+1;}return;}");
    compare(&source, &[13, 255]);
    for (start, bytes) in [
        (1152921504606846976i64, &[][..]),
        (1152921504606846975, &[8]),
    ] {
        compare(
            &format!(
                "fn main()->i64 {{
                let x=io::read();let i={start};
                while i<{} {{return i*8+x;}}
                return 0;
            }}",
                start + 1
            ),
            bytes,
        );
    }
}

#[test]
fn a_guarded_pop_writes_the_length_before_early_return_and_postconditions() {
    compare(
        "fn take(v:&mut Vec<i64>)->i64
            ensures vec::len(v)==0 || vec::len(v)+1==old(vec::len(v));
        {
            while vec::len(v)>0 {return vec::pop(v);}
            return -1;
        }
        fn main()->i64{
            let mut a=vec::new(); vec::push(&mut a,40); vec::push(&mut a,3);
            let first=take(&mut a);
            assert vec::len(&a)==1;
            return first+take(&mut a)+take(&mut a);
        }",
        &[],
    );
}
