use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use xeno::{NativeTarget, compile};

#[test]
fn interpreter_refuses_c_imports_before_running_even_unused_calls() {
    for body in ["return c_add(20, 22);", "assert false; return 0;"] {
        let source =
            format!("fn main() -> i64 {{ {body} }} extern \"C\" fn c_add(x:i64,y:i64)->i64;");
        let program = compile(&source).unwrap();
        let err = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
        assert!(err.message.contains("C import"), "{err:?}");
        assert_eq!(err.offset.unwrap(), source.rfind("c_add").unwrap());
    }
}

#[test]
fn exported_functions_still_obey_xeno_call_and_return_rules() {
    let source = r#"
        fn main()->i64 { setup(); return v_add(19, 23); }
        pub extern "C" fn v_add(x:i64, y:i64)->i64 { return x + y; }
        pub extern "C" fn setup() { return; }
    "#;
    let mut out = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut out)
        .unwrap();
    assert_eq!(out, b"42\n");
    for invalid in [
        r#"pub extern "C" fn f()->i64 { 42 }"#,
        r#"pub extern "C" fn f()->i64;"#,
        r#"extern "C" fn f() { return; }"#,
        r#"extern "Rust" fn f();"#,
        r#"extern " C " fn f();"#,
        r#"extern "C" fn f()"#,
        r#"extern "C" fn f(); pub extern "C" fn f() { return; }"#,
    ] {
        assert!(compile(invalid).is_err(), "accepted {invalid}");
    }
}

#[test]
fn c_signatures_reject_values_without_a_defined_layout() {
    for source in [
        r#"extern "C" fn check(ok:bool);"#,
        r#"pub extern "C" fn ready()->bool { return true; }"#,
        r#"extern "C" fn c_text(value:str);"#,
        r#"extern "C" fn get_text()->str;"#,
        r#"pub extern "C" fn v_vec()->Vec<i64> { return vec::new(); }"#,
        r#"extern "C" fn c_vec(value:Vec<i64>);"#,
        r#"pub extern "C" fn v_read(value:&Vec<i64>) { return; }"#,
        r#"extern "C" fn c_write(value:&mut Vec<i64>);"#,
    ] {
        let err = compile(source).unwrap_err();
        assert!(err.message.contains("C ABI"), "{err:?}");
    }
    for source in [
        r#"extern "C" fn inc(x:i64)->i64; fn main()->i64 { return inc(false); }"#,
        r#"extern "C" fn inc(x:i64)->i64; fn main()->i64 { return inc(); }"#,
        r#"extern "C" fn c_pointer(value:*i64);"#,
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
}

#[test]
fn c_declarations_reject_reserved_symbols_but_internal_names_are_hygienic() {
    for name in [
        "main",
        "_start",
        "xeno_rt_f0",
        "switch",
        "inline",
        "int64_t",
        "INT64_MIN",
        "exit",
        "malloc",
        "memcpy",
        "printf",
        "stdin",
        "errno",
        "div_t",
        "EXIT_SUCCESS",
        "BUFSIZ",
        "SEEK_SET",
        "max_align_t",
        "offsetof",
    ] {
        for source in [
            format!(r#"extern "C" fn {name}();"#),
            format!(r#"pub extern "C" fn {name}() {{ return; }}"#),
        ] {
            let err = compile(&source).unwrap_err();
            assert_eq!(err.offset.unwrap(), source.find(name).unwrap());
            assert!(err.message.contains("reserved C symbol"), "{err:?}");
        }
    }
    compile("fn switch() { return; } fn printf() { switch(); return; }").unwrap();
}

#[test]
fn c_imports_are_visible_to_the_caller_before_selecting_an_engine() {
    let external = compile(r#"extern "C" fn get_num()->i64;"#).unwrap();
    let own = compile(r#"pub extern "C" fn get_num()->i64 { return 42; }"#).unwrap();
    assert!(external.has_c_imports());
    assert!(!own.has_c_imports());
}

struct ArtifactDir(PathBuf);

impl ArtifactDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "xeno-native-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for ArtifactDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn success(command: &mut Command) -> Output {
    let result = command.output().unwrap();
    assert!(result.status.success(), "{command:?}: {result:?}");
    result
}

#[test]
fn c_header_exposes_only_explicit_imports_and_exports_with_exact_prototypes() {
    let source = r#"
        fn helper() { return; }
        extern "C" fn c_sum(x: i64, y: i64)->i64;
        pub extern "C" fn init() { helper(); return; }
        pub extern "C" fn compute(switch:i64)->i64 { return c_sum(2, switch); }
    "#;
    let dir = ArtifactDir::new();
    let header = compile(source).unwrap().c_header();
    assert!(!header.contains("helper"));
    fs::write(dir.0.join("api.h"), header).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"
        #include "api.h"
        #include "api.h"
        void (*setup)(void) = init;
        int64_t (*delegate)(int64_t, int64_t) = c_sum;
        int64_t (*eval)(int64_t) = compute;
    "#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11",
        "-Werror",
        "-Wstrict-prototypes",
        "-pedantic-errors",
        "-fsyntax-only",
        "client.c",
    ]));
}

#[test]
fn emitted_c_is_a_standalone_c11_translation_unit() {
    let dir = ArtifactDir::new();
    let source = "fn main()->i64 { return -9223372036854775808; }";
    let c = compile(source)
        .unwrap()
        .emit_c(NativeTarget::Executable)
        .unwrap();
    fs::write(dir.0.join("program.c"), c).unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11",
        "-O3",
        "-pedantic-errors",
        "program.c",
        "-o",
        "run",
    ]));
    let result = success(&mut Command::new(dir.0.join("run")));
    assert_eq!(result.stdout, b"-9223372036854775808\n");
    assert!(result.stderr.is_empty());
}

fn run_native(source: &str) -> Output {
    let dir = ArtifactDir::new();
    let exe = dir.0.join("program");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Executable, &exe, &[])
        .unwrap();
    Command::new(exe).output().unwrap()
}

