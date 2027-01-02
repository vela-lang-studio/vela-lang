#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

#[path = "bootstrap_verify/aggregates.rs"]
mod aggregates;
#[path = "bootstrap_verify/buffer.rs"]
mod buffer;
#[path = "bootstrap_verify/certificate.rs"]
mod certificate;
#[path = "bootstrap_verify/ranges.rs"]
mod ranges;
#[path = "bootstrap_verify/remainder.rs"]
mod remainder;
#[path = "bootstrap_verify/sequences.rs"]
mod sequences;
#[path = "bootstrap_verify/witness.rs"]
mod witness;

#[path = "support/child.rs"]
mod child;

fn run(command: &mut Command) -> Output {
    let out = child::output(command);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{command:?}: {out:?}"
    );
    out
}

fn verifier(target: &str) -> TempDir {
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = work.path();
    let compiler = run(&mut Command::new("scripts/bootstrap-native-source.py"));
    fs::write(dir.join("compiler.xeno"), compiler.stdout).unwrap();
    let seed = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(dir)
        .args(["build", "compiler.xeno", "-o", "stage1"])
        .output()
        .unwrap();
    assert!(seed.status.success(), "{seed:?}");
    let source = run(Command::new("scripts/bootstrap-native-source.py").arg(format!("--{target}")));
    fs::write(dir.join("verify.xeno"), source.stdout).unwrap();
    for (compiler, input, output) in [
        ("stage1", "compiler.xeno", "stage2"),
        ("stage2", "verify.xeno", target),
    ] {
        let image = run(Command::new(dir.join(compiler))
            .env("PATH", "/nonexistent")
            .stdin(fs::File::open(dir.join(input)).unwrap()));
        assert!(image.stdout.starts_with(b"\x7fELF"));
        fs::write(dir.join(output), image.stdout).unwrap();
        fs::set_permissions(dir.join(output), fs::Permissions::from_mode(0o700)).unwrap();
    }
    work
}

fn emit(dir: &Path, source: &str) -> String {
    fs::write(dir.join("input.xeno"), source).unwrap();
    let out = run(Command::new(dir.join("verify"))
        .env("PATH", "/nonexistent")
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    String::from_utf8(out.stdout).unwrap()
}

fn replay(dir: &Path, script: &str) -> String {
    fs::write(dir.join("goals.smt2"), script).unwrap();
    let out = run(Command::new("z3")
        .current_dir(dir)
        .args(["-t:5000", "-T:30", "goals.smt2"]));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn self_hosted_verification_is_replayed_by_z3() {
    let work = verifier("verify");
    let dir = work.path();
    buffer::libraries(dir);
    buffer::compare(dir);
    sequences::text(dir);
    sequences::vectors(dir);
    sequences::short_circuit(dir);
    sequences::loop_effects(dir);
    sequences::exclusive(dir);
    sequences::vector_lengths(dir);
    ranges::direct(dir);
    ranges::forwarding(dir);
    ranges::inductive_ranges(dir);
    ranges::all_intervals(dir);
    recursive_termination(dir);
    loop_termination(dir);
    defined_invariants(dir);
    loop_invariants(dir);
    checked_successor(dir);
    counterexample(dir);
    inconclusive_replies(dir);
    contract_safety(dir);
    assignments_and_captures(dir);
    solver_process(dir);
    nonvacuity_and_blame(dir);
    rejection_before_output(dir);
    function_contracts(dir);
    branch_joins(dir);
    bit_operations(dir);
    guarded_expressions(dir);
    division_and_remainder(dir);
    bounds_on_every_width(dir);
    equivalent_addition_and_subtraction_checks(dir);
    checked_casts(dir);
}

fn checked_successor(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let script = emit(dir, source);
    assert!(script.contains("(set-logic QF_BV)"));
    for (token, reason, answer) in [
        ("successor", "inconsistent preconditions", "sat"),
        ("+", "integer overflow", "unsat"),
        ("> x;", "postcondition", "unsat"),
    ] {
        let pos = source.find(token).unwrap();
        assert!(
            script.contains(&format!("; {reason} at byte {pos} expect {answer}\n")),
            "{script}"
        );
    }
    let replies = replay(dir, &script);
    assert_eq!(replies, "sat\nunsat\nunsat\n");
    let out = check(dir, &replies);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"checked 3 scalar obligations\n");
}

fn check(dir: &Path, replies: &str) -> Output {
    fs::write(dir.join("replies"), replies).unwrap();
    Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--check", "replies"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn refused(out: Output, message: &str) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let diagnostic = String::from_utf8_lossy(&out.stdout);
    assert!(
        diagnostic.starts_with("\n#error byte ") && diagnostic.contains(message),
        "{out:?}"
    );
}

fn counterexample(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno")
        .replace("requires x < 9223372036854775807;", "");
    let replies = replay(dir, &emit(dir, &source));
    let pos = source.find('+').unwrap();
    refused(
        check(dir, &replies),
        &format!("byte {pos} integer overflow obligation counterexample"),
    );
}

fn inconclusive_replies(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let mut script = emit(dir, source);
    // Ask Z3 to exhaust a tiny deterministic resource budget on the first check.
    script.insert_str(0, "(set-option :rlimit 1)\n");
    let unknown = replay(dir, &script);
    assert!(unknown.starts_with("unknown\n"), "{unknown}");
    refused(check(dir, &unknown), "solver returned unknown");
    for (replies, reason) in [
        ("sat\ntimeout\n", "solver timeout"),
        ("sat\nunsat\n", "missing solver response"),
        ("sat\nunsat\nunsat\nsat\n", "unexpected solver response"),
        ("sat\nunsatisfied\n", "unexpected solver response"),
    ] {
        refused(check(dir, replies), reason);
    }
}

fn contract_safety(dir: &Path) {
    // Checking a postcondition only on the concrete return value misses its overflow.
    let source = "fn main() -> i64 ensures result + 1 > 0; {return 0;}";
    let replies = replay(dir, &emit(dir, source));
    refused(
        check(dir, &replies),
        &format!("byte {} integer overflow", source.find('+').unwrap()),
    );
}

fn checked(dir: &Path, source: &str) {
    let replies = replay(dir, &emit(dir, source));
    let out = check(dir, &replies);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{source}: {out:?}"
    );
}

