#[path = "support/slices.rs"]
mod support;
use support::{check, trapped};
use xeno::compile;

const TYPES: [(&str, &str, u32); 8] = [
    ("u8", "255", 1),
    ("i8", "-128", 1),
    ("u16", "65535", 2),
    ("i16", "-32768", 2),
    ("i32", "-2147483648", 4),
    ("u32", "4294967295", 4),
    ("u64", "0xffff_ffff_ffff_ffff", 8),
    ("i64", "-1", 8),
];

const BYTE: &str = "
fn change(v:&mut Vec<u8>, n:u8) {
    let x=vec::get(v,0);
    vec::set(v,0,n);
    vec::push(v,x);
    return;
}
fn make(value:u8)->Vec<u8> {
    let mut buf:Vec<u8>=vec::new(u8);
    vec::push(&mut buf,value);
    return buf;
}
fn main()->i64 {
    let mut v=make(u8(255));
    change(&mut v,u8(42));
    let mut moved=v;
    let last:u8=vec::pop(&mut moved);
    assert last==u8(255) && vec::len(&moved)==1;
    let first:u8=vec::get(&moved,0);
    return i64(first);
}";

#[test]
fn bytes_keep_their_type_across_mutation_moves_and_returns() {
    check(BYTE, b"42\n");
}

#[test]
fn vector_proofs_track_the_element_width_and_keep_the_length_in_i64() {
    let src = "fn fresh(value:u8) -> Vec<u8>
       ensures vec::len(&result)==1;
       ensures vec::get(&result,0)==value;
       { let mut v=vec::new(u8); vec::push(&mut v,value); return v; }
    fn swap(v:&mut Vec<u8>, i:i64, value:u8)->u8
       requires 0<=i && i<vec::len(v);
       modifies v[i..i+1];
       ensures result==old(vec::get(v,i));
       ensures vec::len(v)==old(vec::len(v));
       ensures vec::get(v,i)==value;
       { let b=vec::get(v,i); vec::set(v,i,value); return b; }
    fn main()->i64 ensures result==42; {
        let mut v=fresh(u8(42));
        vec::push(&mut v,u8(255));
        let old_value=swap(&mut v,0,u8(1));
        assert vec::pop(&mut v)==u8(255);
        assert vec::get(&v,0)==u8(1);
        return i64(old_value);
    }";
    let proof = compile(src).unwrap().verify_total().unwrap();
    assert!(proof.uses_sequences);
    for bad in [
        src.replace("result==42", "result==43"),
        src.replace("i..i+1", "i..i"),
        src.replace("v,0)==u8(1)", "v,0)==u8(2)"),
    ] {
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(
            ["postcondition", "modifies", "assertion"]
                .iter()
                .any(|msg| err.message.contains(msg)),
            "{err:?}"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn optimized_vector_growth_requests_element_bytes_and_releases_the_last_buffer() {
    use std::{fs, process::Command};
    let mut src = String::new();
    let mut checks = String::new();
    for (ty, value, width) in TYPES {
        src.push_str(&format!(
            r#"
        pub extern "C" fn v_{ty}(n:i64)->{ty} {{
            let mut v=vec::new({ty});
            let mut i=0;
            while i<n {{ vec::push(&mut v,{ty}(i & 127)); i=i+1; }}
            vec::push(&mut v,{ty}({value}));
            let t=vec::pop(&mut v);
            while i>0 {{
                i=i-1;
                assert vec::get(&v,i)=={ty}(i & 127);
            }}
            vec::set(&mut v,0,t);
            assert vec::get(&v,1)=={ty}(1) && vec::get(&v,0)==t;
            return t;
        }}"#
        ));
        let expected = if ty == "u64" { "UINT64_MAX" } else { value };
        checks.push_str(&format!(
            r#"
            peak=0; moves=0;
            if (v_{ty}(1025) != {expected} || !released || peak!=2048*{width} || moves<2) {{
                fprintf(stderr,"{ty} peak=%zu released=%d moves=%d\n",peak,released,moves); return 1;
            }}"#
        ));
    }
    let code = compile(&src)
        .unwrap()
        .emit_c(xeno::NativeTarget::Object)
        .unwrap();
    let probe = format!(
        r#"
        #include <stdlib.h>
        #include <string.h>
        static size_t peak;
        static void *last;
        static int released, moves;
        static void *measured_realloc(void *old,size_t n) {{
            if (old!=last || n<=peak) abort();
            void *next=malloc(n);
            if (!next) abort();
            if (old) {{
                memcpy(next, old, peak);
                free(old);
                ++moves;
            }}
            peak=n;
            released=0;
            return last=next;
        }}
        static void measured_free(void *p) {{
            if (p && p==last) {{ released=1; last=NULL; }}
            free(p);
        }}
        #define realloc measured_realloc
        #define free measured_free
        {code}
        int main(void) {{ {checks} return 0; }}
    "#
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("probe.c"), probe).unwrap();
    let build = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
        .current_dir(dir.path())
        .args([
            "-std=c11",
            "-pedantic-errors",
            "-O3",
            "probe.c",
            "-o",
            "probe",
        ])
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let out = Command::new(dir.path().join("probe")).output().unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_growth_stores_a_million_bytes_under_a_four_megabyte_address_limit() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};
    let src = "fn main()->i64 {
        let mut v=vec::new(u8);
        let mut i=0;
        while i<1000000 {vec::push(&mut v,u8(i & 255));i=i+1;}
        let mut sum=0;
        while vec::len(&v)>0 {sum=sum+i64(vec::pop(&mut v));}
        return sum;
    }";
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("test");
    fs::write(&exe, compile(src).unwrap().emit_elf().unwrap()).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let out = Command::new("prlimit")
        .args(["--as=4194304", "--"])
        .arg(exe)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"127493856\n");
}