#[test]
fn optimized_programs_run_independently_and_observe_both_entry_signatures() {
    for (source, expected) in [
        ("fn main()->i64 { return 42; }", "42\n"),
        (include_str!("../examples/verified/bitfield.xeno"), "42\n"),
        (include_str!("../examples/integers.xeno"), "42\n"),
        ("fn main() { return; }", ""),
    ] {
        let result = run_native(source);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, expected.as_bytes());
        assert!(result.stderr.is_empty());
    }
}

#[test]
fn native_object_exports_a_typed_function_for_a_real_c_caller() {
    let dir = ArtifactDir::new();
    let program = compile(
        r#"
        fn switch(x:i64, y:i64)->i64 { return x + y; }
        pub extern "C" fn v_add(x:i64, y:i64)->i64 { return switch(x, y); }
    "#,
    )
    .unwrap();
    let object = dir.0.join("math.o");
    program
        .build_native(NativeTarget::Object, &object, &[])
        .unwrap();
    fs::write(dir.0.join("api.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"
        #include "api.h"
        _Static_assert(sizeof(int64_t) == 8, "unexpected ABI size");
        _Static_assert(_Alignof(int64_t) == 8, "unexpected ABI alignment");
        int main(void) {
            if (v_add(INT64_MIN, 42) != INT64_MIN + 42) return 1;
            return v_add(-17, 59) == 42 ? 0 : 2;
        }
    "#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-Werror", "client.c", "math.o", "-o", "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
    let symbols = success(
        Command::new("nm")
            .args(["-g", "--defined-only"])
            .arg(&object),
    );
    let listing = String::from_utf8(symbols.stdout).unwrap();
    assert_eq!(listing.lines().count(), 1, "{listing}");
    assert!(listing.contains(" T v_add"), "{listing}");
}

#[test]
fn c_callbacks_run_once_in_left_to_right_order_even_inside_arguments() {
    let dir = ArtifactDir::new();
    let link = dir.0.join("-trusted source.c");
    fs::write(
        &link,
        r#"
        #include <stdint.h>
        static int64_t state;
        int64_t next(int64_t expected) {
            state += 1;
            return expected == state ? state : 100;
        }
        int64_t finish(int64_t x, int64_t y) {
            return state == 3 && x == 1 && y == 5 ? 42 : 0;
        }
    "#,
    )
    .unwrap();
    let source = r#"
        extern "C" fn next(expected:i64)->i64;
        extern "C" fn finish(x:i64, y:i64)->i64;
        fn main()->i64 { return finish(next(1), next(2) + next(3)); }
    "#;
    let exe = dir.0.join("run");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Executable, &exe, &[link])
        .unwrap();
    let result = success(&mut Command::new(exe));
    assert_eq!(result.stdout, b"42\n");
}

#[test]
fn c_sources_are_checked_against_declared_types_before_replacing_an_artifact() {
    let dir = ArtifactDir::new();
    let api = dir.0.join("api.c");
    let exe = dir.0.join("run");
    fs::write(&exe, b"old artifact").unwrap();
    fs::write(&api, "int c_get(int x) { return x; }").unwrap();
    let program = compile(
        r#"
        extern "C" fn c_get()->i64;
        fn main()->i64 { return c_get(); }
    "#,
    )
    .unwrap();
    let err = program
        .build_native(NativeTarget::Executable, &exe, &[api])
        .unwrap_err();
    assert!(err.message.contains("c_get"), "{err:?}");
    assert_eq!(fs::read(&exe).unwrap(), b"old artifact");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn linking_requires_regular_inputs_distinct_from_the_output() {
    let dir = ArtifactDir::new();
    let lib = dir.0.join("lib.c");
    let source = "int helper(void) { return 1; }";
    fs::write(&lib, source).unwrap();
    let fake = dir.0.join("fake.o");
    fs::create_dir(&fake).unwrap();
    let program = compile("fn main() { return; }").unwrap();
    for input in [PathBuf::from("--version"), fake, lib.clone()] {
        let err = program
            .build_native(NativeTarget::Executable, &lib, &[input])
            .unwrap_err();
        assert!(err.message.contains("native build failed"), "{err:?}");
        assert_eq!(fs::read_to_string(&lib).unwrap(), source);
    }
}

#[test]
fn arithmetic_matches_the_interpreter_including_traps_and_byte_locations() {
    for (expr, expected) in [
        ("(9 - 3 - 2) * 10 + 14 / 3 % 3 - -1", 42),
        ("-29 / 6", -4),
        ("-29 % 6", -5),
        ("-9223372036854775808 / 1", i64::MIN),
        ("9223372036854775807 + 0", i64::MAX),
        ("-0x8000_0000_0000_0000 >> 0", i64::MIN),
        ("1 << 63", i64::MIN),
        ("-0x8000_0000_0000_0000 << 63", 0),
        ("-3 >> 1", -2),
        ("i64(i8(1) << 7)", -128),
        ("i64(u8(255) << 1)", 254),
        ("i64(i16(-3) >> 1)", -2),
        ("i64(u32(0xffff_ffff) >> 31)", 1),
        ("i64(i32(-1) << 31)", i32::MIN as i64),
        ("~0 >> 63", -1),
    ] {
        let result = run_native(&format!("fn main()->i64 {{ return {expr}; }}"));
        assert!(result.status.success(), "{expr}: {result:?}");
        assert_eq!(result.stdout, format!("{expected}\n").as_bytes());
    }
    for (expr, reason) in [
        ("1 / 0", "division by zero"),
        ("7 % 0", "division by zero"),
        ("-9223372036854775808 / -1", "integer overflow"),
        ("-9223372036854775808 % -1", "integer overflow"),
        ("-(-9223372036854775808)", "integer overflow"),
        ("9223372036854775807 + 1", "integer overflow"),
        ("-9223372036854775808 - 1", "integer overflow"),
        ("3037000500 * 3037000500", "integer overflow"),
        ("i64(-i8(-128))", "integer overflow"),
        ("i64(u8(255) + u8(1))", "integer overflow"),
        ("i64(u16(0) - u16(1))", "integer overflow"),
        ("i64(u32(65536) * u32(65536))", "integer overflow"),
        ("i64(i16(-32768) / i16(-1))", "integer overflow"),
        ("i64(i32(-2147483648) % i32(-1))", "integer overflow"),
        ("i64(u32(4294967295) / u32(0))", "division by zero"),
        ("i64(u64(-1))", "integer overflow"),
        ("i64(i8(~u64(0)))", "integer overflow"),
        ("i64(u64(1) << 63)", "integer overflow"),
        ("i64(-u64(1))", "integer overflow"),
        ("i64(~u64(0) + u64(1))", "integer overflow"),
        ("i64(u64(0) - u64(1))", "integer overflow"),
        ("i64((u64(1) << 63) * u64(2))", "integer overflow"),
        ("-3 << -1", "shift count out of range"),
        ("i64(u8(0) << 8)", "shift count out of range"),
        ("i64(i16(-1) >> 16)", "shift count out of range"),
        ("i64(u32(0) >> 32)", "shift count out of range"),
        ("7 >> 64", "shift count out of range"),
        ("8 << 0x1_0000_0000", "shift count out of range"),
        ("1 >> -0x8000_0000_0000_0000", "shift count out of range"),
        ("7 / 0 + (9223372036854775807 + 1)", "division by zero"),
    ] {
        let source = format!("// 字节\nfn main()->i64 {{ return {expr}; }}");
        let err = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(err.message, reason);
        let result = run_native(&source);
        assert_eq!(result.status.code(), Some(1), "{expr}: {result:?}");
        assert!(result.stdout.is_empty());
        assert_eq!(
            result.stderr,
            format!("xeno: byte {}: {reason}\n", err.offset.unwrap()).as_bytes()
        );
    }
}

#[test]
fn short_circuit_branches_skip_traps_and_preserve_recursive_results() {
    let source = r#"
        fn main()->i64 {
            if false && 1 / 0 == 0 { return -1; }
            if !(guard(7) || -9223372036854775808 % -1 == 0) { return -2; }
            if guard(6) == false && fib(10) == 55 { return 42; } else { return 0; }
        }
        fn guard(n:i64)->bool {
            return (n < 8 && n > 3 && n >= 7) && (n != 0 || n == 1);
        }
        fn fib(n:i64)->i64 {
            if n <= 1 { return n; }
            return fib(n - 1) + fib(n - 2);
        }
    "#;
    let result = run_native(source);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
    for condition in ["true && 1 / 0 == 0", "false || 1 / 0 == 0"] {
        let result = run_native(&format!(
            "fn main() {{ if {condition} {{ return; }} return; }}"
        ));
        assert_eq!(result.status.code(), Some(1));
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .contains("division by zero")
        );
    }
}

#[test]
fn loops_recompute_the_condition_and_early_return_from_the_correct_scope() {
    let result = run_native(
        r#"
        fn main()->i64 {
            let mut i = 0;
            let mut total = 0;
            while i + 1 <= 9 {
                let step = 6;
                total = total + step;
                i = i + 1;
                if total > 40 { return total; }
            }
            return -1;
        }
    "#,
    );
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
}

#[test]
fn preconditions_postconditions_invariants_and_assertions_follow_executed_paths() {
    let result = run_native(include_str!("../examples/count.xeno"));
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
    for (source, message) in [
        (
            "fn main()->i64 requires false; { return 1 / 0; }",
            "precondition",
        ),
        (
            "fn main()->i64 ensures result == 0; { if true { return 1; } return 0; }",
            "postcondition",
        ),
        ("fn main() ensures false; { return; }", "postcondition"),
        (
            "fn main() { while false invariant false; {} return; }",
            "loop invariant",
        ),
        (
            "fn main() { let mut i = 0; while i < 1 invariant i == 0; { i = i+1; } return; }",
            "loop invariant",
        ),
        ("fn main() { assert false; return; }", "assertion"),
    ] {
        let err = compile(source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        let result = run_native(source);
        assert_eq!(result.status.code(), Some(1), "{source}: {result:?}");
        assert_eq!(
            result.stderr,
            format!("xeno: byte {}: {message} failed\n", err.offset.unwrap()).as_bytes()
        );
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn unit_calls_can_cross_the_c_boundary_and_use_stack_arguments() {
    let source = r#"
        extern "C" fn record(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64,g:i64,h:i64);
        extern "C" fn get_total()->i64;
        fn store() { record(1,2,3,4,5,6,7,8); return; }
        fn main()->i64 { store(); return get_total(); }
    "#;
    let dir = ArtifactDir::new();
    let api = dir.0.join("api.c");
    fs::write(
        &api,
        r#"
        #include <stdint.h>
        static int64_t total;
        void record(int64_t a, int64_t b, int64_t c, int64_t d,
                    int64_t e, int64_t f, int64_t g, int64_t h) {
            total = a + b + c + d + e + f + g + h + h - b;
        }
        int64_t get_total(void) { return total; }
    "#,
    )
    .unwrap();
    let exe = dir.0.join("run");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Executable, &exe, &[api])
        .unwrap();
    assert_eq!(success(&mut Command::new(exe)).stdout, b"42\n");
}

#[test]
fn freestanding_object_has_no_undefined_symbols() {
    let source = r#"
        pub extern "C" fn v_add(a:i64,b:i64)->i64
             requires a >= 0; ensures result >= 0;
        { return a + b; }
    "#;
    let dir = ArtifactDir::new();
    let path = dir.0.join("bare.o");
    let program = compile(source).unwrap();
    program
        .build_native(NativeTarget::Freestanding, &path, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(&path));
    assert!(undefined.stdout.is_empty(), "{undefined:?}");
    let defined = success(Command::new("nm").arg("-g").arg(&path));
    assert!(
        String::from_utf8(defined.stdout)
            .unwrap()
            .contains(" T v_add")
    );
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        fs::write(
            dir.0.join("entry.s"),
            include_str!("../examples/ffi/entry_x86_64_linux.s"),
        )
        .unwrap();
        success(Command::new("cc").current_dir(&dir.0).args([
            "-nostdlib",
            "-static",
            "entry.s",
            "bare.o",
            "-o",
            "bare",
        ]));
        success(&mut Command::new(dir.0.join("bare")));
    }
}

#[test]
fn freestanding_shifts_use_the_full_runtime_count_and_no_host_symbols() {
    let program = compile(
        r#"
        pub extern "C" fn v_left(x:i64, n:i64)->i64 { return x << n; }
        pub extern "C" fn v_right(x:i64, n:i64)->i64 { return x >> n; }
        pub extern "C" fn v_byte(x:u32, n:i64)->u8 { return u8(x >> n); }
        pub extern "C" fn v_product(x:i16, y:i16)->i32 { return i32(x) * i32(y); }
    "#,
    )
    .unwrap();
    let dir = ArtifactDir::new();
    let object = dir.0.join("shifts.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(object));
    assert!(undefined.stdout.is_empty(), "{undefined:?}");
    fs::write(dir.0.join("api.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("caller.c"),
        r#"
        #include "api.h"
        #include <signal.h>
        #include <stdlib.h>
        _Static_assert(sizeof(int8_t) == 1 && _Alignof(uint8_t) == 1, "byte layout");
        _Static_assert(sizeof(int16_t) == 2 && _Alignof(uint16_t) == 2, "word layout");
        _Static_assert(sizeof(int32_t) == 4 && _Alignof(uint32_t) == 4, "dword layout");
        static void trapped(int sig) { _Exit(sig == SIGILL ? 0 : 1); }
        int main(int argc, char **argv) {
            if (v_left(-1, 63) != INT64_MIN || v_left(INT64_MIN, 1) != 0) return 1;
            if (v_right(INT64_MIN, 0) != INT64_MIN || v_right(-3, 1) != -2) return 2;
            if (v_byte(UINT32_MAX, 24) != UINT8_MAX) return 5;
            if (v_product(INT16_MIN, 2) != -65536) return 6;
            if (argc == 1) return 0;
            if (signal(SIGILL, trapped) == SIG_ERR) return 3;
            if (argv[1][0] == 'l') v_left(1, INT64_C(4294967296));
            else if (argv[1][0] == 'c') v_byte(256, 0);
            else if (argv[1][0] == 'n') v_byte(1, 32);
            else v_right(-1, -1);
            return 4;
        }
    "#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-Werror", "caller.c", "shifts.o", "-o", "caller",
    ]));
    let caller = dir.0.join("caller");
    success(&mut Command::new(&caller));
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    for op in ["left", "right", "cast", "narrow_shift"] {
        success(Command::new(&caller).arg(op));
    }
}

#[test]
fn freestanding_builds_reject_even_unreachable_host_dependencies() {
    let source = r#"
        extern "C" fn host();
        pub extern "C" fn entry() { return; }
    "#;
    let program = compile(source).unwrap();
    let err = program.emit_c(NativeTarget::Freestanding).unwrap_err();
    assert_eq!(err.offset.unwrap(), source.find("host").unwrap());
    assert!(err.message.contains("C import"), "{err:?}");
}

#[test]
fn an_executable_cannot_silently_link_imports_without_a_trusted_input() {
    let dir = ArtifactDir::new();
    let source = r#"extern "C" fn external(); fn main() { return; }"#;
    let program = compile(source).unwrap();
    let err = program
        .build_native(NativeTarget::Executable, &dir.0.join("app"), &[])
        .unwrap_err();
    assert!(err.message.contains("link input"), "{err:?}");
    assert_eq!(err.offset.unwrap(), source.find("external").unwrap());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn each_native_target_requires_a_reachable_entry_or_an_export() {
    let lib = compile(r#"pub extern "C" fn entry() { return; }"#).unwrap();
    let err = lib.emit_c(NativeTarget::Executable).unwrap_err();
    assert!(err.message.contains("main"));
    for target in [NativeTarget::Object, NativeTarget::Freestanding] {
        let program = compile("fn main() { return; }").unwrap();
        let err = program.emit_c(target).unwrap_err();
        assert!(err.message.contains("export"), "{err:?}");
    }
}

#[test]
fn ffi_examples_link_in_both_directions_with_separate_objects() {
    let dir = ArtifactDir::new();
    let api = compile(include_str!("../examples/ffi/math.xeno")).unwrap();
    fs::write(dir.0.join("xeno_math.h"), api.c_header()).unwrap();
    api.build_native(NativeTarget::Object, &dir.0.join("math.o"), &[])
        .unwrap();
    fs::write(
        dir.0.join("caller.c"),
        include_str!("../examples/ffi/caller.c"),
    )
    .unwrap();
    success(
        Command::new("cc")
            .current_dir(&dir.0)
            .args(["-std=c11", "-O3", "caller.c", "math.o", "-o", "caller"]),
    );
    assert_eq!(
        success(&mut Command::new(dir.0.join("caller"))).stdout,
        b"42\n"
    );

    let caller = compile(include_str!("../examples/ffi/use_host.xeno")).unwrap();
    fs::write(dir.0.join("host.c"), include_str!("../examples/ffi/host.c")).unwrap();
    fs::write(dir.0.join("host.h"), caller.c_header()).unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-include", "host.h", "-c", "host.c", "-o", "host.o",
    ]));
    let app = dir.0.join("app");
    caller
        .build_native(NativeTarget::Executable, &app, &[dir.0.join("host.o")])
        .unwrap();
    assert_eq!(success(&mut Command::new(app)).stdout, b"42\n");
}

#[test]
fn verification_rejects_all_c_imports_even_when_the_function_is_not_called() {
    for body in ["return external(7);", "return 42;"] {
        let source = format!("extern \"C\" fn external(x:i64)->i64; fn main()->i64 {{ {body} }}");
        let err = compile(&source).unwrap().verify().unwrap_err();
        assert_eq!(err.offset.unwrap(), source.find("external").unwrap());
        assert!(err.message.contains("C import"), "{err:?}");
    }
}

fn run_with_input(source: &str, input: &[u8]) -> Output {
    let dir = ArtifactDir::new();
    let exe = dir.0.join("app");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Executable, &exe, &[])
        .unwrap();
    let path = dir.0.join("stdin");
    fs::write(&path, input).unwrap();
    Command::new(exe)
        .stdin(fs::File::open(path).unwrap())
        .output()
        .unwrap()
}

