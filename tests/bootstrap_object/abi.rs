use super::{Session, ffi_example, success};
use std::process::Command;

#[test]
fn integer_callbacks_cross_both_registers_and_stack() {
    use std::fmt::Write;
    let session = Session::bootstrap();
    let mut source = String::from(
        r#"
        extern "C" fn host(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64,i:u8);
        pub extern "C" fn mix(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64,i:u8)
            requires a==i8(-128) && i==u8(42);
        {host(a,b,c,d,e,f,g,h,i);return;}
        pub extern "C" fn answer()->i64{return 42;}
        extern "C" fn unused();
    "#,
    );
    let mut client = String::from(
        r#"
        #include <stdlib.h>
        #include <stdio.h>
        void host(int8_t a,uint8_t b,int16_t c,uint16_t d,int32_t e,uint32_t f,int64_t g,uint64_t h,uint8_t i){
            if(a!=INT8_MIN || b!=UINT8_MAX || c!=INT16_MIN || d!=UINT16_MAX ||
                e!=INT32_MIN || f!=UINT32_MAX || g!=INT64_MIN || h!=UINT64_MAX || i!=answer()) abort();
            putchar('A');
        }"#,
    );
    let mut main = String::from(
        r#"int main(void){
        mix(INT8_MIN,UINT8_MAX,INT16_MIN,UINT16_MAX,INT32_MIN,UINT32_MAX,INT64_MIN,UINT64_MAX,42);
    "#,
    );
    for bits in [8, 16, 32, 64] {
        for (prefix, cty, bound) in [
            ("i", "int", format!("INT{bits}_MIN")),
            ("u", "uint", format!("UINT{bits}_MAX")),
        ] {
            let ty = format!("{prefix}{bits}");
            let c = format!("{cty}{bits}_t");
            writeln!(
                source,
                r#"extern "C" fn send_{ty}(x:{ty})->{ty};
                pub extern "C" fn pass_{ty}(x:{ty})->{ty}{{
                    let answer=send_{ty}(x);
                    assert answer==x;
                    return send_{ty}(answer);
                }}"#
            )
            .unwrap();
            writeln!(
                client,
                "{c} send_{ty}({c} x){{if(x!={bound}) abort(); return x;}}"
            )
            .unwrap();
            writeln!(main, "if(pass_{ty}({bound})!={bound}) return 1;").unwrap();
        }
    }
    let obj = session.client(&source, &format!("{client}\n{main}return 0;}}"));
    let out = session.invoke("program", b"");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"A");
    let rel = String::from_utf8(success(Command::new("readelf").args(["-rW"]).arg(obj))).unwrap();
    assert_eq!(rel.matches("R_X86_64_PLT32").count(), 9);
}

#[test]
fn by_value_records_cross_the_boundary_in_both_directions() {
    let session = Session::bootstrap();
    for example in ["records", "arrays", "header"] {
        ffi_example(&session, example);
    }
}

#[test]
fn register_rollback_and_hidden_result_pointers_survive_nested_calls() {
    let session = Session::bootstrap();
    session.client(
        r#"
        pub struct Pair { first: i64, second: u64 }
        pub struct Photo { pixels: [u8; 17] }
        extern "C" fn c_pair(a:i8, b:u16, c:i32, d:i64, e:u64, p:Pair, tail:i16)->Pair;
        extern "C" fn c_photo(a:i8, b:u16, c:i32, d:i64, p:Pair, tail:i16, frame:Photo)->Photo;
        pub extern "C" fn v_pair(a:i8, b:u16, c:i32, d:i64, e:u64, p:Pair, tail:i16)->Pair {
            return c_pair(a,b,c,d,e,p,tail);
        }
        pub extern "C" fn v_photo(a:i8, b:u16, c:i32, d:i64, p:Pair, tail:i16, frame:Photo)->Photo {
            let mut x = c_photo(a,b,c,d,p,tail,frame);
            x.pixels[0] = u8(42);
            return x;
        }
        "#,
        r#"
        struct Pair c_pair(int8_t a, uint16_t b, int32_t c, int64_t d, uint64_t e,
                           struct Pair p, int16_t tail) {
            if (a != -1 || b != UINT16_MAX || c != INT32_MIN || d != 7 ||
                e != UINT64_MAX || tail != -17) return (struct Pair){0,0};
            return (struct Pair){p.first+1,p.second-1};
        }
        struct Photo c_photo(int8_t a, uint16_t b, int32_t c, int64_t d,
                             struct Pair p, int16_t tail, struct Photo frame) {
            struct Pair result = v_pair(a,b,c,d,UINT64_MAX,p,tail);
            if (result.first == -41 && result.second == UINT64_MAX - 3)
                frame.pixels[16] += 1;
            return frame;
        }
        int main(void) {
            struct Pair p = {-42, UINT64_MAX - 2};
            struct Photo input = {{[16]=41}};
            struct Box { struct Photo image; uint8_t guard[7]; };
            struct Box out = {{{0}}, {1,2,3,4,5,6,7}};
            out.image = v_photo(-1,UINT16_MAX,INT32_MIN,7,p,-17,input);
            if (out.image.pixels[0] != 42 || out.image.pixels[16] != 42) return 1;
            if (input.pixels[0] || input.pixels[16] != 41) return 2;
            for (int i=0; i<7; i++) if (out.guard[i] != i+1) return 3;
            return 0;
        }"#,
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
}