fn assignments_and_captures(dir: &Path) {
    let source = "pub extern \"C\" fn next(x:i64)->i64
        requires x < 9223372036854775807;
        ensures result > old(x);
        {let mut y = x; y = y + 1; assert y > x; return y;}";
    checked(dir, source);
    let wrong = source.replace("y = y + 1", "y = x");
    let replies = replay(dir, &emit(dir, &wrong));
    refused(check(dir, &replies), "assertion obligation counterexample");
}

fn solve(dir: &Path, source: &str) -> Output {
    fs::write(dir.join("input.xeno"), source).unwrap();
    Command::new("bootstrap/verification/check.sh")
        .arg(dir.join("verify"))
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn solver_process(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let proved = solve(dir, source);
    assert!(
        proved.status.success() && proved.stderr.is_empty(),
        "{proved:?}"
    );
    assert_eq!(proved.stdout, b"checked 3 scalar obligations\n");
    refused(
        solve(dir, &source.replace("result > x", "result < x")),
        "postcondition obligation counterexample",
    );
}

fn nonvacuity_and_blame(dir: &Path) {
    let impossible = "fn dead(x:i64) requires x > 0; requires x < 0; {return;} fn main(){return;}";
    refused(solve(dir, impossible), "inconsistent preconditions");
    refused(
        solve(dir, "fn main() requires false; {return;}"),
        "main precondition obligation counterexample",
    );
    let source = "fn never(b:bool) {assert b == true; return;} fn main(){return;}";
    refused(solve(dir, source), "assertion obligation counterexample");
    checked(dir, include_str!("../proof/examples/swap.xeno"));
}

fn rejection_before_output(dir: &Path) {
    for (source, reason) in [
        (
            "fn main(){return;} fn unused(){io::println(1); return;}",
            "unsupported builtin in verification",
        ),
        (
            "fn main(){return;} fn unused(){let count=env::count();return;}",
            "unsupported builtin in verification",
        ),
        (
            "fn main(){return;} fn unused()->i64{let i=vec::new(u8);let mut o=vec::new(u8);return process::run_image(&i,&i,&mut o);}",
            "unsupported builtin in verification",
        ),
        (
            "fn main(){return;} fn unused(){let i=vec::new(u8);assert process::write_stderr(&i);return;}",
            "unsupported builtin in verification",
        ),
        (
            "fn main(){return;} fn bad() -> i64 {return true;}",
            "return type mismatch",
        ),
        (
            "extern \"C\" fn read()->i64; fn main(){return;}",
            "unsupported C import",
        ),
    ] {
        refused(solve(dir, source), reason);
    }
}

fn checked_casts(dir: &Path) {
    let source = include_str!("../proof/examples/checked_octet.xeno");
    checked(dir, source);
    refused(
        solve(dir, &source.replace("255", "256")),
        "integer overflow obligation counterexample",
    );
    for (from, to, boundary, bad) in [
        ("i64", "u64", "0", "-1"),
        (
            "u64",
            "i64",
            "0x7fff_ffff_ffff_ffff",
            "0x8000_0000_0000_0000",
        ),
        ("i16", "i8", "-128", "-129"),
        ("u16", "u8", "255", "256"),
        ("u32", "i32", "2147483647", "2147483648"),
    ] {
        let cast = |value| format!("fn main(){{let x={to}({from}({value}));return;}}");
        checked(dir, &cast(boundary));
        refused(
            solve(dir, &cast(bad)),
            "integer overflow obligation counterexample",
        );
    }
}

fn bounds_on_every_width(dir: &Path) {
    for bits in [8, 16, 32, 64] {
        for signed in [true, false] {
            let ty = format!("{}{bits}", if signed { "i" } else { "u" });
            let max = (1_i128 << (bits - i32::from(signed))) - 1;
            let min = if signed { -max - 1 } else { 0 };
            let source = |expr: &str| format!("fn main(){{let x={expr};return;}}");
            checked(
                dir,
                &source(&format!("{ty}({max}) * {ty}(1) + {ty}(0) - {ty}(0)")),
            );
            for value in [
                format!("{ty}({max})+{ty}(1)"),
                format!("{ty}({max})*{ty}(2)"),
                format!("{ty}({min})-{ty}(1)"),
                format!("-{ty}({})", if signed { min } else { 1 }),
            ] {
                refused(
                    solve(dir, &source(&value)),
                    "integer overflow obligation counterexample",
                );
            }
        }
    }
}

fn division_and_remainder(dir: &Path) {
    checked(
        dir,
        "fn main(){assert i8(-9)/i8(2)==i8(-4); assert i8(-9)%i8(2)==i8(-1); assert u8(255)/u8(2)==u8(127); assert u8(255)%u8(2)==u8(1);return;}",
    );
    for op in ["/", "%"] {
        let signed_overflow = format!("fn main(){{let x=i8(-128){op}i8(-1);return;}}");
        refused(
            solve(dir, &signed_overflow),
            "integer overflow obligation counterexample",
        );
        let denominator = format!("pub extern \"C\" fn f(x:u8)->u8{{return x {op} x;}}");
        refused(
            solve(dir, &denominator),
            "division by zero obligation counterexample",
        );
    }
}

fn guarded_expressions(dir: &Path) {
    let source = "pub extern \"C\" fn safe(x:i8)->i64
        ensures result >= 0 && (x == i8(0) || (x != i8(0) && i8(10) % x <= i8(10)));
        { assert !(x == i8(0)) || true; assert x == i8(0) || i8(1) / x <= i8(1); return 0; }";
    checked(dir, source);
    refused(
        solve(
            dir,
            &source.replace("x == i8(0) || i8(1)", "x != i8(0) || i8(1)"),
        ),
        "division by zero obligation counterexample",
    );
    // Captures are eager even inside the skipped branch of a postcondition.
    let captures = "pub extern \"C\" fn f(x:i64) ensures true || old(1 / x) == 1; {return;}";
    refused(
        solve(dir, captures),
        "division by zero obligation counterexample",
    );
    checked(dir, include_str!("../proof/examples/field_sum.xeno"));
}

fn bit_operations(dir: &Path) {
    checked(dir, include_str!("../proof/examples/be16.xeno"));
    checked(dir, include_str!("../proof/examples/window_end.xeno"));
    checked(
        dir,
        "fn main(){assert i8(-3)>>1 == i8(-2); assert u16(32768)>>15 == u16(1);
            assert (~u8(0) ^ u8(3)) == u8(252);assert i8(1)<<7 == i8(-128);return;}",
    );
    for count in ["-1", "8", "4294967296"] {
        let source = format!("fn main(){{let x=u8(1) << {count};return;}}");
        refused(
            solve(dir, &source),
            "shift count out of range obligation counterexample",
        );
    }
}

