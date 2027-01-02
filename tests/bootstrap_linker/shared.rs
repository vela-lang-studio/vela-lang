use super::{Command, Session, cc, fs, ok};

#[test]
fn a_native_shared_library_exports_only_its_c_entry_and_loads_in_a_moved_bundle() {
    let s = Session::bootstrap();
    s.xeno_object("math.o", include_str!("../../examples/ffi/math.xeno"));
    fs::create_dir(s.path("bundle")).unwrap();
    let built = s.link_image("shared", "bundle/libanswer.so.1", &["math.o"]);
    assert!(built.status.success(), "{built:?}");
    let lib = s.path("bundle/libanswer.so.1");
    let dynamic = String::from_utf8(ok(Command::new("readelf").arg("-dW").arg(&lib))).unwrap();
    assert!(
        dynamic.contains("SONAME") && dynamic.contains("[libanswer.so.1]"),
        "{dynamic}"
    );
    assert!(
        !dynamic.contains("NEEDED") && !dynamic.contains("TEXTREL"),
        "{dynamic}"
    );
    let symbols = String::from_utf8(ok(Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(&lib)))
    .unwrap();
    assert_eq!(symbols.lines().count(), 1, "{symbols}");
    assert!(symbols.contains(" T v_add"), "{symbols}");
    fs::write(
        s.path("caller.c"),
        r#"
        #include <stdint.h>
        int64_t v_add(int64_t,int64_t);
        int main(void){return v_add(20,22)!=42;}
    "#,
    )
    .unwrap();
    ok(cc().current_dir(s.0.path()).args([
        "caller.c",
        "bundle/libanswer.so.1",
        "-Wl,-rpath,$ORIGIN",
        "-o",
        "bundle/caller",
    ]));
    fs::rename(s.path("bundle"), s.path("moved")).unwrap();
    ok(Command::new(s.path("moved/caller")).env_clear());
}

#[test]
fn shared_symbol_lookup_handles_collisions_hidden_helpers_and_direct_internal_calls() {
    use std::fmt::Write;
    let s = Session::bootstrap();
    let mut source = String::from(
        r#"
        extern "C" fn local_step(n:i64)->i64;
        extern "C" fn adjust(n:i64)->i64;
        pub extern "C" fn compute(n:i64)->i64{return adjust(local_step(n));}
    "#,
    );
    for n in 0..47 {
        writeln!(
            source,
            r#"pub extern "C" fn call_{n}(x:i64)->i64{{return x+{n};}}"#
        )
        .unwrap();
    }
    s.xeno_object("calls.o", &source);
    s.c_object(
        "helpers.o",
        r#"
        #include <stdint.h>
        __attribute__((visibility("hidden"))) int64_t local_step(int64_t n){return n+1;}
        int64_t adjust(int64_t n){return n+1;}
    "#,
    );
    for name in ["lib:bad.so", "lib$bad.so", "bad\nname.so"] {
        let failed = s.link_image("shared", name, &["calls.o", "helpers.o"]);
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(String::from_utf8_lossy(&failed.stdout).contains("invalid shared library name"));
        assert!(!s.path(name).exists());
    }
    let linked = s.link_image("shared", "libcalls.so", &["calls.o", "helpers.o"]);
    assert!(linked.status.success(), "{linked:?}");
    fs::write(
        s.path("load.c"),
        r#"
        #include <dlfcn.h>
        #include <stdio.h>
        #include <stdint.h>
        int64_t adjust(int64_t n){return n-1;}
        typedef int64_t (*call)(int64_t);
        int main(void) {
            void *lib=dlopen("./libcalls.so",RTLD_NOW|RTLD_LOCAL);
            if(!lib) return 1;
            if(dlsym(lib,"local_step")) return 2;
            call first=(call)dlsym(lib,"compute");
            if(!first || first(40)!=42) return 3;
            for(int n=0;n<47;n++) {
                char name[32];
                snprintf(name,sizeof name,"call_%d",n);
                call f=(call)dlsym(lib,name);
                if(!f || f(42-n)!=42) return 4;
            }
            return dlclose(lib);
        }
    "#,
    )
    .unwrap();
    ok(cc()
        .current_dir(s.0.path())
        .args(["load.c", "-rdynamic", "-ldl", "-o", "load"]));
    ok(Command::new(s.path("load"))
        .current_dir(s.0.path())
        .env_clear());
}

