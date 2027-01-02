#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{
    fs,
    process::{Command, Output},
};
use vela::{NativeTarget, compile};

fn link(src: &str, target: NativeTarget, client: &str) -> tempfile::TempDir {
    let program = compile(src).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let object = path.join("unit.o");
    program.build_native(target, &object, &[]).unwrap();
    if target == NativeTarget::Freestanding {
        let nm = Command::new("nm").arg("-u").arg(&object).output().unwrap();
        assert!(nm.status.success() && nm.stdout.is_empty(), "{nm:?}");
    }
    let header = program.c_header();
    assert!(
        !header.contains("struct vela_rt_slice") && !header.contains("struct vela_rt_mut_slice"),
        "{header}"
    );
    fs::write(path.join("unit.h"), header).unwrap();
    fs::write(
        path.join("client.c"),
        format!("#include \"unit.h\"\n{client}"),
    )
    .unwrap();
    let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let build = Command::new(cc)
        .current_dir(path)
        .args([
            "-std=c11",
            "-O3",
            "-pedantic-errors",
            "-Wall",
            "-Wextra",
            "-Werror",
            "client.c",
            "unit.o",
            "-o",
            "client",
        ])
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    dir
}

fn run(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(dir.path().join("client"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_shared_parameter_expands_to_a_typed_pointer_and_element_count() {
    let src = r#"pub extern "C" fn v_at(#[ptr_len] data:&[u16], index:i64)->u16
        requires 0<=index && index<data.len();
        ensures result==data[index];
    { return data[index]; }"#;
    let program = compile(src).unwrap();
    program.verify_total().unwrap();
    let dir = link(
        src,
        NativeTarget::Freestanding,
        r#"
        int main(void) {
            uint16_t (*read_word)(const uint16_t *,size_t,int64_t)=v_at;
            const uint16_t data[]={0,42,UINT16_MAX};
            for (int i=0;i<3;i++) if (read_word(data,3,i)!=data[i]) return 1;
            return 0;
        }"#,
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn c_can_mutate_a_growing_vectors_borrowed_window_and_return_control_to_the_owner() {
    let source = fs::read_to_string("examples/ffi/vector_window.vela").unwrap();
    let client = fs::read_to_string("examples/ffi/vector_window.c").unwrap();
    let dir = link(
        &source,
        NativeTarget::Object,
        client.strip_prefix("#include \"vector_window.h\"").unwrap(),
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn a_foreign_copy_can_call_back_on_a_disjoint_subslice_and_accept_empty_input() {
    let src = include_str!("../examples/ffi/buffers.vela");
    let client = include_str!("../examples/ffi/buffers.c");
    let dir = link(
        src,
        NativeTarget::Object,
        client.strip_prefix("#include \"buffers.h\"").unwrap(),
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn entry_checks_cover_byte_ranges_before_contracts_and_accept_empty_or_adjacent_views() {
    let src = r#"
        pub extern "C" fn v_shared(#[ptr_len] a:&[u8], #[ptr_len] b:&[u8])->i64 {
            return a.len()+b.len();
        }
        pub extern "C" fn v_pair(#[ptr_len] a:&[u8], k:i64, #[ptr_len] b:&mut [u32], #[ptr_len] c:&mut [u8])->i64
            requires k==0;
        { return a.len()+b.len()+c.len(); }"#;
    let dir = link(
        src,
        NativeTarget::Object,
        r#"
        int main(int argc, char **argv) {
            uint32_t words[4] = {0};
            uint8_t *p = (uint8_t *)&words;
            if (argc == 1) {
                if (v_shared(p,12,p+4,12)!=24) return 1;
                if (v_pair(p,4,0,words+1,2,p+12,4)!=10) return 2;
                if (v_pair(p+1,0,0,words,3,p+1,0)!=3) return 3;
                if (v_pair(NULL,0,0,NULL,0,NULL,0)!=0) return 4;
                return 0;
            }
            switch (*argv[1]) {
                case 'a': v_pair(p,5,0,words+1,2,p+12,4); break;
                case 'b': v_pair(p+11,2,0,words+1,2,p,1); break;
                case 'c': v_pair(p,2,0,words+1,1,p+7,1); break;
                case 'd': v_pair(p,2,0,words+1,1,p+1,1); break;
                case 'e': v_pair(p,1,1,words+1,1,p,1); break;
                case 's': v_pair(p,1,1,words,1,NULL,0); break;
                // Linux x86-64 uses a flat address space. Neither address may be read.
                case 'f': v_pair(p,0,1,(uint32_t *)((uintptr_t)words+1),1,NULL,0); break;
                case 'g': v_pair(p,0,1,(uint32_t *)(UINTPTR_MAX-3),1,NULL,0); break;
                case 'h': v_pair(p,0,1,NULL,1,NULL,0); break;
                case 'i': v_pair(p,0,1,words,16385,NULL,0); break;
                case 'j': v_pair(p,0,1,words,SIZE_MAX,NULL,0); break;
                case 'k': v_shared(p,65537,p,0); break;
                default: return 5;
            }
            return 0;
        }"#,
    );
    let ok = run(&dir, &[]);
    assert!(ok.status.success(), "{ok:?}");
    for (case, reason) in [
        ("a", "overlapping C buffers"),
        ("b", "overlapping C buffers"),
        ("c", "overlapping C buffers"),
        ("d", "overlapping C buffers"),
        ("e", "overlapping C buffers"),
        ("s", "overlapping C buffers"),
        ("f", "misaligned C buffer"),
        ("g", "C buffer address overflow"),
        ("h", "null C buffer"),
        ("i", "C buffer too long"),
        ("j", "C buffer too long"),
        ("k", "C buffer too long"),
    ] {
        let out = run(&dir, &[case]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{case}: {out:?}");
        assert!(error.contains(reason), "{case}: {error}");
    }
}

#[test]
fn only_marked_integer_slices_in_foreign_parameters_can_cross_the_boundary() {
    for (source, why) in [
        (r#"extern "C" fn f(a:bool);"#, "#[ptr_len] slices"),
        ("fn f(#[ptr_len] a:&[u8]){return;}", "C ABI"),
        (r#"extern "C" fn f(#[ptr_len] a:u8);"#, "C ABI"),
        (r#"extern "C" fn f(#[ptr_len] a:&mut Vec<i64>);"#, "C ABI"),
        (
            r#"extern "C" fn f(#[ptr_len] a:&[u8], b:&[u8]);"#,
            "#[ptr_len]",
        ),
        (r#"extern "C" fn f(#[ptr_len] a:&[u8])->&[u8];"#, "C ABI"),
        (
            r#"pub extern "C" fn f(#[ptr_len] a:&mut [u8]){let x=a;return;}"#,
            "cannot be stored",
        ),
        (
            r#"extern "C" fn f(#[ptr_len] a:&mut [u8],#[ptr_len] b:&[u8]);
        fn main(){let mut a=[u8(0);4];f(&mut a,&a);return;}"#,
            "conflicting borrow",
        ),
        (
            r#"extern "C" fn f(#[ptr_len] a:&mut [u8]);
        fn main(){let a=[u8(0);4];f(&mut a);return;}"#,
            "mutable",
        ),
    ] {
        let err = compile(source).unwrap_err();
        assert!(err.message.contains(why), "{source}: {err:?}");
    }
    let api = compile(include_str!("../examples/ffi/buffers.vela")).unwrap();
    assert!(api.has_c_imports());
    for err in [
        api.verify_total().unwrap_err(),
        api.emit_c(NativeTarget::Freestanding).unwrap_err(),
        api.run(&mut &b""[..], &mut Vec::new()).unwrap_err(),
    ] {
        assert!(err.message.contains("C import"), "{err:?}");
    }
    for err in [api.emit_elf().unwrap_err(), api.emit_wasm().unwrap_err()] {
        assert!(err.message.contains("C ABI"), "{err:?}");
    }
}

#[test]
fn all_integer_pointer_types_and_counts_reach_the_correct_register_or_stack_slot() {
    let src = r#"pub extern "C" fn v_mix(#[ptr_len] a:&[i8], #[ptr_len] b:&[u8],
            #[ptr_len] c:&[i16], #[ptr_len] d:&[u16], #[ptr_len] e:&[i32], #[ptr_len] f:&[u32],
            #[ptr_len] g:&[i64], #[ptr_len] h:&mut [u64], v:u64)->u64 {
        assert a[a.len()-1]==i8(-1) && b[b.len()-1]==u8(255);
        assert c[c.len()-1]==i16(-2) && d[d.len()-1]==u16(0x8001);
        assert e[e.len()-1]==i32(-3) && f[f.len()-1]==u32(0xffff_ffff);
        assert g[g.len()-1]==-4;
        let before=h[h.len()-1];
        h[h.len()-1]=v;
        return before;
    }"#;
    let dir = link(
        src,
        NativeTarget::Freestanding,
        r#"
        int main(void) {
            int8_t a[]={-1}; uint8_t b[2]={[1]=255};
            int16_t c[3]={[2]=-2}; uint16_t d[4]={[3]=0x8001};
            int32_t e[5]={[4]=-3}; uint32_t f[6]={[5]=UINT32_MAX};
            int64_t g[7]={[6]=-4}; uint64_t h[8192]={[8191]=UINT64_MAX};
            if (v_mix(a,1,b,2,c,3,d,4,e,5,f,6,g,7,h,8192,42)!=UINT64_MAX) return 1;
            return h[8191]!=42 || h[8190]!=0;
        }
    "#,
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn empty_foreign_views_allow_null_through_explicit_zero_offsets_and_return_to_c() {
    let src = r#"extern "C" fn c_empty(#[ptr_len] data:&[i64], #[ptr_len] out:&mut [u8])->i64;
        pub extern "C" fn v_probe(#[ptr_len] a:&[i64], #[ptr_len] b:&mut [u8], k:i64)->i64 {
            return c_empty(&a[k..k], &mut b[0..k]);
        }"#;
    let dir = link(
        src,
        NativeTarget::Object,
        r#"
        int64_t c_empty(const int64_t *a,size_t an,uint8_t *b,size_t bn) {
            return (!a && !an && !b && !bn) ? 42 : 0;
        }
        int main(void) { return v_probe(NULL,0,NULL,0,0)!=42; }
    "#,
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn a_freestanding_exchange_proves_the_return_and_write_range_and_preserves_neighbors() {
    let src = include_str!("../examples/ffi/wire.vela");
    let client = include_str!("../examples/ffi/wire.c");
    compile(src).unwrap().verify_total().unwrap();
    for broken in [
        src.replace("load_u16_be", "load_u16_le"),
        src.replace("store_u16_be", "store_u16_le"),
        src.replace("at + 2", "at + 1"),
    ] {
        let err = compile(&broken).unwrap().verify_total().unwrap_err();
        assert!(
            err.message.contains("postcondition") || err.message.contains("modifies"),
            "{err:?}"
        );
    }
    let dir = link(
        src,
        NativeTarget::Freestanding,
        client.strip_prefix("#include \"wire.h\"").unwrap(),
    );
    let out = run(&dir, &[]);
    assert!(out.status.success(), "{out:?}");
}