fn branch_joins(dir: &Path) {
    for source in [
        include_str!("../proof/examples/maximum.xeno"),
        include_str!("../proof/examples/cap_size.xeno"),
        include_str!("../proof/examples/magnitude.xeno"),
        "fn choose(x:bool,y:bool)->i64 ensures result == 42; {
            let mut n = 40;
            if x {let k = 2; n=n+k;} else {if y {return 42;} let k = 41; n=k+1;}
            let valid = n == 42;
            if !valid { assert false; }
            return n;
        } fn main(){return;}",
    ] {
        checked(dir, source);
    }
    for source in [
        include_str!("../proof/examples/magnitude.xeno").replace("value = -x", "value = x"),
        include_str!("../proof/examples/maximum.xeno").replace("return x;", "return y;"),
        include_str!("../proof/examples/cap_size.xeno")
            .replace("return request;", "return capacity;"),
    ] {
        refused(
            solve(dir, &source),
            "postcondition obligation counterexample",
        );
    }
}

// For arbitrary operands, ask Z3 whether the emitted counterexample predicate
// could agree with an independent, exact n+1-bit "fits" predicate.
fn equivalent_addition_and_subtraction_checks(dir: &Path) {
    for bits in [8, 16, 32, 64] {
        for (prefix, extend) in [("i", "sign_extend"), ("u", "zero_extend")] {
            let ty = format!("{prefix}{bits}");
            for (op, name) in [("+", "bvadd"), ("-", "bvsub")] {
                let source =
                    format!("pub extern \"C\" fn f(a:{ty}, b:{ty})->{ty}{{return a{op}b;}}");
                let script = emit(dir, &source);
                let (preamble, goal) = script.split_once("; integer overflow at byte ").unwrap();
                let inputs: Vec<_> = preamble
                    .lines()
                    .filter_map(|line| {
                        line.strip_prefix("(declare-const ")?
                            .split_whitespace()
                            .next()
                    })
                    .collect();
                let [a, b] = inputs.as_slice() else {
                    panic!("{script}")
                };
                let bad = goal
                    .lines()
                    .find_map(|line| line.strip_prefix("(assert ")?.strip_suffix(')'))
                    .unwrap();
                let exact = format!("({name} ((_ {extend} 1) {a}) ((_ {extend} 1) {b}))");
                let fits = format!("(= ((_ {extend} 1) ({name} {a} {b})) {exact})");
                let comparison =
                    format!("{preamble}(assert (= {bad} {fits}))\n(check-sat)\n(pop 1)\n");
                assert_eq!(replay(dir, &comparison), "sat\nunsat\n", "{source}");
            }
        }
    }
}