#[test]
fn the_linux_loader_binds_an_application_to_a_named_xeno_shared_library() {
    let s = Session::bootstrap();
    s.xeno_object("math.o", include_str!("../../examples/ffi/math.xeno"));
    s.xeno_object(
        "app.o",
        r#"
        extern "C" fn v_add(x:i64,y:i64)->i64;
        fn main()->i64 {
            let first=env::arg(0);
            return v_add(i64(vec::get(&first,0)),env::count());
        }
    "#,
    );
    fs::create_dir(s.path("bundle")).unwrap();
    let lib = s.link_image("shared", "bundle/libmath.so.2", &["math.o"]);
    assert!(lib.status.success(), "{lib:?}");
    let linked = s.link_image("exe", "bundle/app", &["app.o", "bundle/libmath.so.2"]);
    assert!(linked.status.success(), "{linked:?}");
    let app = s.path("bundle/app");
    let tags = String::from_utf8(ok(Command::new("readelf").args(["-ldWr"]).arg(&app))).unwrap();
    for keyword in [
        "INTERP",
        "NEEDED",
        "[libmath.so.2]",
        "RUNPATH",
        "[$ORIGIN]",
        "GNU_RELRO",
        "R_X86_64_GLOB_DAT",
    ] {
        assert!(tags.contains(keyword), "{keyword}: {tags}");
    }
    assert!(!tags.contains("TEXTREL") && !tags.contains("RWE"), "{tags}");
    fs::rename(s.path("bundle"), s.path("deployed")).unwrap();
    let run = ok(Command::new(s.path("deployed/app"))
        .env_clear()
        .args(["(", "second"]));
    assert_eq!(run, b"42\n");
}

#[test]
fn a_relocated_application_loads_a_shared_xeno_wrapper_over_an_anonymous_c_library() {
    let s = Session::bootstrap();
    for dir in ["bundle/bin", "bundle/modules", "bundle/host libs,1"] {
        fs::create_dir_all(s.path(dir)).unwrap();
    }
    ok(cc()
        .args(["-O2", "-fPIC", "-shared", "examples/ffi/host.c", "-o"])
        .arg(s.path("bundle/host libs,1/libhost.so")));
    s.xeno_object(
        "bridge.o",
        r#"
        extern "C" fn c_add(a:i64,b:i64)->i64;
        pub extern "C" fn adjust(x:i64)->i64{return c_add(x,2);}
    "#,
    );
    s.xeno_object(
        "app.o",
        r#"extern "C" fn adjust(x:i64)->i64; fn main()->i64{return adjust(40);}"#,
    );
    let lib = "bundle/modules/libbridge.so.1";
    let host = "bundle/host libs,1/libhost.so";
    let app = "bundle/bin/app";
    let bridge = s.link_image("shared", lib, &["bridge.o", host]);
    assert!(bridge.status.success(), "{bridge:?}");
    let built = s.link_image("exe", app, &["app.o", lib]);
    assert!(built.status.success(), "{built:?}");
    for (file, dir) in [(app, "modules"), (lib, "host libs,1")] {
        let tags =
            String::from_utf8(ok(Command::new("readelf").args(["-dW"]).arg(s.path(file)))).unwrap();
        assert!(tags.contains(&format!("[$ORIGIN/../{dir}]")), "{tags}");
        assert!(
            !tags.contains("bundle/") && !tags.contains("TEXTREL"),
            "{tags}"
        );
    }
    fs::rename(s.path("bundle"), s.path("moved")).unwrap();
    let run = ok(Command::new(s.path("moved/bin/app")).env_clear());
    assert_eq!(run, b"42\n");
    fs::write(
        s.path("caller.c"),
        "#include <stdint.h>\nint64_t adjust(int64_t);int main(void){return adjust(40)!=42;}",
    )
    .unwrap();
    ok(cc().current_dir(s.0.path()).args([
        "caller.c",
        "moved/modules/libbridge.so.1",
        "-Wl,-rpath,$ORIGIN/../modules",
        "-o",
        "moved/bin/client",
    ]));
    ok(Command::new(s.path("moved/bin/client")).env_clear());
}

#[test]
fn absolute_input_names_preserve_raw_path_bytes_and_cannot_escape_the_root() {
    use std::os::unix::ffi::OsStrExt;
    let s = Session::bootstrap();
    s.install_entry(
        "absolute",
        r#"
    fn main() {
        let cwd=env::arg(0);
        let mut i=1;
        while i<env::count() {
            let path=env::arg(i);
            let name=link_absolute(&cwd,&path);
            let mut j=0;
            while j<vec::len(&name) {
                io::write(i64(vec::get(&name,j)));
                j=j+1;
            }
            io::write(0);
            i=i+1;
        }
        return;
    }"#,
    );
    let actual = ok(Command::new(s.path("absolute"))
        .env_clear()
        .args([
            "/work/bundle/bin",
            "../one/./libA.so",
            "/a//b/../../../../c",
            "./app",
            "../../../..",
            "/",
        ])
        .arg(std::ffi::OsStr::from_bytes(b"../path\xff/libA.so")));
    assert_eq!(actual,b"/work/bundle/one/libA.so\0/c\0/work/bundle/bin/app\0/\0/\0/work/bundle/path\xff/libA.so\0");
}

