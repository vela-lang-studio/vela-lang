use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/vector_window.xeno"),
        b"",
        b"42\n",
    );
    every_width(session);
}

fn every_width(session: &Session) {
    let mut functions = String::new();
    let mut main = String::from("fn main()->i64{let mode=io::read();");
    for (index, ty) in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"]
        .iter()
        .enumerate()
    {
        let limit = 65536 >> (index / 2);
        let range = ["..", "0..", "..vec::len(&v)", "0..vec::len(&v)"][index % 4];
        functions += &format!(
            "
            fn update_{ty}(s:&mut [{ty}]) {{
                if s.len()!=0 {{s[s.len()-1]={ty}(42);}}
                return;
            }}
            fn run_{ty}(invalid:bool){{
                let mut v=vec::new({ty});
                assert (&v[..]).len()==0;
                update_{ty}(&mut v[0..0]);
                let mut i=0;
                while i<{limit}+1 {{vec::push(&mut v,{ty}(17));i=i+1;}}
                if invalid {{update_{ty}(&mut v[{range}]);return;}}
                update_{ty}(&mut v[1..]);
                assert (&v[1..]).len()=={limit} && (&v[i..]).len()==0;
                assert (&mut v[..1])[0]=={ty}(17);
                assert (&v[1..])[{limit}-1]=={ty}(42);
                let mut moved=v;
                assert vec::pop(&mut moved)=={ty}(42);
                vec::push(&mut moved,{ty}(43));
                assert vec::get(&moved,{limit})=={ty}(43);
                return;
            }}
        "
        );
        main += &format!("if mode<0 || mode=={index} {{run_{ty}(mode>=0);}}");
    }
    let source = format!("{functions}{main}return 42;}}");
    let program = session.compile_program(&source);
    let ok = session.compare(&source, &program, b"");
    assert!(ok.status.success(), "{ok:?}");
    assert_eq!(ok.stdout, b"42\n");
    for mode in 0..8 {
        let out = session.compare(&source, &program, &[mode]);
        assert_eq!(out.status.code(), Some(1), "{mode}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("slice out of bounds"));
    }
}