#[test]
fn every_element_width_survives_growth_indexed_updates_and_reverse_iteration() {
    for (ty, value, _) in TYPES {
        let src = format!(
            "
        fn grow(v:&mut Vec<{ty}>, k:{ty}) {{
            let mut i=0;
            while i<8193 {{ vec::push(v,k); i=i+1; }}
            return;
        }}
        fn read(v:&Vec<{ty}>,i:i64)->{ty} {{return vec::get(v,i);}}
        fn test(v:&mut Vec<{ty}>, k:{ty})->i64 {{
            vec::push(v,k);
            grow(v,k);
            let n=vec::len(v);
            assert n==8194;
            vec::set(v,0,{ty}(42));
            vec::set(v,n-2,{ty}(17));
            assert read(v,n-1)==k && read(v,n-3)==k;
            assert vec::pop(v)==k;
            assert vec::pop(v)=={ty}(17);
            let mut count=0;
            while vec::len(v)>1 {{assert vec::pop(v)==k;count=count+1;}}
            assert count==8191 && vec::len(v)==1;
            return i64(vec::pop(v));
        }}
        fn main()->i64 {{
            let mut v=vec::new({ty});
            let k={ty}({value});
            let ans=test(&mut v,k);
            let mut i=0;
            while i<8195 {{ vec::push(&mut v,{ty}(i & 127)); i=i+1; }}
            let mut moved=vec::new({ty});
            vec::push(&mut moved,k);
            moved=v;
            while vec::len(&moved)>0 {{
                i=i-1;
                assert vec::pop(&mut moved)=={ty}(i & 127);
            }}
            assert i==0;
            return ans;
        }}"
        );
        check(&src, b"42\n");
    }
}

#[test]
fn vector_element_types_and_access_rights_are_invariant() {
    for (statement, why) in [
        ("vec::push(&mut v,1);", "expected u8, found i64"),
        ("vec::set(&mut v,0,i8(1));", "expected u8, found i8"),
        ("let x:i64=vec::pop(&mut v);", "expected i64, found u8"),
        ("let wrong:Vec<u16>=v;", "expected Vec<u16>, found Vec<u8>"),
        ("read(&v);", "expected &Vec<i8>, found &Vec<u8>"),
        ("read(&mut v);", "expected &Vec<i8>, found &mut Vec<u8>"),
        ("bad(&mut v);", "expected &mut Vec<u16>, found &mut Vec<u8>"),
        ("vec::push(&v,u8(1));", "expected &mut Vec<u8>"),
        ("let a=v;let n=vec::len(&v);", "moved"),
        ("mix(&mut v,&v);", "conflicting borrow"),
        ("vec::push(&mut v,vec::get(&v,0));", "conflicting borrow"),
    ] {
        let src = format!(
            "fn read(a:&Vec<i8>){{return;}} fn bad(a:&mut Vec<u16>){{return;}}
            fn mix(a:&mut Vec<u8>,b:&Vec<u8>){{return;}}
            fn main(){{let mut v=vec::new(u8);{statement}return;}}"
        );
        let err = compile(&src).unwrap_err();
        assert!(err.message.contains(why), "{statement}: {err:?}");
    }
}

#[test]
fn empty_and_out_of_bounds_operations_keep_the_effect_order_and_location() {
    for (operation, why, output) in [
        ("let n=vec::pop(&mut v);", "cannot pop an empty vector", "A"),
        (
            "let n=vec::get(&v,4294967296);",
            "vector index out of bounds",
            "A",
        ),
        (
            "vec::set(&mut v,-1,mark());",
            "vector index out of bounds",
            "AB",
        ),
    ] {
        let src = format!(
            "fn mark()->i16{{io::write(66);return i16(-3);}}
            fn main(){{let mut v=vec::new(i16); io::write(65); {operation} return;}}"
        );
        trapped(&src, src.rfind("vec::").unwrap(), why, output.as_bytes());
    }
}

#[test]
fn constructing_a_vector_takes_an_integer_type_without_evaluating_an_argument() {
    for source in [
        "fn f(a:&Vec<bool>){return;}",
        "fn main(){let v=vec::new(bool);return;}",
        "fn main(){let v=vec::new(Vec<i64>);return;}",
        "fn main(){let v=vec::new(io::read());return;}",
    ] {
        let err = compile(source).unwrap_err();
        assert!(
            err.message.contains("integer vector element type"),
            "{source}: {err:?}"
        );
    }
    check(
        "fn main()->i64 {let mut w:Vec<i64>=vec::new(); let mut q=vec::new(u8,);
        vec::push(&mut q,u8(42));vec::push(&mut w,i64(vec::pop(&mut q)));return vec::pop(&mut w);}",
        b"42\n",
    );
}

#[test]
fn failure_witnesses_use_the_signedness_and_bit_width_of_each_element() {
    let src = include_str!("../examples/verified/owned_bytes.xeno");
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
    for (ty, value, _) in TYPES {
        let get = format!("vec::get(v,0)=={ty}({value})");
        let src = format!(
            "fn edit(v:&mut Vec<{ty}>)
            requires vec::len(v)>0;
            requires {get};
            modifies v[0..1];
            ensures vec::len(v)==old(vec::len(v));
            ensures {get};
            {{ let x=vec::get(v,0);vec::set(v,0,x);return; }}"
        );
        compile(&src).unwrap().verify_total().unwrap();
        let bad = src.replace("vec::set(v,0,x)", &format!("vec::set(v,0,{ty}(0))"));
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        let expected = if ty == "u64" {
            "18446744073709551615"
        } else {
            value
        };
        assert!(
            err.message.contains(&format!("v[0]={expected}")),
            "{ty}: {err:?}"
        );
    }
}