#[test]
fn shadow_candidates_use_the_first_occurrence_of_each_library_directory() {
    let s = Session::bootstrap();
    s.install_entry(
        "shadows",
        r#"
    fn main() {
        let cwd=env::arg(0);
        let mut files=vec::new(u8);
        let empty=vec::new(u8);
        let mut i=1;
        while i<env::count() {
            let path=env::arg(i);
            let name=link_absolute(&cwd,&path);
            link_add(&mut files,&name,&empty);
            i=i+1;
        }
        let check=link_shadows(&files);
        let mut j=0;
        while j<vec::len(&check) {
            io::write(i64(vec::get(&check,j)));
            j=j+1;
        }
        return;
    }"#,
    );
    let run = |args: &[&str]| {
        ok(Command::new(s.path("shadows"))
            .env_clear()
            .arg("/work/bundle/bin")
            .args(args))
    };
    let checks = run(&[
        "entry.o",
        "../one/libA.so",
        "../ignore/archive.a",
        "../two/libB.so",
        "/work/bundle/./two//libC.so",
        "../one/libD.so",
        "../three/../three/libE.so.2.11",
        "../two/other.o",
    ]);
    assert_eq!(checks,b"/work/bundle/one/libB.so\0/work/bundle/one/libC.so\0/work/bundle/one/libE.so.2.11\0/work/bundle/two/libE.so.2.11\0");
    assert!(run(&["libA.so", "./libB.so.1", "../other/obj.o"]).is_empty());
    assert_eq!(run(&["/x.so", "/lib/y.so"]), b"/y.so\0");
}

#[test]
fn position_independent_applications_are_not_shared_libraries() {
    let s = Session::bootstrap();
    s.c_object("main.o", "int main(void){return 0;}");
    ok(cc()
        .current_dir(s.0.path())
        .args(["-pie", "main.o", "-o", "program.so"]));
    s.reject_image(
        "exe",
        &["main.o", "program.so"],
        "expected a shared library",
    );
}