#[test]
fn binary_io_distinguishes_nul_high_bytes_and_eof() {
    let source = r#"
        fn main() {
            let mut b = io::read();
            while b >= 0 {
                io::write(b);
                b = io::read();
            }
            io::print(b);
            io::println(-9223372036854775808);
            return;
        }
    "#;
    let result = run_with_input(source, b"x\0\x7f\x80\xff");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"x\0\x7f\x80\xff-1-9223372036854775808\n");
    for bad in ["-1", "256", "9223372036854775807"] {
        let source = format!("fn main() {{ io::write({bad}); return; }}");
        let trap = run_native(&source);
        assert_eq!(trap.status.code(), Some(1));
        assert_eq!(trap.stderr, b"xeno: byte 12: byte out of range\n");
        assert!(trap.stdout.is_empty());
    }
}

#[test]
fn strings_preserve_utf8_nul_and_escaped_bytes_across_function_returns() {
    let source = r#"
        fn label()->str { return "船\0\0a\"\\\n\r\t??/"; }
        fn echo(s: str)->str { return s; }
        fn main() {
            let message = echo(label());
            io::print("");
            io::println(message);
            io::println(text::len(message));
            io::write(text::byte(message, 0));
            io::write(text::byte(message, 3));
            return;
        }
    "#;
    let result = run_native(source);
    let mut expected = "船\0\0a\"\\\n\r\t??/\n14\n".as_bytes().to_vec();
    expected.extend_from_slice(&[0xe8, 0]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, expected);
    let mut interpreted = vec![];
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut interpreted)
        .unwrap();
    assert_eq!(result.stdout, interpreted);
    for index in ["-1", "3", "9223372036854775807"] {
        let source = format!(r#"fn main()->i64 {{ return text::byte("abc", {index}); }}"#);
        let trap = run_native(&source);
        assert_eq!(trap.status.code(), Some(1));
        assert!(
            String::from_utf8(trap.stderr)
                .unwrap()
                .contains("text index out of bounds")
        );
    }
}

