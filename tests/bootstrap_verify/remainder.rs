use super::{refused, run, total, verifier};
use std::{fs, process::Command};

#[test]
fn self_hosted_remainder_proves_every_batch_obligation() {
    let work = verifier("verify");
    let dir = work.path();
    let out = total(
        dir,
        include_str!("../../proof/examples/batch_remainder.xeno"),
    );
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"checked 24 scalar obligations (total correctness)\n"
    );
    let script = run(Command::new(dir.join("verify"))
        .arg("--total")
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    let script = String::from_utf8(script.stdout).unwrap();
    assert_eq!(script.matches("(assert ").count(), 24);
    assert_eq!(script.matches("division by zero").count(), 6);
    assert_eq!(script.matches("integer overflow").count(), 7);
}

#[test]
fn a_stable_short_circuit_operand_preserves_the_remainder_proof() {
    let work = verifier("verify");
    for condition in [
        "left % size == n % size && size > 0",
        "size == 0 || n % size == left % size",
    ] {
        let source = include_str!("../../proof/examples/batch_remainder.xeno")
            .replace("left % size == n % size", condition);
        let seed = xeno::compile(&source).unwrap().verify_total().unwrap();
        assert_eq!(seed.obligations, 24);
        let out = total(work.path(), &source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    }
}

#[test]
fn stopping_before_an_equal_batch_refutes_the_strict_bound() {
    let work = verifier("verify");
    let source = include_str!("../../proof/examples/batch_remainder.xeno")
        .replace("left >= size", "left > size");
    let reason = "postcondition obligation counterexample";
    refused(total(work.path(), &source), reason);
    let error = xeno::compile(&source).unwrap().verify_total().unwrap_err();
    assert!(error.message.contains(reason), "{error:?}");
}

#[test]
fn equal_assignments_preserve_the_same_remainder() {
    let work = verifier("verify");
    for (guard, body, queries) in [
        ("count>0", "a=x; b=x;", 17),
        ("count>0", "if x>y { a=x; b=x; } else { a=y; b=y; }", 17),
        ("count>0 && a>=y", "a=a-y; b=a;", 18),
    ] {
        let source = format!(
            r#"pub extern "C" fn reset(x:i64, y:i64) requires x>=0; requires y>0; {{
            let mut a=x;
            let mut b=x;
            let mut count=1;
            while {guard}
                invariant count>=0;
                invariant a%y==b%y;
                decreases count;
            {{
                {body}
                count=count-1;
            }}
            return;
        }}"#
        );
        let seed = xeno::compile(&source).unwrap().verify_total().unwrap();
        assert_eq!(seed.obligations, queries);
        let hosted = total(work.path(), &source);
        assert!(
            hosted.status.success() && hosted.stderr.is_empty(),
            "{hosted:?}"
        );
    }
}

#[test]
fn restoring_the_dividend_does_not_take_a_remainder_step() {
    let work = verifier("verify");
    let source = r#"pub extern "C" fn reset(x:i64, y:i64) requires x>=0; requires y>0; {
        let mut a=x;
        let mut count=1;
        while count>0 && a>=y
            invariant count>=0;
            invariant a>=0;
            invariant a%y==x%y;
            decreases count;
        {
            a=a-y;
            a=x;
            count=count-1;
        }
        assert a%y==x%y;
        return;
    }"#;
    let out = total(work.path(), source);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let seed = xeno::compile(source).unwrap().verify_total().unwrap();
    assert_eq!(seed.obligations, 25);
}

#[test]
fn two_occurrences_of_a_changing_dividend_keep_equivalent_terms() {
    let work = verifier("verify");
    for rhs in ["(a+0)%y", "a%(y+0)"] {
        let source = format!(
            r#"pub extern "C" fn descend(x:i64,y:i64) requires x>=0; requires y>0; {{
            let mut a=x;
            while a>=y
                invariant a>=0;
                invariant a%y=={rhs};
                decreases a;
            {{
                a=a-y;
                assert a%y==(a+0)%y;
            }}
            assert a%y=={rhs};
            return;
        }}"#
        );
        let out = total(work.path(), &source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        xeno::compile(&source).unwrap().verify_total().unwrap();
    }
}

#[test]
fn changing_only_the_sign_of_a_constant_divisor_preserves_the_remainder() {
    let work = verifier("verify");
    let source = r#"pub extern "C" fn check(x:i64) {
        let t0=x%11 == x%(-11);
        let t1=x%13 == x%(-13);
        let t2=x%15 == x%(-15);
        let t3=x%17 == x%(-17);
        let t4=x%19 == x%(-19);
        let t5=x%21 == x%(-21);
        assert t0 && t1 && t2 && t3 && t4 && t5;
        return;
    }"#;
    let hosted = total(work.path(), source);
    assert!(
        hosted.status.success() && hosted.stderr.is_empty(),
        "{hosted:?}"
    );
    xeno::compile(source).unwrap().verify_total().unwrap();
}

