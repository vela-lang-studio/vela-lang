use super::{Command, Driver, child, fs};
use xeno::NativeTarget;

fn run(cmd: &mut Command) -> String {
    let out = child::output(cmd);
    assert!(out.status.success(), "{cmd:?} {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn library(d: &Driver, cc: &str, file: &str, code: &str, options: &[&str]) {
    fs::write(d.path("library.c"), code).unwrap();
    run(Command::new(cc)
        .current_dir(d.0.path())
        .args(["-fPIC", "-shared", "library.c", "-o", file])
        .args(options));
}

#[test]
fn a_moved_shared_library_can_call_back_into_the_xeno_application() {
    let d = Driver::new();
    let app = xeno::compile(concat!(
        include_str!("../../examples/ffi/math.xeno"),
        include_str!("../../examples/ffi/use_host.xeno")
    ))
    .unwrap();
    fs::write(
        d.path("app.c"),
        app.emit_c(NativeTarget::Executable).unwrap(),
    )
    .unwrap();
    let lib = "bundle/lib, x=1/lib host.so.3.4";
    let host = "long v_add(long,long); long c_add(long x,long y){return v_add(x,y);}";
    for (cc, ld) in [
        ("/usr/bin/gcc", "/usr/bin/clang"),
        ("/usr/bin/clang", "/usr/bin/gcc"),
    ] {
        for dir in ["bundle/lib, x=1", "bundle/bin"] {
            fs::create_dir_all(d.path(dir)).unwrap();
        }
        library(&d, cc, lib, host, &[]);
        d.success(&[ld, "compile", "app.c", "bundle/app.o"]);
        d.success(&[
            ld,
            "dynamic",
            "bundle/app.o",
            "bundle/bin/app",
            d.path(lib).to_str().unwrap(),
        ]);
        let info = run(Command::new("readelf")
            .arg("-dW")
            .arg(d.path("bundle/bin/app")));
        assert!(
            info.contains("(NEEDED)") && info.contains("[lib host.so.3.4]"),
            "{info}"
        );
        assert!(
            info.contains("(RUNPATH)") && info.contains("[$ORIGIN/../lib, x=1]"),
            "{info}"
        );
        fs::rename(d.path("bundle"), d.path("moved")).unwrap();
        assert_eq!(
            run(Command::new(d.path("moved/bin/app"))
                .env_clear()
                .current_dir("/")),
            "42\n"
        );
        fs::remove_file(d.path("moved/lib, x=1/lib host.so.3.4")).unwrap();
        let missing = child::output(
            Command::new(d.path("moved/bin/app"))
                .env_clear()
                .current_dir("/"),
        );
        assert_eq!(missing.status.code(), Some(127), "{missing:?}");
        assert!(
            String::from_utf8_lossy(&missing.stderr).contains("lib host.so.3.4"),
            "{missing:?}"
        );
        fs::remove_dir_all(d.path("moved")).unwrap();
    }
}

#[test]
fn conflicting_library_names_and_visible_definitions_are_rejected_before_invoking_cc() {
    let d = Driver::new();
    let one = d.path("libone.so");
    let two = d.path("libtwo.so");
    library(
        &d,
        "gcc",
        "libone.so",
        "int counter __attribute__((weak)); int foo(void){return 1;}",
        &["-Wl,-soname,libone.so"],
    );
    library(&d, "clang", "libtwo.so", "int counter=1;", &[]);
    let reject = |other: &std::path::Path, reason: &str| {
        d.reject(
            &[
                "/usr/bin/false",
                "dynamic",
                "library.c",
                "out",
                one.to_str().unwrap(),
                other.to_str().unwrap(),
            ],
            reason,
        );
    };
    reject(&one, "conflicting shared library 'libone.so'");
    reject(&two, "conflicting dynamic symbol 'counter'");
    library(&d, "clang", "libtwo.so", "int foo(void){return 2;}", &[]);
    reject(&two, "conflicting dynamic symbol 'foo'");
    fs::copy(&one, &two).unwrap();
    reject(&two, "SONAME");
}

#[test]
fn a_linked_program_cannot_shadow_a_library_definition() {
    let d = Driver::new();
    let lib = d.path("libanswer.so");
    library(
        &d,
        "cc",
        "libanswer.so",
        "int answer(void){return 42;}",
        &[],
    );
    fs::write(
        d.path("app.c"),
        "int answer(void){return 43;} int main(void){return 0;}",
    )
    .unwrap();
    d.success(&["", "compile", "app.c", "app.o"]);
    d.reject(
        &["", "dynamic", "app.o", "app", lib.to_str().unwrap()],
        "conflicting dynamic symbol 'answer'",
    );
}

fn raw_image(d: &Driver, args: &[&str]) -> Vec<u8> {
    fs::write(d.path("main.c"), "int main(void){return 0;}").unwrap();
    run(Command::new("gcc")
        .current_dir(d.0.path())
        .args(["main.c", "-o", "raw", "-Wl,--no-as-needed"])
        .args(args));
    fs::read(d.path("raw")).unwrap()
}

#[test]
fn a_linker_cannot_drop_a_requested_library_or_change_its_runtime_path() {
    let d = Driver::new();
    let lib = d.path("libone.so");
    let named = lib.to_str().unwrap();
    library(
        &d,
        "gcc",
        "libone.so",
        "int inc(int n){return n+1;}",
        &["-Wl,-soname,libone.so"],
    );
    let inspect = ["", "inspect", "raw", "checked", named];
    let path = "-Wl,-rpath,$ORIGIN";
    for (args, reason) in [
        (&[path][..], "missing shared library dependency"),
        (&[named], "missing shared library RUNPATH"),
        (
            &[named, "-Wl,-rpath,$ORIGIN/elsewhere"],
            "unexpected shared library RUNPATH",
        ),
        (&[named, path, "-Wl,--disable-new-dtags"], "RPATH"),
        (&[named, path, "-Wl,-soname,other.so"], "SONAME"),
    ] {
        raw_image(&d, args);
        d.reject(&inspect, reason);
    }
    let image = raw_image(&d, &[named, path]);
    d.success(&inspect);
    assert_eq!(image, fs::read(d.path("checked")).unwrap());
}

#[test]
fn versioned_imports_must_still_name_the_same_dependency_after_linking() {
    let d = Driver::new();
    fs::write(
        d.path("exports.map"),
        "XENO_1 { global: answer; local: *; };",
    )
    .unwrap();
    fs::write(
        d.path("app.c"),
        "int answer(void); int main(void){return answer()!=42;}",
    )
    .unwrap();
    d.success(&["", "compile", "app.c", "app.o"]);
    let name = "libversion.so.1";
    let lib = d.path(name);
    let program = ["", "dynamic", "app.o", "app", lib.to_str().unwrap()];
    let code = "int answer(void){return 42;}";
    let script = "-Wl,--version-script=exports.map";
    library(&d, "gcc", name, code, &[script]);
    d.reject(&program, "versioned shared library requires SONAME");
    library(
        &d,
        "gcc",
        name,
        code,
        &[script, "-Wl,-soname,libversion.so.1"],
    );
    d.success(&program);
    run(Command::new(d.path("app")).env_clear().current_dir("/"));
}

fn word(bytes: &[u8], at: usize) -> usize {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize
}

fn section(image: &[u8], kind: u8) -> usize {
    let start = word(image, 40);
    let n = u16::from_le_bytes(image[60..62].try_into().unwrap()) as usize;
    (start..start + n * 64)
        .step_by(64)
        .find(|i| image[i + 4..i + 8] == [kind, 0, 0, 0])
        .unwrap()
}

fn program_header(image: &[u8], kind: usize) -> usize {
    let phdr = word(image, 32);
    (phdr..phdr + 56 * (word(image, 56) & 0xffff))
        .step_by(56)
        .find(|p| word(image, *p) & 0xffffffff == kind)
        .unwrap()
}

fn tag(image: &[u8], kind: usize) -> usize {
    let dynamic = section(image, 6);
    let start = word(image, dynamic + 24);
    (start..start + word(image, dynamic + 32))
        .step_by(16)
        .find(|i| word(image, *i) == kind)
        .unwrap()
}

#[test]
fn only_the_offset_of_the_unversioned_needed_string_may_change() {
    let d = Driver::new();
    let name = "libkeep.so";
    let lib = d.path(name);
    let input = lib.to_str().unwrap();
    library(&d, "gcc", name, "int keep(void){return 1;}", &[]);
    let inspect = ["", "inspect", "raw", "checked", input];
    fs::create_dir(d.path("other")).unwrap();
    let shadow = d.path("other/libkeep.so");
    fs::copy(&lib, &shadow).unwrap();
    raw_image(&d, &[shadow.to_str().unwrap(), "-Wl,-rpath,$ORIGIN"]);
    d.reject(&inspect, "unexpected shared library path");
    raw_image(&d, &[input, "-Wl,-rpath,$ORIGIN", "-lm"]);
    d.reject(&inspect, "unexpected shared library dependency");
    let original = raw_image(&d, &[input, "-Wl,-rpath,$ORIGIN"]);
    let slot = tag(&original, 1) + 8;
    let mut broken = original.clone();
    let symbols = section(&original, 2);
    broken[symbols + 24..symbols + 32].copy_from_slice(&(slot as u64).to_le_bytes());
    fs::write(d.path("raw"), broken).unwrap();
    d.reject(&inspect, "overlapping ELF dynamic table");
    fs::write(d.path("raw"), &original).unwrap();
    d.success(&inspect);
    let fixed = fs::read(d.path("checked")).unwrap();
    assert_eq!(
        word(&fixed, slot),
        word(&original, slot) + input.len() - name.len()
    );
    assert_eq!(&fixed[..slot], &original[..slot]);
    assert_eq!(&fixed[slot + 8..], &original[slot + 8..]);
    run(Command::new(d.path("checked")).env_clear().current_dir("/"));
}

#[test]
fn a_fixed_address_program_can_export_a_callback_to_a_shared_library() {
    let d = Driver::new();
    let lib = d.path("libback.so");
    library(
        &d,
        "gcc",
        "libback.so",
        "int back(void); int test(void){return back();}",
        &[],
    );
    fs::write(
        d.path("app.c"),
        "int back(void){return 42;} int test(void); int main(void){return test()!=42;}",
    )
    .unwrap();
    run(Command::new("gcc")
        .current_dir(d.0.path())
        .args(["-no-pie", "app.c", "-Wl,-rpath,$ORIGIN", "-o", "raw"])
        .arg(&lib));
    let inspect = ["", "inspect", "raw", "app", lib.to_str().unwrap()];
    let raw = fs::read(d.path("raw")).unwrap();
    let mut missing = raw.clone();
    let interp = program_header(&raw, 3);
    missing[interp..interp + 4].fill(0);
    fs::write(d.path("raw"), missing).unwrap();
    d.reject(&inspect, "missing ELF interpreter");
    fs::write(d.path("raw"), raw).unwrap();
    d.success(&inspect);
    run(Command::new(d.path("app")).env_clear().current_dir("/"));
}

#[test]
fn only_explicit_libraries_participate_even_with_multiple_versions_and_search_directories() {
    let d = Driver::new();
    for dir in ["first", "last"] {
        fs::create_dir(d.path(dir)).unwrap();
        fs::write(
            d.path(&format!("{dir}/libc.so")),
            "must not replace the system linker script",
        )
        .unwrap();
    }
    let api = d.path("first/libapi.so.1");
    let plain = d.path("last/unused.so");
    let extra = d.path("first/libextra.so.2");
    fs::write(d.path("versions.map"), "OLD {}; CURRENT {} OLD;").unwrap();
    library(
        &d,
        "gcc",
        "first/libapi.so.1",
        r#"
        int old_api(void){return 43;}
        int current_api(void){return 42;}
        __asm__(".symver old_api,api@OLD");
        __asm__(".symver current_api,api@@CURRENT");
    "#,
        &[
            "-Wl,-soname,libapi.so.1",
            "-Wl,--version-script=versions.map",
        ],
    );
    library(
        &d,
        "gcc",
        "last/unused.so",
        "int other(void){return 0;}",
        &[],
    );
    library(
        &d,
        "clang",
        "first/libextra.so.2",
        "int extra(void){return 0;}",
        &[],
    );
    fs::write(
        d.path("app.c"),
        "int api(void); int main(void){return api()!=42;}",
    )
    .unwrap();
    d.success(&["", "compile", "app.c", "app.o"]);
    for cc in ["/usr/bin/clang", "/usr/bin/gcc"] {
        d.success(&[
            cc,
            "dynamic",
            "app.o",
            "app",
            api.to_str().unwrap(),
            plain.to_str().unwrap(),
            extra.to_str().unwrap(),
        ]);
        let info = run(Command::new("readelf").arg("-dW").arg(d.path("app")));
        for item in [
            "[libapi.so.1]",
            "[unused.so]",
            "[libextra.so.2]",
            "[$ORIGIN/first:$ORIGIN/last]",
        ] {
            assert!(info.contains(item), "{info}");
        }
        run(Command::new(d.path("app")).env_clear().current_dir("/"));
        fs::remove_file(d.path("app")).unwrap();
    }
}

#[test]
fn the_loader_and_section_tables_must_describe_the_same_dynamic_bytes() {
    let d = Driver::new();
    let lib = d.path("libmisplaced.so");
    let input = lib.to_str().unwrap();
    library(
        &d,
        "gcc",
        "libmisplaced.so",
        "int test(void){return 0;}",
        &[],
    );
    let original = raw_image(&d, &[input, "-Wl,-rpath,$ORIGIN"]);
    let symbols = section(&original, 11);
    let names = word(&original, 40) + 64 * (word(&original, symbols + 40) & 0xffffffff);
    let dynamic = program_header(&original, 2);
    let inspect = ["", "inspect", "raw", "checked", input];
    for (offset, reason) in [
        (dynamic + 16, "invalid ELF dynamic segment"),
        (names + 24, "unmapped ELF dynamic section"),
        (symbols + 24, "unmapped ELF dynamic section"),
        (tag(&original, 10), "incomplete ELF dynamic table"),
        (tag(&original, 11), "incomplete ELF dynamic table"),
    ] {
        let mut broken = original.clone();
        broken[offset] = broken[offset].wrapping_add(64);
        fs::write(d.path("raw"), broken).unwrap();
        d.reject(&inspect, reason);
    }
}