fn function_contracts(dir: &Path) {
    let clamp = include_str!("../examples/verified/clamp.xeno");
    checked(dir, clamp);
    let invalid = clamp.replace("clamp(42, 0, 100)", "clamp(42, 100, 0)");
    let pos = invalid.find("clamp(42,").unwrap();
    refused(
        solve(dir, &invalid),
        &format!("byte {pos} call precondition obligation counterexample"),
    );
    for source in [
        include_str!("../proof/examples/tail_room.xeno"),
        include_str!("../proof/examples/remaining.xeno"),
        include_str!("../proof/examples/framed_size.xeno"),
        include_str!("../proof/examples/wide_echo.xeno"),
        include_str!("../examples/verified/bitfield.xeno"),
        include_str!("../examples/verified/alignment.xeno"),
        "fn main()->i64 ensures result == 42; {noop();return echo(echo(42));}
            fn noop(){return;} fn echo(x:i64)->i64 ensures result == old(x); {return x;}",
        "fn main(){assert true || positive(0);return;}
            fn positive(x:i64)->bool requires x > 0; {return true;}",
    ] {
        checked(dir, source);
    }
    // Callers must rely on the declared contract, even for a one-line function.
    let opaque = "fn main(){assert plain(42)==42;return;} fn plain(x:i64)->i64{return x;}";
    refused(solve(dir, opaque), "assertion obligation counterexample");
    for source in [
        "fn f(){f();return;} fn main(){return;}",
        "fn a(){b();return;} fn b(){if false {a();} return;} fn main(){return;}",
    ] {
        refused(solve(dir, source), "unsupported recursion in verification");
    }
}