#[test]
fn freestanding_libraries_reject_heap_and_host_io_even_in_unused_helpers() {
    for body in [
        "fn helper() { let v = vec::new(); return; }",
        "fn helper(x: &Vec<i64>) { return; }",
        "fn helper() { io::write(0); return; }",
        "fn helper()->i64 { return io::read(); }",
        r#"fn helper() { io::println("hello"); return; }"#,
    ] {
        let source = format!(r#"pub extern "C" fn entry() {{ return; }} {body}"#);
        let err = compile(&source)
            .unwrap()
            .emit_c(NativeTarget::Freestanding)
            .unwrap_err();
        assert!(err.message.contains("freestanding"), "{err:?}");
    }
    let source = r#"pub extern "C" fn code(i:i64)->i64 { return text::byte("船", i); }"#;
    let dir = ArtifactDir::new();
    let path = dir.0.join("text.o");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Freestanding, &path, &[])
        .unwrap();
    assert!(
        success(Command::new("nm").arg("-u").arg(path))
            .stdout
            .is_empty()
    );
}

#[test]
fn reverse_program_grows_a_vector_and_reads_it_through_a_shared_borrow() {
    let input: Vec<u8> = (0..=255).cycle().take(65539).collect();
    let result = run_with_input(include_str!("../examples/bytes.xeno"), &input);
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(result.stdout.len(), input.len());
    assert!(result.stdout.iter().eq(input.iter().rev()));
    let empty = run_with_input(include_str!("../examples/bytes.xeno"), &[]);
    assert!(empty.status.success(), "{empty:?}");
    assert!(empty.stdout.is_empty());
}

