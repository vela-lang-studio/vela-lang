use super::{Session, ffi_example};

#[test]
fn borrowed_windows_cross_both_call_directions() {
    let session = Session::bootstrap();
    for example in ["buffers", "wire", "vector_window"] {
        ffi_example(&session, example);
    }
}

#[test]
fn paired_arguments_can_straddle_a_register_and_the_stack_after_a_record() {
    let session = Session::bootstrap();
    session.client(
        r#"
        pub struct Pair { first: i64, last: i64 }
        extern "C" fn adjust(a:i64,b:i64,c:i64,d:i64,e:i64,p:Pair,#[ptr_len] data:&mut [u16],tail:i8)->i64;
        pub extern "C" fn copy(a:i64,b:i64,c:i64,d:i64,e:i64,p:Pair,#[ptr_len] data:&mut [u16],tail:i8)->i64
            requires data.len()==4;
            ensures data[1]==old(data[1])+u16(1);
        {
            return adjust(a,b,c,d,e,p,&mut data[1..],tail);
        }"#,
        r#"
        int64_t adjust(int64_t a,int64_t b,int64_t c,int64_t d,int64_t e,struct Pair p,
                       uint16_t *data,size_t count,int8_t tail) {
            if (count!=3 || data[0]!=41 || data[2]!=17) return -1;
            data[0]++;
            return a+b+c+d+e+p.first+p.last+tail;
        }
        int main(void) {
            uint16_t values[4]={11,41,0,17};
            int64_t sum=copy(1,2,3,4,5,(struct Pair){-1,30},values,4,-2);
            return sum!=42 || values[0]!=11 || values[1]!=42 || values[3]!=17;
        }"#,
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn c_buffer_checks_precede_contracts_and_report_the_export_name() {
    let session = Session::bootstrap();
    let source = r#"
    pub extern "C" fn check_ranges(#[ptr_len] head:&[u8], #[ptr_len] same:&[u8],
        #[ptr_len] work:&mut [u32], #[ptr_len] end:&mut [u16], value:i64)->i64
        requires value==0;
    {
        return head.len()+same.len()+work.len()+end.len();
    }"#;
    session.client(
        source,
        r#"
        #include <stdio.h>
        int main(void) {
            uint32_t words[4]={0};
            uint8_t *p=(uint8_t *)words;
            uint16_t *q=(uint16_t *)(words+3);
            switch(getchar()){
                case EOF:
                    if(check_ranges(p,4,p+1,3,words+1,2,q,2,0)!=11) return 1;
                    if(check_ranges(p+1,0,p,0,words,4,(uint16_t *)p,0,0)!=4) return 2;
                    return check_ranges(NULL,0,NULL,0,NULL,0,NULL,0,0)!=0;
                case 'l': check_ranges(p,0,p,0,words,16385,NULL,0,1); break;
                case 's': check_ranges(p,0,p,0,NULL,SIZE_MAX,NULL,0,1); break;
                case 'n': check_ranges(p,0,p,0,NULL,1,NULL,0,1); break;
                case 'a': check_ranges(p,0,p,0,(uint32_t *)((uintptr_t)p+1),1,NULL,0,1); break;
                case 'x': check_ranges(p,0,p,0,(uint32_t *)(UINTPTR_MAX-3),1,NULL,0,1); break;
                case 'f': check_ranges(p,5,p,0,words+1,1,q,2,1); break;
                case 'm': check_ranges(p,4,p+1,4,words+1,1,q,2,1); break;
                case 'b': check_ranges(p,4,p,4,words+1,3,q,1,1); break;
                case 't': check_ranges(p,4,p,4,words+1,2,(uint16_t *)p,1,1); break;
                case 'v': check_ranges(p,8,p,4,words+1,2,NULL,1,1); break;
                case 'p': check_ranges(p,4,p,4,words+1,2,q,2,1); break;
            }
            return 0;
        }"#,
    );
    let pass = session.invoke("program", b"");
    assert!(pass.status.success(), "{pass:?}");
    for (input, message) in [
        ("l", "C buffer too long"),
        ("s", "C buffer too long"),
        ("n", "null C buffer"),
        ("a", "misaligned C buffer"),
        ("x", "C buffer address overflow"),
        ("f", "overlapping C buffers"),
        ("m", "overlapping C buffers"),
        ("b", "overlapping C buffers"),
        ("t", "overlapping C buffers"),
        ("v", "null C buffer"),
        ("p", "precondition failed"),
    ] {
        let run = session.invoke("program", input.as_bytes());
        let pos = source
            .find(if input == "p" { "==0" } else { "check_ranges" })
            .unwrap();
        assert_eq!(run.status.code(), Some(1), "{input}: {run:?}");
        assert!(run.stdout.is_empty(), "{input}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            format!("error at byte {pos}: {message}\n"),
            "{input}"
        );
    }
}

#[test]
fn pointer_count_limits_use_the_size_of_each_integer_element() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn update(
            #[ptr_len] a:&mut [i8], #[ptr_len] b:&mut [u8],
            #[ptr_len] c:&mut [i16], #[ptr_len] d:&mut [u16],
            #[ptr_len] e:&mut [i32], #[ptr_len] f:&mut [u32],
            #[ptr_len] g:&mut [i64], #[ptr_len] h:&mut [u64], v:u64
        )->u64 {
            a[a.len()-1]=i8(-1); b[b.len()-1]=u8(255);
            c[c.len()-1]=i16(-2); d[d.len()-1]=u16(0xfffe);
            e[e.len()-1]=i32(-3); f[f.len()-1]=u32(0xffff_fffd);
            g[g.len()-1]=-4;
            let before=h[h.len()-1];
            h[h.len()-1]=v;
            return before;
        }"#;
    session.client(
        source,
        r#"
        #include <stdio.h>
        int main(void) {
            static int8_t a[65536]; static uint8_t b[65536];
            static int16_t c[32768]; static uint16_t d[32768];
            static int32_t e[16384]; static uint32_t f[16384];
            static int64_t g[8192]; static uint64_t h[8192]={[8191]=UINT64_MAX};
            int k=getchar();
            uint64_t prev=update(a,65536+(k=='a'),b,65536+(k=='b'),
                                 c,32768+(k=='c'),d,32768+(k=='d'),
                                 e,16384+(k=='e'),f,16384+(k=='f'),
                                 g,8192+(k=='g'),h,8192+(k=='h'),42);
            if(a[65535]!=-1 || b[65535]!=255 || c[32767]!=-2 || d[32767]!=65534) return 1;
            if(e[16383]!=-3 || f[16383]!=UINT32_MAX-2 || g[8191]!=-4) return 2;
            return prev!=UINT64_MAX || h[8191]!=42;
        }"#,
    );
    let pass = session.invoke("program", b"");
    assert!(pass.status.success(), "{pass:?}");
    for &which in b"abcdefgh" {
        let run = session.invoke("program", &[which]);
        let pos = source.find("update").unwrap();
        assert_eq!(run.status.code(), Some(1), "{which}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            format!("error at byte {pos}: C buffer too long\n")
        );
    }
}