#[test]
fn signed_remainders_keep_the_sign_and_the_original_traps() {
    let work = verifier("verify");
    let dir = work.path();
    for bits in [8, 16, 32, 64] {
        let min = -(1_i128 << (bits - 1));
        let max = -1 - min;
        let source = format!(
            "fn main() {{
                let a = i{bits}({max});
                let b = i{bits}({min});
                let one = i{bits}(1);
                let neg = i{bits}(-1);
                assert (a - a) % a == i{bits}(0);
                assert (a - one) % one == i{bits}(0);
                assert (b - neg) % neg == i{bits}(0);
                assert b % one == i{bits}(0);
                assert i{bits}(-7) % i{bits}(3) == neg;
                assert i{bits}(7) % i{bits}(-3) == one;
                return;
            }}"
        );
        let program = xeno::compile(&source).unwrap();
        program.run(&mut &b""[..], &mut Vec::new()).unwrap();
        program.verify_total().unwrap();
        let out = total(dir, &source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    }

    for (body, failure) in [
        ("let d=3; assert (2-d)%d == 2%d;", "assertion"),
        ("let d=-3; assert (-1-d)%d == -1%d;", "assertion"),
        ("let d=3; assert -7%d == -7;", "assertion"),
        ("let d=3; assert 3%d == 3;", "assertion"),
        (
            "let mut d=3; let r=8-d; d=2; assert r%d == 8%d;",
            "assertion",
        ),
        ("let d=0; let r=(7-d)%d;", "division by zero"),
        (
            "let d=1; let r=(-9223372036854775808-d)%d;",
            "integer overflow",
        ),
        ("let r=-9223372036854775808 % -1;", "integer overflow"),
    ] {
        let source = format!("fn main(){{{body}return;}}");
        let program = xeno::compile(&source).unwrap();
        let trap = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
        assert!(trap.message.contains(failure), "{body}: {trap:?}");
        let error = program.verify_total().unwrap_err();
        let message = format!("{failure} obligation counterexample");
        assert!(error.message.contains(&message), "{body}: {error:?}");
        refused(total(dir, &source), &message);
    }
}

#[test]
fn intervening_expressions_never_change_an_existing_remainder() {
    let work = verifier("verify");
    for divisor in ["y", "y+0"] {
        let source = format!(
            r#"pub extern "C" fn same(x:i64,y:i64)
            requires x>=y; requires y>0;
        {{
            let diff=x-y;
            let first=diff%y;
            let other=x-y;
            assert diff%({divisor})==first;
            return;
        }}"#
        );
        let out = total(work.path(), &source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        xeno::compile(&source).unwrap().verify_total().unwrap();
    }
}

#[test]
fn loop_arithmetic_uses_the_same_remainder_for_equal_dividends() {
    let source = r#"pub extern "C" fn same(x:i64,y:i64) requires x>=0; requires y>0; {
        let mut d=x;
        while d>0 invariant d>=0; decreases d; {
            assert d%y==(d+0)%y;
            d=d-1;
        }
        return;
    }"#;
    let work = verifier("verify");
    let out = total(work.path(), source);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    xeno::compile(source).unwrap().verify_total().unwrap();
}

#[test]
fn matching_a_subtraction_never_assumes_the_guard_or_the_final_value() {
    let work = verifier("verify");
    for (x, y, next, extra) in [(-1, -3, 2, ""), (2, 3, -1, ""), (14, 11, 4, "a=a+i8(1);")] {
        let source = format!(
            r#"pub extern "C" fn check(n:i8, y:i8)
            requires n==i8({x}); requires y==i8({y});
        {{
            let mut a=n;
            while a==n
                invariant a==n || a==i8({next});
                invariant n%y==a%y;
                decreases i64(a)+128;
            {{
                a=a-y;
                {extra}
            }}
            return;
        }}"#
        );
        let expected = "loop invariant preservation obligation counterexample";
        let error = xeno::compile(&source).unwrap().verify_total().unwrap_err();
        assert!(error.message.contains(expected), "{source}: {error:?}");
        refused(total(work.path(), &source), expected);
    }
}

#[test]
fn a_back_edge_must_use_both_current_operands_and_check_their_definedness() {
    let work = verifier("verify");
    for (x, y, next_x, next_y, failure) in [
        (8, 3, 5, 3, None),
        (127, 127, 0, 127, None),
        (-128, 1, -127, 1, None),
        (8, 3, 7, 3, Some("loop invariant preservation")),
        (8, 3, 5, 2, Some("loop invariant preservation")),
        (2, 3, -1, 3, Some("loop invariant preservation")),
        (-1, -3, 2, -3, Some("loop invariant preservation")),
        (8, 3, 5, 0, Some("division by zero")),
        (-127, -1, -128, -1, Some("integer overflow")),
    ] {
        let expected = x % y;
        let source = format!(
            "fn main() {{
            let mut x=i8({x}); let mut y=i8({y}); let mut left=1;
            while left>0
                invariant (left==1 && x==i8({x}) && y==i8({y}))
                       || (left==0 && x==i8({next_x}) && y==i8({next_y}));
                invariant x%y==i8({expected});
                decreases left;
            {{
                x=i8({next_x}); y=i8({next_y}); left=0;
            }}
            return;
        }}"
        );
        let seed = xeno::compile(&source).unwrap().verify_total();
        let hosted = total(work.path(), &source);
        if let Some(reason) = failure {
            let message = format!("{reason} obligation counterexample");
            let error = seed.unwrap_err();
            assert!(error.message.contains(&message), "{source}: {error:?}");
            refused(hosted, &message);
        } else {
            seed.unwrap();
            assert!(
                hosted.status.success() && hosted.stderr.is_empty(),
                "{source}: {hosted:?}"
            );
        }
    }
}