#[test]
fn vector_mutation_and_moves_preserve_values_across_reborrows_and_early_returns() {
    let source = r#"
        fn append(xs:&mut Vec<i64>, n:i64)->i64 {
            vec::push(&mut xs, n);
            return vec::len(&xs);
        }
        fn transfer(v:Vec<i64>)->Vec<i64> {
            let mut scratch = vec::new();
            vec::push(&mut scratch, 99);
            if vec::len(&v) > 0 {
                let mut nested = vec::new();
                vec::push(&mut nested, 77);
                return v;
            }
            return scratch;
        }
        fn main()->i64 {
            let mut xs = vec::new();
            vec::push(&mut xs, 20);
            assert vec::len(&xs) + append(&mut xs, 1) == 3;
            let moved = xs;
            xs = vec::new();
            vec::push(&mut xs, 5);
            xs = transfer(moved);
            xs = transfer(xs);
            vec::set(&mut xs, 1, 22);
            let last = vec::pop(&mut xs);
            assert vec::len(&xs) == 1;
            return last + vec::get(&xs, 0);
        }
    "#;
    let result = run_native(source);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
    let mut reference = vec![];
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut reference)
        .unwrap();
    assert_eq!(result.stdout, reference);
}

#[test]
fn vector_traps_match_the_interpreter_and_evaluate_set_values_before_bounds() {
    for (operation, reason) in [
        ("let n = vec::get(&v, 0);", "vector index out of bounds"),
        ("let n = vec::get(&v, -1);", "vector index out of bounds"),
        (
            "vec::set(&mut v, 9223372036854775807, 7);",
            "vector index out of bounds",
        ),
        ("vec::set(&mut v, 0, 1/0);", "division by zero"),
        ("let n = vec::pop(&mut v);", "cannot pop an empty vector"),
    ] {
        let source = format!("fn main() {{ let mut v = vec::new(); {operation} return; }}");
        let expected = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut vec![])
            .unwrap_err();
        assert_eq!(expected.message, reason);
        let trap = run_native(&source);
        assert_eq!(trap.status.code(), Some(1), "{trap:?}");
        assert_eq!(
            trap.stderr,
            format!("xeno: byte {}: {reason}\n", expected.offset.unwrap()).as_bytes()
        );
    }
}