fn loop_invariants(dir: &Path) {
    for source in [
        include_str!("../examples/count.xeno"),
        include_str!("../proof/examples/advance_by.xeno"),
        include_str!("../proof/examples/quota_grant.xeno"),
        "fn main()->i64 ensures result == 42; {
            let mut x=0;
            while x < 42 invariant x >= 0 && x <= 42; {
                if x == 4 {return 42;}
                let mut y=0;
                while y < 2 invariant y >= 0 && y <= 2; {y = y + 1;}
                assert y == 2;
                x = x + 1;
            }
            return x;
        }",
    ] {
        checked(dir, source);
    }
    let count = include_str!("../examples/count.xeno");
    refused(
        solve(dir, &count.replace("i = 0", "i = -1")),
        "loop invariant initialization obligation counterexample",
    );
    refused(
        solve(dir, &count.replace("i = i + 1", "i = i - 1")),
        "loop invariant preservation obligation counterexample",
    );
    // A single concrete iteration from zero would miss this failure.
    let later =
        "fn main(){let mut i=0;while i<10 invariant i>=0 && i<=10; {assert i<5; i=i+1;} return;}";
    refused(solve(dir, later), "assertion obligation counterexample");
}

fn defined_invariants(dir: &Path) {
    let source = "fn main(){ let mut x=1;
        while false invariant 1/x == 1; {x=0;} return; }";
    checked(dir, source);
    let pos = source.find('/').unwrap();
    for wrong in [
        source.replace("x=1", "x=0"),
        source.replace("false", "true "),
    ] {
        refused(
            solve(dir, &wrong),
            &format!("byte {pos} division by zero obligation counterexample"),
        );
    }
}

fn total(dir: &Path, source: &str) -> Output {
    fs::write(dir.join("input.xeno"), source).unwrap();
    Command::new("bootstrap/verification/check.sh")
        .arg(dir.join("verify"))
        .arg("--total")
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn loop_termination(dir: &Path) {
    let nested = "fn main(){
        let mut x=2;
        while x>0 invariant x>=0; decreases x; {
            let mut y=2;
            while y>0 invariant y>=0; decreases y; { y=y-1; }
            x=x-1;
        }
        return;
    }";
    let out = total(dir, nested);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    for stalled in [nested.replace("x=x-1;", ""), nested.replace("y=y-1;", "")] {
        refused(
            total(dir, &stalled),
            "loop decrease obligation counterexample",
        );
    }
    for source in [
        include_str!("../proof/examples/advance_by.xeno"),
        include_str!("../proof/examples/quota_grant.xeno"),
    ] {
        let out = total(dir, source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("total correctness"));
    }
    for (source, reason) in [
        (
            "fn main(){while false {} return;}",
            "missing loop decreases",
        ),
        (
            "fn main(){while true decreases 1; {} return;}",
            "loop decrease obligation counterexample",
        ),
        (
            "fn main(){while false decreases -1; {} return;}",
            "negative measure obligation counterexample",
        ),
        (
            "fn main() decreases 1/0; {return;}",
            "division by zero obligation counterexample",
        ),
        (
            "fn main(){let mut i=0; while i==0 decreases 1-i; {i=2;} return;}",
            "negative measure obligation counterexample",
        ),
    ] {
        checked(dir, source);
        refused(total(dir, source), reason);
    }
}

fn recursive_termination(dir: &Path) {
    let leaves = include_str!("../examples/verified/termination.xeno");
    let mutual = "fn main()->i64 ensures result == 0; {return left(20);}
        fn left(n:i64)->i64 requires n>=0; ensures result==0;
            decreases n; {if n==0{return 0;} return right(0,n-1);}
        fn right(base:i64, distance:i64)->i64 requires distance>=0; ensures result==0;
            decreases distance; {if distance==0{return 0;} return left(distance-1);}";
    for source in [leaves, mutual] {
        let out = total(dir, source);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    }
    for bad in [
        leaves.replace("leaves(left)", "leaves(n)"),
        leaves.replace("leaves(n - left)", "leaves(n)"),
        mutual.replace("right(0,n-1)", "right(0,n)"),
        mutual.replace("left(distance-1)", "left(distance)"),
    ] {
        refused(
            total(dir, &bad),
            "recursive call decrease obligation counterexample",
        );
    }
    refused(
        total(dir, &mutual.replace("decreases distance;", "")),
        "missing decreases clause",
    );
}