#[test]
fn source_build_exports_only_the_programs_own_public_definitions() {
    let s = Session::bootstrap();
    s.xeno_object(
        "program.o",
        r#"
        extern "C" fn adjust(n:i64)->i64;
        pub extern "C" fn compute(n:i64)->i64{return adjust(n);}
    "#,
    );
    s.c_object(
        "helper.o",
        r#"
        long helper(long n) { return n + 1; }
        long adjust(long n) { return helper(n); }
    "#,
    );
    let archive = s.run(&["helper.o"]);
    assert!(archive.status.success(), "{archive:?}");
    fs::write(s.path("lib.a"), archive.stdout).unwrap();
    let exports = |mode: &str, dest: &str, helper: &str| {
        let result = s.link_image(mode, dest, &["program.o", helper]);
        assert!(result.status.success(), "{result:?}");
        let names = String::from_utf8(ok(Command::new("nm")
            .args(["-D", "--defined-only", "--format=just-symbols"])
            .arg(s.path(dest))))
        .unwrap();
        names
            .lines()
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let one = std::collections::BTreeSet::from(["compute".to_owned()]);
    assert_eq!(exports("build", "libbuild.so", "helper.o"), one);
    assert_eq!(exports("build", "libarchive.so", "lib.a"), one);
    assert_eq!(exports("shared", "libwhole.so", "helper.o").len(), 3);
    fs::write(
        s.path("client.c"),
        r#"
        long compute(long);
        long adjust(long n) { return n - 1; }
        long helper(long n) { return n - 1; }
        int main(void) { return compute(41)!=42; }
    "#,
    )
    .unwrap();
    ok(cc().current_dir(s.0.path()).args([
        "-rdynamic",
        "client.c",
        "libbuild.so",
        "-Wl,-rpath,$ORIGIN",
        "-o",
        "client",
    ]));
    ok(Command::new(s.path("client")).env_clear());
}

#[test]
fn visible_output_functions_cannot_shadow_a_direct_dependency() {
    let s = Session::bootstrap();
    s.c_object("a.o", "int answer(void){return 42;}");
    s.c_object("b.o", "int answer(void){return 24;}");
    s.c_object("app.o", "int main(void){return 0;}");
    for item in ["a", "b"] {
        let result = s.link_image("shared", &format!("lib{item}.so"), &[&format!("{item}.o")]);
        assert!(result.status.success(), "{result:?}");
    }
    for (kind, inputs) in [
        ("shared", &["a.o", "libb.so"][..]),
        ("build", &["a.o", "libb.so"]),
        ("exe", &["app.o", "libb.so", "liba.so"]),
    ] {
        s.reject_image(kind, inputs, "conflicting dynamic symbol 'answer'");
    }
}

#[test]
fn a_dependency_cannot_leave_strong_references_for_an_unknown_host() {
    let s = Session::bootstrap();
    s.c_object(
        "broken.o",
        "int unknown_impl(void); int dep(void) {return unknown_impl();}",
    );
    ok(cc().current_dir(s.0.path()).args([
        "-shared",
        "-nostdlib",
        "broken.o",
        "-o",
        "libbroken.so",
    ]));
    s.c_object("api.o", "int dep(void); int api(void) {return dep();}");
    s.reject_image(
        "shared",
        &["api.o", "libbroken.so"],
        "undefined symbol 'unknown_impl'",
    );
    ok(cc().current_dir(s.0.path()).args([
        "-shared",
        "broken.o",
        "-Wl,--no-as-needed",
        "-lc",
        "-o",
        "libunused.so",
    ]));
    s.reject_image(
        "shared",
        &["api.o", "libunused.so"],
        "undefined symbol 'unknown_impl'",
    );
}

#[test]
fn dependencies_use_unambiguous_sonames_and_matching_dynamic_metadata() {
    let s = Session::bootstrap();
    s.c_object("api.o", "int answer(void){return 42;}");
    s.c_object(
        "main.o",
        "int answer(void);int main(void){return answer()!=42;}",
    );
    let built = s.link_image("shared", "liba.so", &["api.o"]);
    assert!(built.status.success(), "{built:?}");
    for (path, reason) in [
        ("other.so", "SONAME"),
        ("lib:bad.so", "shared library name"),
        ("lib$origin.so", "shared library name"),
        ("liba.so.bad", "expected an object"),
    ] {
        fs::copy(s.path("liba.so"), s.path(path)).unwrap();
        s.reject_image("exe", &["main.o", path], reason);
    }
    let original = fs::read(s.path("liba.so")).unwrap();
    let word = |i: usize| u64::from_le_bytes(original[i..i + 8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(original[60..62].try_into().unwrap()) as usize;
    let dynamic = (word(40)..word(40) + count * 64)
        .step_by(64)
        .find(|i| original[i + 4] == 6)
        .unwrap();
    let tags = word(dynamic + 24);
    let end = tags + word(dynamic + 32);
    let slot = |kind| (tags..end).step_by(16).find(|i| word(*i) == kind).unwrap();
    let soname = slot(14);
    let extra = slot(4);
    let tag = original[soname..soname + 16].to_vec();
    let cases = [
        (extra, tag, "multiple SONAME tags"),
        (
            slot(5) + 8,
            vec![255; 8],
            "invalid ELF dynamic string table",
        ),
        (
            slot(6) + 8,
            vec![255; 8],
            "invalid ELF dynamic symbol table",
        ),
        (dynamic + 40, vec![0; 4], "invalid ELF dynamic string table"),
        (dynamic + 32, vec![0; 8], "invalid ELF dynamic segment"),
        (extra, 22u64.to_le_bytes().to_vec(), "text relocations"),
        (
            extra,
            [0x6fff_fffbu64.to_le_bytes(), 0x0800_0000u64.to_le_bytes()].concat(),
            "found PIE",
        ),
    ];
    for (at, bytes, reason) in cases {
        let mut edited = original.clone();
        edited[at..at + bytes.len()].copy_from_slice(&bytes);
        fs::write(s.path("liba.so"), edited).unwrap();
        s.reject_image("exe", &["main.o", "liba.so"], reason);
    }
}

#[test]
fn repeated_library_basenames_are_reported_before_symbol_conflicts() {
    let s = Session::bootstrap();
    s.c_object("main.o", "int main(void){return 0;}");
    s.c_object("a.o", "int one(void){return 1;}");
    for dir in ["a", "b"] {
        fs::create_dir(s.path(dir)).unwrap();
        let result = s.link_image("shared", &format!("{dir}/libone.so"), &["a.o"]);
        assert!(result.status.success(), "{result:?}");
    }
    s.reject_image(
        "exe",
        &["main.o", "a/libone.so", "b/libone.so"],
        "conflicting shared library 'libone.so'",
    );
}