#[test]
fn repeated_vectors_leave_each_iteration_before_returning_a_single_owner() {
    let source = r#"
        fn consume(value:Vec<i64>) { assert vec::len(&value) == 1; return; }
        fn run(n:i64)->Vec<i64> {
            let mut saved = vec::new();
            let mut i = 0;
            while i < n {
                let mut next = vec::new();
                let mut scratch = vec::new();
                vec::push(&mut next, i);
                vec::push(&mut scratch, -1);
                if i % 2 == 0 { consume(scratch); }
                saved = next;
                if i + 1 == n { return saved; }
                i = i + 1;
            }
            let mut fallback = vec::new();
            vec::push(&mut fallback, 0);
            return fallback;
        }
        fn main()->i64 {
            let x = run(4096);
            let y = run(0);
            return vec::get(&x, 0) + vec::get(&y, 0);
        }
    "#;
    let result = run_native(source);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"4095\n");
}

#[test]
fn native_prompts_are_visible_before_waiting_for_input() {
    use std::io::{Read, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("prompt");
    let p = compile(r#"fn main() -> i64 { io::print("ready"); return io::read(); }"#).unwrap();
    p.build_native(NativeTarget::Executable, &exe, &[]).unwrap();
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut prompt = [0; 5];
        stdout.read_exact(&mut prompt).unwrap();
        tx.send(prompt).unwrap();
        let mut answer = Vec::new();
        stdout.read_to_end(&mut answer).unwrap();
        answer
    });
    let prompt = rx.recv_timeout(Duration::from_secs(2));
    child.stdin.take().unwrap().write_all(b"*").unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(reader.join().unwrap(), b"42\n");
    assert_eq!(prompt.unwrap(), *b"ready");
}

#[test]
fn division_and_remainder_keep_sign_and_width_around_u32_limits() {
    use std::fmt::Write;
    let mut source = String::from(
        "fn divrem(x:i64, y:i64, q:i64, r:i64) { assert x / y == q; assert x % y == r; return; }
         fn main()->i64 {",
    );
    for x in [
        i64::MIN,
        -4294967296,
        -31,
        -1,
        0,
        1,
        31,
        2147483648,
        4294967295,
        4294967296,
        i64::MAX,
    ] {
        for y in [
            -4294967296,
            -7,
            -1,
            1,
            5,
            2147483648,
            4294967295,
            4294967296,
            i64::MAX,
        ] {
            if let Some(q) = x.checked_div(y) {
                writeln!(source, "divrem({x}, {y}, {q}, {});", x % y).unwrap();
            }
        }
    }
    source.push_str("return 42; }");
    let out = run_native(&source);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
}

#[test]
fn converting_to_an_integer_checks_the_original_value_before_narrowing() {
    let source = "fn main()->i64 {
        let byte = u8(io::read());
        return i64(i8(i64(byte) - 128));
    }";
    let result = run_with_input(source, &[255]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"127\n");
    let result = run_with_input(source, &[]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        result.stderr,
        format!(
            "xeno: byte {}: integer overflow\n",
            source.find("u8").unwrap()
        )
        .as_bytes()
    );
}

#[test]
fn mixed_width_c_calls_round_trip_through_registers_and_the_stack() {
    let dir = ArtifactDir::new();
    let api = dir.0.join("api.c");
    fs::write(
        &api,
        r#"
        #include <stdint.h>
        int8_t host(int8_t a, uint8_t b, int16_t c, uint16_t d,
                    int32_t e, uint32_t f, int8_t g, uint16_t h) {
            if (a != INT8_MIN || b != UINT8_MAX || c != INT16_MIN || d != UINT16_MAX ||
                e != INT32_MIN || f != UINT32_MAX || g != -42 || h != 65535) return 0;
            uint32_t (*callback)(int8_t, uint8_t, int16_t, uint16_t,
                                 int32_t, uint32_t, int8_t, uint16_t) = v_check;
            return callback(a,b,c,d,e,f,g,h) == UINT32_MAX ? g : 0;
        }
    "#,
    )
    .unwrap();
    let program = compile(
        r#"
        extern "C" fn host(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i8,h:u16)->i8;
        pub extern "C" fn v_check(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i8,h:u16)->u32 {
            assert a == i8(-128) && b == u8(255);
            assert c == i16(-32768) && d == u16(65535);
            assert e == i32(-2147483648) && f == u32(4294967295);
            assert g == i8(-42) && h == u16(65535);
            return f;
        }
        fn main()->i64 {
            return -i64(host(i8(-128),u8(255),i16(-32768),u16(65535),
                             i32(-2147483648),u32(4294967295),i8(-42),u16(65535)));
        }
    "#,
    )
    .unwrap();
    let exe = dir.0.join("run");
    program
        .build_native(NativeTarget::Executable, &exe, &[api])
        .unwrap();
    assert_eq!(success(&mut Command::new(exe)).stdout, b"42\n");
}

