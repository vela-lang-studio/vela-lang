use std::process::Command;

fn packed() -> String {
    let output = Command::new("scripts/bootstrap-native-source.py")
        .arg("--interpreter")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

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
        let mut expected = vec![];
        xeno::compile(source)
            .unwrap()
            .run(&mut &b""[..], &mut expected)
            .unwrap();
        assert_eq!(run(&vm, source).unwrap(), expected, "{source}");
    }
}