#[test]
fn unsigned_literals_and_results_keep_their_full_range_across_c_calls() {
    let source = r#"
        extern "C" fn send(n:u64)->u64;
        pub extern "C" fn invert(n:u64)->u64 { return ~n; }
        fn main()->i64 {
            assert u64(0xffff_ffff_ffff_ffff) > u64(0);
            assert u64(1) << 63 == u64(9223372036854775808);
            let high = send(u64(18446744073709551615));
            assert high == u64(0x8000_0000_0000_0000);
            assert high - u64(1) + u64(1) == high;
            assert u64(0xffff_ffff_ffff_ffff) / high == u64(1);
            assert high * u64(1) >> 63 == u64(1);
            return i64(~u64(0) % high);
        }
    "#;
    let dir = ArtifactDir::new();
    let c = dir.0.join("host.c");
    fs::write(
        &c,
        r#"
        #include <stdint.h>
        uint64_t send(uint64_t n) {
            if (n != UINT64_MAX || invert(n) != 0 || invert(0) != UINT64_MAX) return 0;
            return UINT64_C(1) << 63;
        }
    "#,
    )
    .unwrap();
    let exe = dir.0.join("run");
    compile(source)
        .unwrap()
        .build_native(NativeTarget::Executable, &exe, &[c])
        .unwrap();
    assert_eq!(
        success(&mut Command::new(exe)).stdout,
        b"9223372036854775807\n"
    );
}

#[test]
fn a_returned_owner_is_still_live_when_its_contract_reads_the_vector() {
    let src = include_str!("../examples/verified/returned.xeno");
    let out = run_native(src);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
    let bad = run_native(&src.replace("values, value", "values, 0"));
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("postcondition failed"),
        "{bad:?}"
    );
}

#[test]
fn small_and_large_records_cross_the_c_boundary_in_both_directions() {
    let dir = ArtifactDir::new();
    let program = compile(include_str!("../examples/ffi/records.xeno")).unwrap();
    let object = dir.0.join("records.o");
    program
        .build_native(NativeTarget::Object, &object, &[])
        .unwrap();
    fs::write(dir.0.join("records.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        include_str!("../examples/ffi/records.c"),
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11",
        "-O3",
        "-Wall",
        "-Werror",
        "client.c",
        "records.o",
        "-o",
        "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn a_linked_c_source_sees_the_public_record_once() {
    let dir = ArtifactDir::new();
    let program = compile(
        r#"pub struct Pixel { red:u8, green:u8, blue:u8 }
        extern "C" fn c_tint(p:Pixel) -> Pixel;
        fn main() -> i64 {
            let p = Pixel { blue: u8(2), red: u8(40), green: u8(3) };
            return i64(c_tint(p).red);
        }"#,
    )
    .unwrap();
    let source = dir.0.join("tint.c");
    fs::write(
        &source,
        "struct Pixel c_tint(struct Pixel p) { p.red += p.blue; return p; }",
    )
    .unwrap();
    let exe = dir.0.join("tinted");
    program
        .build_native(NativeTarget::Executable, &exe, &[source])
        .unwrap();
    let result = success(&mut Command::new(&exe));
    assert_eq!(result.stdout, b"42\n");
}

#[test]
fn a_freestanding_record_return_uses_no_runtime_symbols() {
    let dir = ArtifactDir::new();
    let program = compile(
        r#"pub struct Frame { seq:u64, code:i8, value:i64 }
        pub extern "C" fn step(f:Frame) -> Frame
            requires f.seq < ~u64(0);
            ensures result.seq == f.seq + u64(1);
            ensures result.code == f.code && result.value == f.value;
        {
            let mut next = f;
            next.seq = f.seq + u64(1);
            return next;
        }"#,
    )
    .unwrap();
    program.verify_total().unwrap();
    let object = dir.0.join("step.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(&object));
    assert!(undefined.stdout.is_empty(), "{undefined:?}");
    fs::write(dir.0.join("api.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"#include "api.h"
        #include "api.h"
        int main(void) {
            struct Frame f = step((struct Frame){UINT64_MAX-1,-128,INT64_MIN});
            return f.seq == UINT64_MAX && f.code == -128 && f.value == INT64_MIN ? 0 : 1;
        }"#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-Wall", "-Werror", "client.c", "step.o", "-o", "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn record_copies_keep_local_names_private_and_evaluate_each_field_once() {
    for result in [
        run_native(include_str!("../examples/verified/counter.xeno")),
        run_with_input(include_str!("../examples/record_io.xeno"), &[2, 39]),
        run_native(
            "struct switch { errno:i64 } fn main()->i64 { return switch { errno:42 }.errno; }",
        ),
    ] {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, b"42\n");
    }
}

#[test]
fn c_and_xeno_agree_on_nested_fields_and_padded_return_values() {
    let src = include_str!("../examples/verified/packet.xeno");
    let result = run_native(src);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
    let library = src
        .split_once("fn main")
        .unwrap()
        .0
        .replace("fn redirect", "pub extern \"C\" fn redirect");
    let program = compile(&library).unwrap();
    program.verify_total().unwrap();
    let dir = ArtifactDir::new();
    let object = dir.0.join("packet.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(&object));
    assert!(undefined.stdout.is_empty(), "{undefined:?}");
    fs::write(dir.0.join("packet.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"#include "packet.h"
        _Static_assert(sizeof(struct Packet) == 32, "packet");
        _Static_assert(offsetof(struct Packet, to.port) == 8, "port");
        int main(void) {
            struct Packet a={4,{1234,80},{42,1234},UINT64_MAX};
            struct Packet b=redirect(a,65535);
            if (a.to.port != 80 || b.to.port != 65535) return 1;
            if (b.version != 4 || b.length != UINT64_MAX) return 2;
            return b.from.port != 1234 || b.from.host != 42 || b.to.host != 1234;
        }"#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-Wall", "-Werror", "client.c", "packet.o", "-o", "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn copying_a_page_in_a_freestanding_object_does_not_need_libc() {
    let mut src = String::from("pub struct Pair0 { word:u64 }\n");
    for i in 1..=9 {
        src.push_str(&format!(
            "pub struct Pair{i} {{ x:Pair{}, y:Pair{} }}\n",
            i - 1,
            i - 1
        ));
    }
    src.push_str(r#"pub extern "C" fn echo_page(value:Pair9)->Pair9 { return value; }"#);
    let program = compile(&src).unwrap();
    let dir = ArtifactDir::new();
    let object = dir.0.join("page.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(&object));
    assert!(
        undefined.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&undefined.stdout)
    );
    let public = success(
        Command::new("nm")
            .args(["-g", "--defined-only"])
            .arg(&object),
    );
    assert_eq!(String::from_utf8(public.stdout).unwrap().lines().count(), 1);
    fs::write(dir.0.join("api.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"#include "api.h"
        #include <string.h>
        _Static_assert(sizeof(struct Pair9)==4096,"size");
        int main(void) {
            struct Pair9 page;
            unsigned char *p=(unsigned char*)&page;
            for (size_t i=0;i<sizeof page;i++) p[i]=(unsigned char)(i*13+5);
            struct Pair9 returned=echo_page(page);
            return memcmp(&returned,&page,sizeof page)!=0;
        }"#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-Wall", "-Werror", "client.c", "page.o", "-o", "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn independent_headers_must_agree_even_on_fields_that_fit_in_tail_padding() {
    let dir = ArtifactDir::new();
    for (label, extra) in [("long", ", extra:u8"), ("short", "")] {
        let program = compile(&format!(
            r#"pub struct Bits {{ w:u32, x:u8{extra} }}
               pub extern "C" fn {label}_bits(value:Bits)->Bits {{ return value; }}"#
        ))
        .unwrap();
        fs::write(dir.0.join(format!("{label}.h")), program.c_header()).unwrap();
    }
    for (first, second) in [("long", "short"), ("short", "long"), ("long", "long")] {
        fs::write(
            dir.0.join("client.c"),
            format!("#include \"{first}.h\"\n#include \"{second}.h\"\n"),
        )
        .unwrap();
        let output = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(&dir.0)
            .args(["-std=c11", "-Wall", "-Werror", "-fsyntax-only", "client.c"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            first == second,
            "{first} then {second}: {output:?}"
        );
    }
}

#[test]
fn entry_values_survive_an_exclusive_call_and_the_normal_return_epilogue() {
    let output = run_with_input(include_str!("../examples/verified/take.xeno"), b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");
}

#[test]
fn filling_a_freestanding_page_has_no_host_memory_calls() {
    let program = compile(
        r#"
        pub struct Page { data:[u8;4096] }
        pub extern "C" fn fill_page(byte:u8, offset:i64)->Page
            requires 0 <= offset && offset < 4096;
        {
            let mut page=Page { data:[byte;4096] };
            page.data[offset]=u8(7);
            return page;
        }
    "#,
    )
    .unwrap();
    let dir = ArtifactDir::new();
    let object = dir.0.join("page.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    let undefined = success(Command::new("nm").arg("-u").arg(&object));
    assert!(
        undefined.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&undefined.stdout)
    );
    let public = success(
        Command::new("nm")
            .args(["-g", "--defined-only"])
            .arg(&object),
    );
    assert_eq!(String::from_utf8(public.stdout).unwrap().lines().count(), 1);
    fs::write(dir.0.join("api.h"), program.c_header()).unwrap();
    fs::write(
        dir.0.join("client.c"),
        r#"
        #include "api.h"
        _Static_assert(sizeof(struct Page)==4096,"size");
        int main(void) {
            struct Page p=fill_page(0xab,4094);
            for (int i=0; i<4096; ++i)
                if (p.data[i] != (i==4094?7:0xab)) return 1;
            return 0;
        }"#,
    )
    .unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11", "-O3", "-Wall", "-Werror", "client.c", "page.o", "-o", "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn inline_arrays_survive_c_callbacks_and_struct_returns() {
    let dir = ArtifactDir::new();
    let src = fs::read_to_string("examples/ffi/arrays.xeno").unwrap();
    let program = compile(&src).unwrap();
    let object = dir.0.join("arrays.o");
    program
        .build_native(NativeTarget::Object, &object, &[])
        .unwrap();
    fs::write(dir.0.join("arrays.h"), program.c_header()).unwrap();
    fs::copy("examples/ffi/arrays.c", dir.0.join("client.c")).unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11",
        "-pedantic-errors",
        "-O3",
        "-Wall",
        "-Werror",
        "client.c",
        "arrays.o",
        "-o",
        "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}

#[test]
fn freestanding_byte_operations_keep_borrows_inside_the_c_entry_points() {
    let src = fs::read_to_string("examples/ffi/header.xeno").unwrap();
    for op in ["load", "store"] {
        let wrong_order =
            compile(&src.replace(&format!("{op}_u16_be"), &format!("{op}_u16_le"))).unwrap();
        let err = wrong_order.verify_total().unwrap_err();
        assert!(
            err.message
                .contains("postcondition obligation counterexample"),
            "{err:?}"
        );
    }
    let program = compile(&src).unwrap();
    program.verify_total().unwrap();
    let dir = ArtifactDir::new();
    let object = dir.0.join("header.o");
    program
        .build_native(NativeTarget::Freestanding, &object, &[])
        .unwrap();
    assert!(
        success(Command::new("nm").arg("-u").arg(&object))
            .stdout
            .is_empty()
    );
    let header = program.c_header();
    assert!(!header.contains("xeno_rt_slice"));
    fs::write(dir.0.join("header.h"), header).unwrap();
    fs::copy("examples/ffi/header.c", dir.0.join("client.c")).unwrap();
    success(Command::new("cc").current_dir(&dir.0).args([
        "-std=c11",
        "-pedantic-errors",
        "-O3",
        "-Wall",
        "-Werror",
        "client.c",
        "header.o",
        "-o",
        "client",
    ]));
    success(&mut Command::new(dir.0.join("client")));
}
