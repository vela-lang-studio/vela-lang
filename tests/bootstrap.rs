use std::fs;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

enum Format {
    C,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Elf,
}

struct Session {
    work: TempDir,
    format: Format,
}

impl Session {
    fn bootstrap(format: Format) -> Self {
        let session = Self {
            work: tempfile::tempdir().unwrap(),
            format,
        };
        let mut seed = Command::new(env!("CARGO_BIN_EXE_vela"));
        seed.arg("build");
        let source = match session.format {
            Format::C => {
                seed.args(["bootstrap/velac.vela", "--release"]);
                include_bytes!("../bootstrap/velac.vela").to_vec()
            }
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Format::Elf => {
                let source = Command::new("scripts/bootstrap-native-source.py")
                    .output()
                    .unwrap();
                assert!(source.status.success(), "{source:?}");
                let path = session.work.path().join("compiler.vela");
                fs::write(&path, &source.stdout).unwrap();
                seed.arg(path);
                source.stdout
            }
        };
        let output = seed
            .arg("-o")
            .arg(session.work.path().join("stage1"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stage2 = session.run("stage1", &source);
        assert!(stage2.status.success(), "{stage2:?}");
        session.install(&stage2.stdout, "stage2");
        session
    }

    fn install(&self, source: &[u8], binary: &str) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if let Format::Elf = self.format {
            use std::os::unix::fs::PermissionsExt;
            assert!(source.starts_with(b"\x7fELF\x02\x01"));
            let path = self.work.path().join(binary);
            fs::write(&path, source).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            return;
        }
        let path = self.work.path().join("unit.c");
        fs::write(&path, source).unwrap();
        let output = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .args(["-std=c11", "-I", "src/native", "-O3"])
            .arg(&path)
            .arg("-o")
            .arg(self.work.path().join(binary))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn run(&self, binary: &str, input: &[u8]) -> Output {
        let path = self.work.path().join("input");
        fs::write(&path, input).unwrap();
        Command::new(self.work.path().join(binary))
            .stdin(Stdio::from(fs::File::open(path).unwrap()))
            .output()
            .unwrap()
    }

    fn compile_program(&self, source: &str) -> vela::Program {
        let artifact = self.run("stage2", source.as_bytes());
        assert!(artifact.status.success(), "{artifact:?}");
        self.install(&artifact.stdout, "program");
        vela::compile(source).unwrap_or_else(|d| panic!("{}", d.render("input", source)))
    }

    fn compare(&self, source: &str, program: &vela::Program, input: &[u8]) -> Output {
        let output = self.run("program", input);
        let mut expected = Vec::new();
        let seed = program.run(&mut &input[..], &mut expected);
        assert_eq!(
            output.status.success(),
            seed.is_ok(),
            "{source}\n{output:?} {seed:?}"
        );
        assert_eq!(output.stdout, expected, "{source}");
        if let Err(error) = seed {
            let prefix = match self.format {
                Format::C => "vela: byte",
                #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                Format::Elf => "error at byte",
            };
            let reason = format!("{prefix} {}: {}\n", error.offset.unwrap(), error.message);
            assert_eq!(output.status.code(), Some(1), "{source}\n{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stderr), reason, "{source}");
        } else {
            assert!(output.stderr.is_empty(), "{output:?}");
        }
        output
    }

    fn program(&self, source: &str, input: &[u8]) -> Output {
        self.compare(source, &self.compile_program(source), input)
    }

    fn expect(&self, source: &str, input: &[u8], bytes: &[u8]) {
        let output = self.program(source, input);
        assert!(output.status.success(), "{source}\n{output:?}");
        assert_eq!(output.stdout, bytes, "{source}");
    }

    fn expect_erased(&self, source: &str, clause: &str) {
        // Keep source offsets fixed for diagnostics and generated names.
        assert!(source.contains(clause));
        let blank = source.replace(clause, &" ".repeat(clause.len()));
        let plain = self.run("stage2", blank.as_bytes());
        let claimed = self.run("stage2", source.as_bytes());
        assert!(plain.status.success() && claimed.status.success());
        assert_eq!(plain.stdout.len(), claimed.stdout.len());
        assert!(
            plain.stdout == claimed.stdout,
            "{clause} changed emitted code"
        );
    }

    fn trap(&self, source: &str, reason: &str) {
        let output = self.program(source, b"");
        assert_eq!(output.status.code(), Some(1), "{source}\n{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{source}\n{output:?}"
        );
    }

    fn reject(&self, source: &str, reason: &str) {
        assert!(vela::compile(source).is_err(), "seed accepted {source}");
        self.reject_bytes(source.as_bytes(), reason);
    }

    fn reject_at_seed_offset(&self, source: &str, reason: &str) {
        let pos = vela::compile(source).unwrap_err().offset.unwrap();
        self.reject_bytes(source.as_bytes(), &format!("#error byte {pos} {reason}"));
    }

    fn reject_bytes(&self, source: &[u8], reason: &str) {
        let out = self.run("stage2", source);
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected a compiler rejection for {}: {}",
            String::from_utf8_lossy(source),
            String::from_utf8_lossy(&out.stderr),
        );
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if let Format::Elf = self.format {
            // Even late errors must not publish part of an executable.
            assert!(out.stdout.starts_with(b"\n#error byte "), "{out:?}");
        }
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.lines()
                .any(|line| line.starts_with("#error byte ") && line.contains(reason)),
            "{out:?}"
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn compiler_reaches_a_fixed_point_without_the_seed() {
    let output = Command::new("scripts/bootstrap.sh")
        .env("VELA", env!("CARGO_BIN_EXE_vela"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn compiler_reproduces_its_own_elf_without_a_host_toolchain() {
    let output = Command::new("scripts/bootstrap-native.sh")
        .env("VELA", env!("CARGO_BIN_EXE_vela"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn bootstrapped_programs_match_the_seed_interpreter() {
    check_programs(Session::bootstrap(Format::C));
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn bootstrapped_elf_programs_match_the_seed_interpreter() {
    check_programs(Session::bootstrap(Format::Elf));
}

fn check_programs(session: Session) {
    functions_and_control_flow(&session);
    operand_diagnostics(&session);
    fixed_width_integers(&session);
    fixed_width_bits(&session);
    fixed_width_arithmetic(&session);
    scalar_expressions(&session);
    contracts(&session);
    sequence_contracts(&session);
    entry_values(&session);
    entry_order(&session);
    entry_scope(&session);
    entry_rejections(&session);
    write_ranges(&session);
    range_ownership(&session);
    range_diagnostics(&session);
    proof_measures_leave_no_instructions_or_literals(&session);
    record_layout(&session);
    record_declarations(&session);
    record_values(&session);
    record_calls(&session);
    record_updates(&session);
    record_contracts(&session);
    record_inputs(&session);
    record_diagnostics(&session);
    record_limits(&session);
    slice_lengths(&session);
    slice_reads(&session);
    slice_fields(&session);
    slice_windows(&session);
    slice_diagnostics(&session);
    slice_widths(&session);
    slice_inputs(&session);
    exclusive_forwarding(&session);
    exclusive_conflicts(&session);
    exclusive_diagnostics(&session);
    slice_writes(&session);
    slice_ranges(&session);
    slice_snapshots(&session);
    array_layout(&session);
    array_types(&session);
    array_lengths(&session);
    array_lists(&session);
    array_reads(&session);
    array_writes(&session);
    array_ownership(&session);
    array_fields(&session);
    array_inputs(&session);
    array_limits(&session);
    array_rejections(&session);
    sequence_inputs(&session);
    returned_vector_contracts(&session);
    sequence_diagnostics(&session);
    loop_ownership(&session);
    vectors_and_borrows(&session);
    text_and_byte_streams(&session);
}

fn slice_lengths(session: &Session) {
    session.expect(
        "fn size(xs:&[u16])->i64 {return xs.len();}
        fn main()->i64 {
            let a=[u16(1);40];
            let b=[u16(2);2];
            return size(&a)+size(&b);
        }",
        b"",
        b"42\n",
    );
}

fn slice_reads(session: &Session) {
    let src = "fn at(xs:&[i16],i:i64)->i16
        ensures result==old(xs[i]);
        {return xs[i];}
        fn forward(s:&[i16],j:i64)->i16 {return at(s,j);}
        fn main()->i64{
            let a=[i16(-32768),i16(42)];
            assert forward(&a,0)==i16(-32768);
            return i64(forward(&a,1));
        }";
    session.expect(src, b"", b"42\n");
    for i in [-1, 2, 1_i64 << 32, i64::MAX] {
        session.trap(
            &src.replace("&a,1", &format!("&a,{i}")),
            "array index out of bounds",
        );
    }
}

fn slice_fields(session: &Session) {
    session.expect(
        "struct Block{bytes:[u8;5],tail:u16}
        struct Frame { tag:u8, data:Block, more:[u8;2] }
        fn combine(x:&[u8],y:&[u8])->i64 {
            return i64(x[x.len()-1])+i64(y[0]);
        }
        fn pass(s:&[u8],p:Frame)->i64 {
            assert (&p.data.bytes).len()==5 && (&p.more)[0]==u8(2);
            return combine(&s,&p.more);
        }
        fn main()->i64 {
            let frame=Frame{tag:u8(1),data:Block{tail:u16(7),bytes:[u8(40);5]},more:[u8(2);2]};
            return pass(&frame.data.bytes,frame);
        }",
        b"",
        b"42\n",
    );
}

fn slice_windows(session: &Session) {
    session.expect(
        "fn size(s:&[u8])->i64 {return s.len();}
        fn head(s:&[u8])->u8 {return s[0];}
        fn pick(s:&[u8],n:i64)->u8
            requires 0<=n && n<s.len();
            ensures result==old((&s[n..])[0]);
        {
            assert size(&s[..n])==n;
            assert size(&s[n..n])==0;
            return head(&s[n..]);
        }
        fn main()->i64 {
            let a=[u8(7),u8(8),u8(42),u8(9)];
            assert size(&a[..])==4 && size(&a[4..])==0;
            return i64(pick(&a[1..3],1));
        }",
        b"",
        b"42\n",
    );
}

fn slice_diagnostics(session: &Session) {
    for (bad, reason) in [
        (
            "fn f(a:&[i8]){return;} fn g(){let a=[u8(1)]; f(&a[..]);return;}",
            "expected &[i8], found &[u8]",
        ),
        ("fn f(a:&[i8])->&[i8]{return a;}", "cannot return a borrow"),
        ("fn f(a:&[i8]){let b=a;return;}", "cannot store a borrow"),
        (
            "fn f(a:&[i8]){let b=&a[0..1];return;}",
            "cannot store a borrow",
        ),
        (
            "fn f(a:&[i8]){let b=vec::len(a);return;}",
            "expected vector borrow",
        ),
        ("fn f(a:&[i8]){let b=&a[0];return;}", "expected .."),
        (
            "fn f(a:&[i8]){let b=(&a[false..]).len();return;}",
            "expected i64, found bool",
        ),
        (
            "fn f(a:&[i8]){let b=(&a[..u8(0)]).len();return;}",
            "expected i64, found u8",
        ),
        (
            "fn f(a:&[i8]){a[0]=i8(0);return;}",
            "cannot write to a shared slice",
        ),
        (
            "fn f(a:&[i8]) ensures old(a).len()==1;{return;}",
            "old needs a copyable value",
        ),
        (
            "fn f(a:&[i8]) ensures old(&a[0..1]).len()==1;{return;}",
            "old needs a copyable value",
        ),
        (
            "fn f(a:&[i8]) requires (&a[0..io::read()]).len()==1;{return;}",
            "calls are not allowed",
        ),
        (
            "fn f(a:&[i8]) requires a[false]==i8(0);{return;}",
            "expected i64, found bool",
        ),
        (
            "fn f(a:&[bool]){return;}",
            "expected an integer slice element type",
        ),
        (
            "fn f(a:&[u8]){let n=mem::size_of(&[u8]);return;}",
            "expected a type with the requested layout",
        ),
        (
            "struct Hidden{data:&[u8]}",
            "expected an integer or struct field",
        ),
    ] {
        session.reject_at_seed_offset(&format!("{bad} fn main(){{return;}}"), reason);
    }
}

fn slice_widths(session: &Session) {
    let mut source = String::new();
    let mut main = String::from("fn main()->i64 {");
    for (ty, edge) in [
        ("i8", "-128"),
        ("u8", "255"),
        ("i16", "-32768"),
        ("u16", "65535"),
        ("i32", "-2147483648"),
        ("u32", "4294967295"),
        ("i64", "-9223372036854775808"),
        ("u64", "0xffffffffffffffff"),
    ] {
        source += &format!(
            "struct M_{ty}{{tag:u8,a:[{ty};5],tail:u8}}
            struct P_{ty}{{tag:u8,m:M_{ty}}}
            fn read_{ty}(a:&[{ty}],b:&[{ty}],i:i64)->{ty}
                requires a.len()==1 && 0<=i && i<b.len();
                ensures result==old(b[i]);
            {{
                assert a[0]=={ty}(1);
                return b[i];
            }}
            fn forward_{ty}(x:&[{ty}])->{ty}
                requires x.len()==3;
                ensures result==(&x[1..])[1];
            {{
                return read_{ty}(&x[..1],&x[1..],1);
            }}
            fn set_{ty}(a:&mut [{ty}],i:i64,v:{ty})
                requires 0<=i && i<a.len();
                ensures a[i]==v && a.len()==old(a.len());
                ensures a[0]==old(a[0]);
            {{
                a[i]=v;
                return;
            }}
            fn patch_{ty}(a:&mut [{ty}]){{
                set_{ty}(&mut a[1..a.len()],1,{ty}({edge}));
                return;
            }}
            fn run_{ty}(){{
                let a=[{ty}(0),{ty}(1),{ty}(2),{ty}({edge}),{ty}(4)];
                let p=P_{ty}{{tag:u8(3),m:M_{ty}{{tag:u8(8),a:a,tail:u8(7)}}}};
                assert forward_{ty}(&p.m.a[1..4])=={ty}({edge});
                assert read_{ty}(&a[1..2],&p.m.a,4)=={ty}(4);
                let mut q=p;
                q.m.a[3]={ty}(3);
                let before=q;
                patch_{ty}(&mut q.m.a[1..4]);
                assert q.m.a[3]=={ty}({edge}) && before.m.a[3]=={ty}(3);
                assert q.m.a[0]=={ty}(0) && q.m.a[1]=={ty}(1);
                assert q.m.a[2]=={ty}(2) && q.m.a[4]=={ty}(4);
                assert q.tag==u8(3) && q.m.tag==u8(8) && q.m.tail==u8(7);
                return;
            }}"
        );
        main += &format!("run_{ty}();");
    }
    source += &main;
    source += "return 42;}";
    session.expect(&source, b"", b"42\n");
}

fn slice_inputs(session: &Session) {
    let src = "fn mark(c:i64,n:i64)->i64{io::write(c);return n;}
        fn bound(raw:i64)->i64{
            if raw==200{return 4294967296;}
            if raw==201{return 9223372036854775807;}
            if raw==202{return -9223372036854775808;}
            return raw-1;
        }
        fn read(a:&[u16],i:i64)->i64{
            io::write(67);
            return i64(a[i]);
        }
        fn sub(a:&[u16],lo:i64,hi:i64,i:i64)->i64 {
            return read(&a[mark(65,lo)..mark(66,hi)],i);
        }
        fn main()->i64 {
            let a=[u16(99),u16(40),u16(41),u16(42),u16(98)];
            return sub(&a[1..4],bound(io::read()),bound(io::read()),bound(io::read()));
        }";
    let program = session.compile_program(src);
    let mut inputs = Vec::new();
    for start in 0..=4 {
        for stop in 0..=5 {
            for index in 0..=4 {
                inputs.push([start, stop, index]);
            }
        }
    }
    for large in [200, 201, 202] {
        inputs.extend([
            [large, 4, 1],
            [1, large, 1],
            [large, large, 1],
            [1, 4, large],
        ]);
    }
    for input in inputs {
        let [lo, hi, i] = input;
        let out = session.compare(src, &program, &input);
        let (reason, expected) = if lo == 0 || hi > 4 || lo > hi {
            ("slice out of bounds", String::from("AB"))
        } else if i == 0 || i > hi - lo {
            ("array index out of bounds", String::from("ABC"))
        } else {
            ("", format!("ABC{}\n", 38 + lo + i))
        };
        assert_eq!(out.stdout, expected.as_bytes(), "{input:?}");
        assert_eq!(out.status.success(), reason.is_empty(), "{input:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{out:?}"
        );
    }
}

fn exclusive_forwarding(session: &Session) {
    session.expect(
        "fn read(s:&[i64])->i64 {return s[0];}
        fn f(s:&mut [i64])->i64 {return read(&s[..s.len()]);}
        fn pass(s:&mut [i64])->i64 {return f(s);}
        fn main()->i64 {
            let mut a=[7,42,9];
            return pass(&mut a[1..a.len()]);
        }",
        b"",
        b"42\n",
    );
}

fn exclusive_conflicts(session: &Session) {
    let prelude = "struct Row { a:[i64;2], b:[i64;2], n:i64 }
        fn read(s:&[i64])->i64 {return s[0];}
        fn probe(s:&mut [i64])->i64 {return s.len();}
        fn take(s:&mut [i64], n:i64) {return;}
        fn both(a:&mut [i64], b:&mut [i64]) {return;}
        fn pair(a:&[i64], b:&mut [i64]) {return;}
        fn copy(a:&mut [i64], b:Row) {return;}
        fn arr(a:&mut [i64], b:[i64;2]) {return;}";
    let setup = "let mut p=Row{a:[1,2],b:[3,4],n:1}; let mut q=p;";
    session.expect(
        &format!(
            "{prelude} fn main()->i64 {{ {setup}
            both(&mut p.a, &mut q.a);
            pair(&p.b, &mut q.b);
            take(&mut p.b[..p.a[0]], read(&q.a));
            assert read(&p.a)==p.a[0];
            return probe(&mut p.a[p.n..])+41;
        }}"
        ),
        b"",
        b"42\n",
    );
    for bad in [
        "both(&mut p.a, &mut p.a);",
        "both(&mut p.a, &mut p.b);",
        "both(&mut p.a[..1], &mut p.a[1..]);",
        "pair(&p.a, &mut p.b);",
        "take(&mut p.a, read(&p.a));",
        "take(&mut p.a, p.a[0]);",
        "take(&mut p.a, p.a.len());",
        "take(&mut p.a, ((p).b)[0]);",
        "take(&mut p.a, p.n);",
        "copy(&mut p.a, p);",
        "arr(&mut p.a, p.b);",
        "let v=probe(&mut p.a[..probe(&mut p.b)]);",
        "let v=probe(&mut p.b[probe(&mut p.a)..]);",
        "let v=p.a[probe(&mut p.b)];",
        "let v=(&mut p.a)[p.n];",
        "p.a[probe(&mut p.b)]=0;",
        "p.a[0]=probe(&mut p.b);",
        "p.n=probe(&mut p.b);",
    ] {
        session.reject_at_seed_offset(
            &format!("{prelude} fn main(){{ {setup} {bad} return; }}"),
            "conflicting borrow",
        );
    }
    for bad in [
        "both(s,s);",
        "take(s,s[0]);",
        "take(s,read(&s));",
        "take(s,s.len());",
        "take(&mut s, (s)[0]);",
        "let e=s[probe(s)];",
        "let e=(&mut s)[s.len()];",
    ] {
        session.reject_at_seed_offset(
            &format!("{prelude} fn f(s:&mut [i64]){{ {bad} return; }} fn main(){{return;}}"),
            "conflicting borrow",
        );
    }
}

fn exclusive_diagnostics(session: &Session) {
    for (source, reason) in [
        (
            "fn f(s:&mut [i64]){let a=[1]; f(&mut a);return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "struct P{a:[i64;1]} fn f(p:P){let b=&mut p.a;return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "fn f(s:&[i64]){let b=&mut s;return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "fn f(s:&mut [i64]){f(&s[..]);return;}",
            "expected &mut [i64], found &[i64]",
        ),
        (
            "fn f(s:&[i64]){let mut a=[1]; f(&mut a);return;}",
            "expected &[i64], found &mut [i64]",
        ),
        (
            "fn f(s:&mut [i64]){let mut a=[u64(1)]; f(&mut a);return;}",
            "expected &mut [i64], found &mut [u64]",
        ),
        (
            "fn f(s:&mut [i64]){let b=s;return;}",
            "cannot store a borrow",
        ),
        (
            "fn f(s:&mut [i64])->&mut [i64]{return s;}",
            "cannot return a borrow",
        ),
        (
            "fn f(s:&mut [i64]) ensures old(s).len()==1;{return;}",
            "old needs a copyable value",
        ),
        ("fn f(s:&mut [i64]){s=s;return;}", "immutable local"),
    ] {
        session.reject_at_seed_offset(&format!("{source} fn main(){{return;}}"), reason);
    }
}

fn slice_writes(session: &Session) {
    let src = "fn mark(c:i64,n:i64)->i64 {io::write(c);return n;}
        fn set(s:&mut [i64], i:i64) {
            s[mark(65,i)]=mark(66,s[0]+s.len());
            return;
        }
        fn main()->i64 {
            let mut a=[0,40,2,3];
            let mut i=io::read()-1;
            if i==3 {i=4294967296;}
            if i==4 {i=9223372036854775807;}
            set(&mut a[1..3],i);
            assert a[0]==0 && a[3]==3;
            return a[1+i];
        }";
    let program = session.compile_program(src);
    for i in 0..=5 {
        let out = session.compare(src, &program, &[i]);
        if i == 1 || i == 2 {
            assert_eq!(out.stdout, b"AB42\n");
        } else {
            assert_eq!(out.stdout, b"A");
            assert!(!out.status.success());
        }
    }
    for (bad, reason) in [
        ("s[false]=0;", "expected i64, found bool"),
        ("s[0]=u8(1);", "expected i64, found u8"),
        ("s[0]=probe(s);", "conflicting borrow"),
        ("s[probe(&mut s)]=0;", "conflicting borrow"),
        ("s[0]=s[probe(s)];", "conflicting borrow"),
    ] {
        session.reject_at_seed_offset(
            &format!(
                "fn probe(s:&mut [i64])->i64 {{return s.len();}}
                fn f(s:&mut [i64]){{ {bad} return; }} fn main(){{return;}}"
            ),
            reason,
        );
    }
}

fn slice_ranges(session: &Session) {
    let source = "struct Frame { head:i64, data:[u16;5], tail:u8 }
        fn replace(s:&mut [u16], i:i64, v:u16)
            requires 0<=i && i<s.len();
            modifies s[i..i+1];
            ensures s[i]==v;
            ensures s.len()==old(s.len());
        { s[i]=v;return; }
        fn update(s:&mut [u16], i:i64)
            requires 1<=i && i<s.len()-1;
            modifies s[i..i+1];
            ensures s[i]==u16(42);
            ensures s[i-1]==old(s[i-1]) && s[i+1]==old(s[i+1]);
        { replace(&mut s[1..], i-1, u16(42));return; }
        fn main()->i64 {
            let mut f=Frame{head:7,data:[u16(11);5],tail:u8(12)};
            update(&mut f.data[1..4],1);
            assert f.head==7 && f.tail==u8(12);
            return i64(f.data[2]);
        }";
    let clause = "modifies s[i..i+1];";
    session.expect(source, b"", b"42\n");
    session.expect_erased(source, clause);
    let erased = "modifies s[i/0..i64((&s[..])[s.len()])];";
    let unchecked = source.replace(clause, erased);
    session.expect(&unchecked, b"", b"42\n");
    session.expect_erased(&unchecked, erased);
    for (invalid, reason) in [
        ("modifies s[true..1];", "expected integer"),
        ("modifies s[0..io::read()];", "calls are not allowed"),
        ("modifies s[old(s.len())..1];", "old is only allowed"),
        ("modifies s[0..result];", "result is unavailable"),
        (
            "modifies s[0..1]; modifies s[1..2];",
            "duplicate modifies range for parameter",
        ),
    ] {
        session.reject_at_seed_offset(&source.replace(clause, invalid), reason);
    }
    session.reject_at_seed_offset(
        "fn f(s:&[i64]) modifies s[0..1]; {return;} fn main(){return;}",
        "modifies needs an exclusive vector parameter or slice",
    );
}

fn slice_snapshots(session: &Session) {
    let source = "struct Row { tag:i64, data:[i64;3] }
        fn mark(s:&mut [i64])->i64 {
            s[0]=99;
            return 10;
        }
        fn pair(old:Row,y:i64)->i64 { return old.data[0]+y; }
        fn add(old:[i64;3],y:i64)->i64 { return old[0]+y; }
        fn read(s:&mut [i64])->i64 {
            return s[0]+mark(s);
        }
        fn main()->i64 {
            let mut p=Row{tag:7,data:[32,1,0]};
            assert pair(p,mark(&mut p.data))==42;
            assert p.data[0]==99;
            p.data[0]=32;
            assert add(p.data,mark(&mut p.data))==42;
            let mut a=[32,0,0];
            assert add(a,mark(&mut a))==42;
            a[0]=32;
            assert a[0]+mark(&mut a)==42;
            a[0]=32;
            assert read(&mut a)==42;
            a[0]=0;
            let mut b=[0,1];
            b[a[0]]=mark(&mut a);
            assert b[0]==10 && b[1]==1;
            return 42;
        }";
    session.expect(source, b"", b"42\n");
}

fn array_layout(session: &Session) {
    session.expect(
        "fn keep(x:[u8;65536])->[u8;0x1_0000] {return x;}
        fn main()->i64 {return mem::align_of([u16;0x8000])+40;}",
        b"",
        b"42\n",
    );
    session.expect(
        "pub struct Chunk { tag:u8, data:[u16;0b101], trailer:u8 }
        pub fn echo(x:[u16;5])->[u16;5] {return x;}
        fn main()->i64 {
            assert mem::size_of([u16;5])==10;
            assert mem::align_of([i64;8_192])==8;
            assert mem::size_of([u8;0x1_0000])==65536;
            assert mem::size_of(Chunk)==14;
            assert mem::offset_of(Chunk, data)==2;
            assert mem::offset_of(Chunk, trailer)==12;
            return 42;
        }",
        b"",
        b"42\n",
    );
}

fn array_types(session: &Session) {
    for (from, to) in [("u8; 2", "u8; 3"), ("i8; 3", "u8; 3"), ("u32; 2", "u64; 1")] {
        let src = format!("fn f(a:[{from}])->[{to}]{{return a;}} fn main(){{return;}}");
        session.reject_at_seed_offset(&src, &format!("expected [{to}], found [{from}]"));
    }
    for (ty, reason) in [
        ("[bool;1]", "expected an integer array element type"),
        ("[Vec<i64>;1]", "expected an integer array element type"),
        ("[[u8;2];2]", "expected an integer array element type"),
        ("[u8;0]", "array size must be between 1 and 65536 bytes"),
        ("[u8;-1]", "expected an array length literal"),
        ("[u16;n]", "expected an array length literal"),
        (
            "[i64;0x7fff_ffff_ffff_ffff]",
            "array size must be between 1 and 65536 bytes",
        ),
        (
            "[i16;32769]",
            "array size must be between 1 and 65536 bytes",
        ),
    ] {
        let src = format!("fn f(x:{ty}){{return;}} fn main(){{return;}}");
        session.reject_at_seed_offset(&src, reason);
    }
    session.reject_at_seed_offset(
        "struct Oversized{a:[u8;65536],b:u8} fn main(){return;}",
        "struct layout exceeds 65536 bytes",
    );
    session.reject_at_seed_offset(
        "fn main()->i64{return mem::offset_of([i64;1],x);}",
        "expected a struct for offset_of",
    );
}

fn array_lengths(session: &Session) {
    session.expect(
        "fn read()->[i16;3] { return [i16(io::read());3]; }
        fn length(x:[i16;3])->i64 {return x.len();}
        struct Packet { bytes:[u8;2] }
        fn main()->i64 {
            let packet=Packet{bytes:[u8(io::read());2]};
            assert packet.bytes.len()==2 && length(read())==3;
            assert read().len()==3;
            let private=[io::read();4];
            assert private.len()==4;
            assert [io::read();0b101].len()==5;
            assert false && [io::read();1].len()==0 || true;
            return io::read();
        }",
        &[1, 2, 3, 4, 5, 42, 6],
        b"42\n",
    );
}

fn array_lists(session: &Session) {
    session.expect(
        "fn mark(x:i64)->i64 {io::write(x);return x;}
        fn main()->i64 {
            let a:[i64;3]=[mark(65),mark(66),mark(67),];
            let b=[mark(68)];
            let c=[ [mark(69);3].len(), [mark(70),mark(71)].len() ];
            assert a.len()==3 && b.len()==1 && c.len()==2;
            return 42;
        }",
        b"",
        b"ABCDEFG42\n",
    );
}

fn array_reads(session: &Session) {
    let src = "fn tap(c:i64,x:i64)->i64 {io::write(c);return x;}
        fn main()->i64 {
            let signed=[i16(-1),i16(-32768)];
            assert signed[0]==i16(-1) && signed[1]==i16(-32768);
            return [tap(65,40),tap(66,42)][tap(67,1)];
        }";
    session.expect(src, b"", b"ABC42\n");
    for i in [i64::MIN, -1, 2, 1_i64 << 32, i64::MAX] {
        let bad = src.replace("67,1", &format!("67,{i}"));
        let output = session.program(&bad, b"");
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"ABC");
        assert!(String::from_utf8_lossy(&output.stderr).contains("array index out of bounds"));
    }
}

fn array_writes(session: &Session) {
    let src = "fn tap(c:i64,x:i64)->i64 {io::write(c);return x;}
        fn main()->i64 {
            let mut a=[11,12];
            a[tap(65,1)]=tap(66,a[1]+30);
            assert a[0]==11;
            return a[1];
        }";
    session.expect(src, b"", b"AB42\n");
    for i in [i64::MIN, -1, 2, 1_i64 << 32, i64::MAX] {
        let bad = src.replace("65,1", &format!("65,{i}"));
        let output = session.program(&bad, b"");
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"A");
        assert!(String::from_utf8_lossy(&output.stderr).contains("array index out of bounds"));
    }
}

fn array_ownership(session: &Session) {
    let header = "fn take(v:Vec<i64>)->i64{return vec::len(&v);}
        struct Row{data:[u8;2]}
        fn main(){
            let mut r=Row{data:[u8(0);2]};
            let mut a=[1,2];
            let v=vec::new();";
    for (body, reason) in [
        ("r.data[take(v)] = vec::len(&v);", "expected u8, found i64"),
        ("a[take(v)+take(v)] = true;", "expected i64, found bool"),
        ("let other=v; a=take(v);", "expected [i64; 2], found i64"),
        (
            "let other=v; a[0]=[take(v);2];",
            "expected i64, found [i64; 2]",
        ),
        ("a[take(v)] = vec::len(&v);", "use of moved vector"),
        (
            "a[take(v)] = vec::len(&v); a[0]=true;",
            "expected i64, found bool",
        ),
        ("let other=v; a[vec::len(&v)]=0;", "use of moved vector"),
        ("let x=[take(v),take(v)];", "use of moved vector"),
        ("let x=a[take(v)]; let y=take(v);", "use of moved vector"),
    ] {
        session.reject_at_seed_offset(&format!("{header}{body}return;}}"), reason);
    }
}

fn array_fields(session: &Session) {
    session.expect(
        include_str!("../examples/verified/inline_frame.vela"),
        b"",
        b"42\n",
    );
    let mut source = String::new();
    let mut main = String::from("fn main()->i64 {");
    for (ty, width, edge) in [
        ("i8", 1, "-128"),
        ("u8", 1, "255"),
        ("i16", 2, "-32768"),
        ("u16", 2, "65535"),
        ("i32", 4, "-2147483648"),
        ("u32", 4, "4294967295"),
        ("i64", 8, "-9223372036854775808"),
        ("u64", 8, "18446744073709551615"),
    ] {
        source += &format!(
            "struct Block_{ty}{{tag:u8,items:[{ty};5],tail:u8}}
            struct Outer_{ty}{{len:Block_{ty},right:u8}}
            fn set_{ty}(a:[{ty};5],i:i64,x:{ty})->[{ty};5]
                requires 0<=i && i<a.len();
                ensures result[i]==x && result.len()==5;
                ensures i==4 || result[4]==old(a)[4];
            {{
                let mut b=a;
                b[i]=x;
                return b;
            }}
            fn run_{ty}()->i64{{
                assert mem::size_of([{ty};5])==5*{width};
                assert mem::align_of([{ty};5])=={width};
                assert mem::offset_of(Outer_{ty},len.items)=={width};
                assert mem::offset_of(Block_{ty},tail)==6*{width};
                assert mem::size_of(Block_{ty})==7*{width};
                let edge={ty}({edge});
                let a=[{ty}(0),{ty}(1),{ty}(2),{ty}(40),edge];
                let mut p=Outer_{ty}{{len:Block_{ty}{{tag:u8(17),items:[edge;5],tail:u8(18)}},right:u8(19)}};
                let before=p;
                let saved=p.len.items;
                p.len.items=set_{ty}(a,1,{ty}(2));
                p.len.items[i64(p.len.items[1])]=p.len.items[3];
                p.len.items[0]=p.len.items[4];
                assert before.len.items[3]==edge && saved[0]==edge && a[1]=={ty}(1);
                assert p.len.items[0]==edge && p.len.items[4]==edge;
                assert p.len.tag==u8(17) && p.len.tail==u8(18) && p.right==u8(19);
                return i64(p.len.items[2])+i64(a[2]);
            }}"
        );
        main += &format!("assert run_{ty}()==42;");
    }
    source += &main;
    source += "return 42;}";
    session.expect(&source, b"", b"42\n");
}

fn array_inputs(session: &Session) {
    let source = "fn mark(n:i64)->i8 {io::write(66);return i8(n);}
        fn update(a:[i8;3],xs:&mut Vec<i64>,k:i64,dst:i64,n:i64,want:i64)->[i8;3]
            requires n<128;
            modifies xs[0..[a[99];2].len()];
            ensures result[dst]==old(a)[dst]+i8(n);
            ensures old([a[k];2])[1]==a[k];
            ensures old([vec::get(xs,0);2])[0]==41;
            ensures i64(result[dst])==want;
        {
            io::write(65);
            let mut b=a;
            b[dst]=mark(n)+a[0];
            vec::set(xs,0,0);
            let mut j=0;
            while j<a.len()
                invariant j<=a.len() && a[j%3]==i8(40);
                decreases [1/0;2][1];
            {
                assert j==dst || b[j]==a[j];
                j=j+1;
            }
            return b;
        }
        fn main()->i64{
            let mut xs=vec::new();
            vec::push(&mut xs,41);
            let k=io::read();
            let dst=io::read();
            let out=update([i8(40);3],&mut xs,k,dst,io::read(),io::read());
            return i64(out[dst]);
        }";
    session.expect_erased(source, "modifies xs[0..[a[99];2].len()];");
    session.expect_erased(source, "decreases [1/0;2][1];");
    let program = session.compile_program(source);
    for k in [0, 2, 3] {
        for dst in [0, 2, 3] {
            for n in [2, 87, 88, 128] {
                for want in [42, 127] {
                    let input = [k, dst, n, want];
                    let out = session.compare(source, &program, &input);
                    let (reason, stdout) = if n >= 128 {
                        ("precondition failed", String::new())
                    } else if k >= 3 {
                        ("array index out of bounds", String::new())
                    } else if dst >= 3 {
                        ("array index out of bounds", String::from("A"))
                    } else if n > 87 {
                        ("integer overflow", String::from("AB"))
                    } else if n + 40 != want {
                        ("postcondition failed", String::from("AB"))
                    } else {
                        ("", format!("AB{want}\n"))
                    };
                    assert_eq!(out.stdout, stdout.as_bytes(), "{input:?}");
                    assert_eq!(out.status.success(), reason.is_empty(), "{input:?}");
                    assert!(
                        String::from_utf8_lossy(&out.stderr).contains(reason),
                        "{out:?}"
                    );
                }
            }
        }
    }
}

fn array_limits(session: &Session) {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    for (setup, access) in [
        ("let a=[io::read();8192];", "a["),
        ("let p=P{a:[io::read();8192]};", "p.a["),
    ] {
        let source = format!(
            "struct P{{a:[i64;8192]}} fn main()->i64{{{setup} return {}0{};}}",
            access.repeat(100),
            "]".repeat(100)
        );
        let program = session.compile_program(&source);
        let mut expected = vec![];
        program.run(&mut &b"*"[..], &mut expected).unwrap();
        assert_eq!(expected, b"42\n");
        let out = Command::new("sh")
            .args([
                "-c",
                r#"ulimit -c 0 && ulimit -S -s 1024 && printf '*' | "$0""#,
            ])
            .arg(session.work.path().join("program"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{access} {out:?}");
        assert_eq!(out.stdout, expected);
    }
    let items = vec!["0"; 127].join(",");
    let src = format!("fn main()->i64{{let a=[{items}];return a.len()-85;}}");
    session.expect(&src, b"", b"42\n");
    session.reject_at_seed_offset(
        &src.replace("];", ",0];"),
        "expression complexity limit exceeded",
    );
    let large = format!(
        "fn combine(a:[u8;65536], b:[u8;65536])->i64
            ensures result==i64(old(a)[0])+i64(old(b)[65535]);
        {{return i64(a[0])+i64(b[65535]);}}
        fn make(n:u8)->[u8;65536] {{return [n;65536];}}
        fn main()->i64 {{
            let mut a=[u8(0);65536];
            {}
            return combine(make(a[0]),make(u8(2)));
        }}",
        "a=[u8(40);65536];".repeat(128)
    );
    session.expect(&large, b"", b"42\n");
}

fn array_rejections(session: &Session) {
    let header = "fn f(x:[u8;2]){let mut a=[u8(3),u8(4)];";
    for (body, reason) in [
        ("let b=[];", "expected identifier"),
        ("let b=[true];", "expected an integer array element"),
        ("let b=[a;2];", "expected an integer array element"),
        ("let b=[1,u8(2)];", "expected i64, found u8"),
        (
            "let b=[1;0];",
            "array size must be between 1 and 65536 bytes",
        ),
        (
            "let b=[1;8193];",
            "array size must be between 1 and 65536 bytes",
        ),
        ("let b=[1;false];", "expected an array length literal"),
        ("let b=a.len;", "expected ("),
        ("let b=a.len(1);", "expected )"),
        ("let b=a.none;", "expected a struct before field access"),
        ("let b=a[0][0];", "expected a fixed array"),
        ("let b=a[u8(0)];", "expected i64, found u8"),
        ("let b=a[true];", "expected i64, found bool"),
        ("a[u8(0)] = u8(2);", "expected i64, found u8"),
        ("a[0] = 2;", "expected u8, found i64"),
        ("a=[u8(1);3];", "expected [u8; 2], found [u8; 3]"),
        ("x[0]=u8(2);", "immutable"),
        ("let y=0;y[0]=2;", "expected a fixed array"),
        ("let b=&mut a;", "cannot store a borrow"),
        ("assert a==x;", "invalid comparison"),
    ] {
        session.reject_at_seed_offset(
            &format!("{header}{body}return;}} fn main(){{return;}}"),
            reason,
        );
    }
    for (clause, reason) in [
        ("requires [io::read();2][0]==1;", "calls are not allowed"),
        (
            "ensures old([result[0]])[0]==u8(0);",
            "result is unavailable at entry",
        ),
        (
            "modifies v[0..[vec::get(v,vec::len(v))][0]];",
            "conflicting borrow",
        ),
        ("decreases [vec::pop(v);2][0];", "calls are not allowed"),
    ] {
        let src = format!(
            "fn f(x:[u8;2],v:&mut Vec<i64>)->[u8;2] {clause} {{return x;}} fn main(){{return;}}"
        );
        session.reject_at_seed_offset(&src, reason);
    }
}

fn record_layout(session: &Session) {
    session.expect(
        "pub struct Address { host:u32, port:u16, }
        pub fn inspect(sender:Address){return;}
        fn main()->i64
            ensures result==42;
        {
            assert mem::align_of(Packet)==8 && mem::size_of(Address)==8;
            assert mem::offset_of(Packet,to.port)==8;
            assert mem::offset_of(Packet,length)==24;
            return mem::size_of(Packet)+mem::offset_of(Packet,from)-2;
        }
        struct Packet { version:u8, to:Address, from:Address, length:u64 }",
        b"",
        b"42\n",
    );
    session.expect(
        "fn main()->i64
            requires mem::size_of(i8)==1;
            ensures mem::align_of(u64)==8;
        {
            assert mem::size_of(i16)==2 && mem::align_of(u32)==4;
            return mem::size_of(i64)*5+mem::align_of(u16);
        }",
        b"",
        b"42\n",
    );
}

fn record_declarations(session: &Session) {
    for (declarations, reason) in [
        (
            "struct A{x:u32} pub fn f(a:A){return;}",
            "public signature uses a private struct",
        ),
        (
            "struct A{x:u32} pub fn f()->A{return A{x:u32(1)};}",
            "public signature uses a private struct",
        ),
        (
            "struct A{x:u32} pub struct B{a:A}",
            "public field uses a private struct",
        ),
        ("struct A{}", "an empty struct has no C layout"),
        ("struct A{x:i64,x:u64}", "duplicate field"),
        ("struct A{x:i64}struct A{y:i64}", "duplicate struct"),
        ("struct A{me:A}", "expected type"),
        ("struct A{b:B}struct B{x:u8}", "expected type"),
        ("fn f(a:A){return;} struct A{x:i64}", "expected type"),
        ("struct A{struct:i64}", "expected identifier"),
        ("struct A{bad:bool}", "expected an integer or struct field"),
        (
            "struct A{bad:Vec<i64>}",
            "expected an integer or struct field",
        ),
        (
            "struct A{bad:&Vec<i64>}",
            "expected an integer or struct field",
        ),
    ] {
        session.reject_at_seed_offset(&format!("{declarations} fn main(){{return;}}"), reason);
    }
}

fn record_values(session: &Session) {
    session.expect(
        "struct Pair { left:i64,right:i64 }
        struct Triple { first:Pair, last:u8 }
        fn main()->i64 {
            let p=Pair{left:40,right:2};
            let frame=Triple{first:p,last:u8(7)};
            let mut copy=frame.first;
            let mut i=0;
            while i<3 {
                let scratch=Pair{left:i,right:copy.left};
                copy=scratch;
                i=i+1;
            }
            assert i==3 && frame.last==u8(7) && frame.first.right==2;
            return p.left+copy.left;
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "struct Entry { a:u8, b:i16 }
        struct Packet { tag:i32, entry:Entry, next:i64 }
        fn main()->i64
            requires Packet{tag:i32(2),entry:Entry{b:i16(42),a:u8(7)},next:9}.entry.a==u8(7);
        {
            return -i64(Packet{next:1,entry:Entry{a:u8(0),b:i16(-42)},tag:i32(0)}.entry.b);
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "struct Pair { left:i64, right:i8 }
        fn main()->i64 {
            let n=Pair{right:i8(io::read()),left:io::read()}.left;
            assert io::read()==-1;
            return n+i64(Pair{left:n,right:i8(-2)}.right);
        }",
        &[2, 44],
        b"42\n",
    );
}

fn record_calls(session: &Session) {
    session.expect(
        "struct Msg { marker:u8, value:i64, next:i64 }
        fn make(x:i64)->Msg
            ensures result.value==x;
        {return Msg{value:x,marker:u8(5),next:-1};}
        fn relay(m:Msg,n:i64)->Msg
            ensures result.marker==m.marker && result.next==m.next;
        {
            if n==0 {return m;}
            return relay(m,n-1);
        }
        fn main()->i64 {
            let pair=relay(make(40),4);
            assert pair.value==40;
            return pair.value+relay(make(2),3).value;
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "struct Items { first:u8, value:i64, last:i16 }
        fn sum(x:i64,items:Items, data:Vec<i64>, more:Items, y:i8)->i64
            requires items.first==u8(1);
            ensures result==items.value+more.value+old(vec::get(&data,0));
        {
            let moved=data;
            assert x==11 && i64(y)==x && items.last==i16(-1);
            return items.value+more.value+vec::get(&moved,0);
        }
        fn main()->i64 {
            let items=Items{last:i16(-1),first:u8(1),value:20};
            let mut xs=vec::new();
            vec::push(&mut xs,2);
            return sum(11,items,xs,items,i8(11));
        }",
        b"",
        b"42\n",
    );
}

fn record_updates(session: &Session) {
    session.expect(
        include_str!("../examples/verified/packet.vela"),
        b"",
        b"42\n",
    );
    session.expect(
        include_str!("../examples/verified/counter.vela"),
        b"",
        b"42\n",
    );
}

fn record_contracts(session: &Session) {
    session.expect(
        "struct Limit{x:i64} struct Row{Limit:i64}
        fn main()->i64 {
            let row=Row{Limit:42};
            let mut i=40;
            while i<row. Limit {i=i+1;}
            return i;
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "struct Step{x:i64}
        struct Limit{end:Step}
        fn Step(i:i64)->i64{return i+1;}
        fn main()->i64{
            let mut i=40;
            while Limit{end:Step{x:i}}.end.x<42
                invariant Step{x:i}.x>=40;
                decreases 42-Step{x:i}.x;
            {i=Step(i);}
            let mut Step=false;
            while Step {Step=true;}
            return i;
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "struct Pair{left:i64,right:i64}
        struct Payload{data:Pair,flags:u16}
        fn update(xs:&mut Vec<i64>, p:Payload)->Payload
            requires vec::len(xs)==1;
            modifies xs[Pair{left:0,right:1}.left..mem::size_of(u8)];
            ensures result.data.left==old(p).data.left+1;
            ensures result.data.right==old(p.data).right;
            ensures old(Pair{left:vec::get(xs,0),right:0}).left==result.data.left;
            ensures vec::get(xs,0)==old(p.data.left);
        {
            let mut copy=p;
            copy.data.left=copy.data.left+1;
            vec::set(xs,0,p.data.left);
            return copy;
        }
        fn main()->i64 {
            let mut v=vec::new();
            vec::push(&mut v,42);
            let p=Payload{flags:u16(7),data:Pair{left:41,right:1}};
            let next=update(&mut v,p);
            assert p.data.left==41 && next.data.right==1;
            return next.data.left;
        }",
        b"",
        b"42\n",
    );
}

fn record_inputs(session: &Session) {
    // Extract and reinsert a five-byte value between two one-byte siblings.
    let source = "struct Five{a:i8,b:u8,c:i8,d:u8,e:u8}
    struct Row{tag:u8,data:Five,tail:u8}
    struct Snapshot{v:i64}
    fn adjust(x:Row,xs:&mut Vec<i64>,n:i64,k:i64,want:i64)->Row
        requires n<128;
        modifies xs[0..Snapshot{v:1/0}.v];
        ensures result.data.a==old(x).data.a+i8(n);
        ensures result.tail==u8(old(Snapshot{v:vec::get(xs,k)}).v);
        ensures result.data.e==u8(want);
    {
        io::write(65);
        let mut copy=x;
        let mut middle=x.data;
        middle.a=middle.a+i8(n);
        middle.e=middle.e+middle.b;
        copy.data=middle;
        vec::set(xs,0,0);
        return copy;
    }
    fn main()->i64 {
        let b=Five{c:i8(-128),a:i8(io::read()),b:u8(1),d:u8(255),e:u8(8)};
        let input=Row{data:b,tail:u8(7),tag:u8(3)};
        let mut xs=vec::new();
        vec::push(&mut xs,7);
        let out=adjust(input,&mut xs,io::read(),io::read(),io::read());
        assert input.data.e==u8(8) && out.tag==u8(3);
        assert out.data.c==i8(-128) && out.data.d==u8(255);
        return i64(out.data.a)+2;
    }";
    let range = "modifies xs[0..Snapshot{v:1/0}.v];";
    session.expect_erased(source, range);
    let program = session.compile_program(source);
    for raw in [0, 40, 126, 127] {
        for n in [0, 1, 95, 127, 128] {
            for k in [0, 1] {
                for want in [9, 10] {
                    let input = [raw, n, k, want];
                    let out = session.compare(source, &program, &input);
                    let sum = u16::from(raw) + u16::from(n);
                    let (reason, stdout) = if n >= 128 {
                        ("precondition failed", String::new())
                    } else if k != 0 {
                        ("vector index out of bounds", String::new())
                    } else if sum > 127 {
                        ("integer overflow", String::from("A"))
                    } else if want != 9 {
                        ("postcondition failed", String::from("A"))
                    } else {
                        ("", format!("A{}\n", sum + 2))
                    };
                    assert_eq!(out.stdout, stdout.as_bytes(), "{input:?}");
                    assert_eq!(out.status.success(), reason.is_empty(), "{input:?}");
                    assert!(
                        String::from_utf8_lossy(&out.stderr).contains(reason),
                        "{out:?}"
                    );
                }
            }
        }
    }
}

fn record_diagnostics(session: &Session) {
    session.reject_at_seed_offset(
        "struct A{x:i64} fn f(xs:Vec<i64>){while true{let z=xs;} let y:i64=A{x:1};return;} fn main(){return;}",
        "binding type mismatch",
    );
    for (statement, reason) in [
        (
            "let q:B=A{x:vec::get(xs,vec::len(xs))};",
            "expected B, found A",
        ),
        ("let q=A{x:vec::get(xs,vec::len(xs))}", "expected ;"),
        (
            "let q=A{x:4};q=A{x:vec::get(xs,vec::len(xs))};",
            "immutable local",
        ),
        (
            "let q=A{x:vec::get(xs,vec::len(xs))};",
            "conflicting borrow",
        ),
    ] {
        let src = format!(
            "struct A{{x:i64}} struct B{{x:i64}} fn f(xs:&mut Vec<i64>) {{ {statement} return; }} fn main(){{return;}}"
        );
        session.reject_at_seed_offset(&src, reason);
    }
    session.reject_at_seed_offset(
        "struct A{x:i64} fn f(xs:&mut Vec<i64>) requires A{x:vec::get(xs,vec::len(xs))}; {return;} fn main(){return;}",
        "expected boolean",
    );
    for (contract, reason) in [
        ("requires Box{n:io::read()}.n==0;", "calls are not allowed"),
        (
            "ensures old(Box{n:result.n}).n==0;",
            "result is unavailable at entry",
        ),
        (
            "ensures old(Box{n:old(1)}).n==0;",
            "old is only allowed in a postcondition",
        ),
        (
            "ensures old(Box{n:vec::pop(xs)}).n==0;",
            "calls are not allowed",
        ),
        (
            "modifies xs[0..Box{n:vec::get(xs,vec::len(xs))}.n];",
            "conflicting borrow",
        ),
        ("decreases Box{n:io::read()}.n;", "calls are not allowed"),
    ] {
        let src = format!(
            "struct Box{{n:i64}} fn f(xs:&mut Vec<i64>)->Box {contract}
            {{return Box{{n:0}};}} fn main(){{return;}}"
        );
        session.reject_at_seed_offset(&src, reason);
    }
    session.reject_at_seed_offset(
        "struct Start{x:i64} fn f(xs:&mut Vec<i64>)
            modifies xs[Start{x:0}.x..1; {return;} fn main(){return;}",
        "expected ; after contract",
    );
    for (body, reason) in [
        (
            "let n=vec::get(xs,xs.field);",
            "expected a struct before field access",
        ),
        ("assert xs==xs;", "invalid comparison"),
        ("assert owner==owner;", "invalid comparison"),
    ] {
        session.reject_at_seed_offset(
            &format!("fn f(xs:&mut Vec<i64>,owner:Vec<i64>){{{body}return;}} fn main(){{return;}}"),
            reason,
        );
    }
    for (body, reason) in [
        ("let q=Pair{x:1};", "missing field 'y'"),
        ("let q=Pair{};", "missing field 'x'"),
        ("let p=p.missing;", "duplicate local"),
        (
            "let q=Pair{x:1,x:2,y:u8(0)};",
            "duplicate field initializer",
        ),
        ("let q=Pair{x:1,y:0};", "field type mismatch"),
        ("let n=p.x.z;", "expected a struct before field access"),
        ("let n=p.z;", "unknown field 'Pair.z'"),
        ("p.z=1;", "unknown field 'Pair.z'"),
        ("let q=Pair{x:1,z:u8(0)};", "unknown field 'Pair.z'"),
        ("let n=mem::offset_of(Pair,z);", "unknown field 'Pair.z'"),
        ("p.y=u8(1);", "immutable local"),
        (
            "let n=mem::size_of(Vec<i64>);",
            "expected a type with the requested layout",
        ),
        (
            "let n=mem::offset_of(u8,z);",
            "expected a type with the requested layout",
        ),
        ("assert p==p;", "invalid comparison"),
        ("let n=u64(p);", "expected integer"),
        ("let n=&p;", "expected an array to borrow"),
    ] {
        let src =
            format!("struct Pair{{x:i64,y:u8}} fn f(p:Pair){{{body}return;}} fn main(){{return;}}");
        session.reject_at_seed_offset(&src, reason);
    }
    let types = "struct Bytes{count:u32} struct Pages{count:u32}
        struct Request{size:Bytes} fn accept(n:i64, size:Bytes, ok:bool){return;}";
    for body in [
        "fn f(x:Pages)->Bytes{return x;}",
        "fn f(x:Pages){let y:Bytes=x;return;}",
        "fn f(x:Pages){accept(0,(x),false);return;}",
        "fn f(x:Pages)->Request{return Request{size:x};}",
        "fn f(x:Pages,y:Bytes){let mut z=y;z=x;return;}",
        "fn f(x:Pages,y:Request){let mut z=y;z.size=x;return;}",
    ] {
        session.reject_at_seed_offset(
            &format!("{types} {body} fn main(){{return;}}"),
            "expected Bytes, found Pages",
        );
    }
}

fn record_limits(session: &Session) {
    let mut fields = String::from("struct Wide{Aa:u8,BB:u8,");
    for i in 2..65536 {
        fields += &format!("v{i}:u8,");
    }
    session.reject_at_seed_offset(&(fields + "Aa:u8} fn main(){return;}"), "duplicate field");
    // Thirteen doublings of an eight-byte item reach the 65,536-byte limit.
    let mut types = String::from("struct R0{value:i64}\n");
    let mut values = String::from("let r0=R0{value:41};\n");
    for i in 1..=13 {
        let prev = i - 1;
        types += &format!("struct R{i}{{left:R{prev},right:R{prev}}}\n");
        types += &format!("fn build{i}(x:R{prev})->R{i}{{return R{i}{{left:x,right:x}};}}\n");
        values += &format!("let r{i}=build{i}(r{prev});\n");
    }
    let last = ".right".repeat(13) + ".value";
    let first = ".left".repeat(13) + ".value";
    let src = format!(
        "{types}
        fn change(x:R13)->R13
            ensures result{last}==old(x){last}+1;
            ensures result{first}==x{first};
        {{
            let mut y=x;
            y{last}=y{last}+1;
            return y;
        }}
        fn main()->i64 {{
            {values}
            assert mem::size_of(R13)==65536;
            let after=change(r13);
            assert r13{last}==41;
            return after{last};
        }}"
    );
    session.expect(&src, b"", b"42\n");
    session.reject_at_seed_offset(
        &format!("{types} struct Overflow{{a:R13,b:u8}} fn main(){{return;}}"),
        "struct layout exceeds 65536 bytes",
    );
    let mut deep = String::from("struct R0{x:i8}");
    for i in 1..=64 {
        deep += &format!("struct R{i}{{x:R{}}}", i - 1);
    }
    session.reject_at_seed_offset(
        &(deep + "fn main(){return;}"),
        "struct nesting limit exceeded",
    );
}

fn operand_diagnostics(session: &Session) {
    for expr in [
        "i8(1) + (u8(2) * u8(2))",
        "1 + i32(8)",
        "u32(false)",
        "u8((true && false))",
        "u32(1) >> i8(1)",
        "i8(1) < u8(1)",
        "false == i64(1)",
        "true + 1",
        "(true || false) > 4",
        "true && i32(1)",
        "u8(2) || true",
        "!(2 - 1)",
        "~false",
        "-(true == false)",
    ] {
        let source = format!("fn main() {{ let n = {expr}; return; }}");
        session.reject_at_seed_offset(&source, "");
    }
}

fn functions_and_control_flow(session: &Session) {
    session.reject(
        "fn struct() { return; } fn main() { return; }",
        "expected identifier",
    );
    for name in ["i8", "u8", "i16", "u16", "i32", "u32", "u64"] {
        session.reject(
            &format!("fn {name}(x:i64)->i64 {{return x;}} fn main()->i64 {{return {name}(256);}}"),
            "expected identifier",
        );
    }
    session.expect(
        "fn main()->i64 {
        let Aa = 7;
        if true { let BB = 2; assert Aa + BB == 9; }
        let BB = 6;
        return BB * Aa;
    }",
        b"",
        b"42\n",
    );
    session.reject(
        "fn main()->i64 { let mut i=0; while i<1invariant i>=0; { i=i+1; } return i; }",
        "invalid integer literal",
    );
    session.expect("// answer\nfn main() -> i64 { return 0042; }", b"", b"42\n");

    session.reject("fn main() -> i64 { return missing; }", "unknown local");
    session.reject(
        "fn main() { return; } fn main(){return;}",
        "duplicate function",
    );
    session.reject(
        "fn main() { return; } fn f(a:i64,a:i64){return;}",
        "duplicate local",
    );
    session.reject(
        "fn main() -> i64 { return main(1); }",
        "wrong argument count",
    );
    session.reject(
        "fn return() { return; } fn main() {return;}",
        "expected identifier",
    );

    session.expect(
        "fn main() -> i64 { return first(first(23,1), 0); }
        fn first(x:i64,y:i64)->i64 { return x; }",
        b"",
        b"23\n",
    );

    session.expect("fn main(){ return; }", b"", b"");
    session.reject("fn main() { return }", "expected ;");
    session.reject("fn main() -> i64 { 1; }", "explicit return");
    session.reject("fn main() { }", "explicit return");
    session.trap(
        "fn require(x:i64){assert x>0; return;}
        fn main(){ require(1); require(-1); return; }",
        "assertion failed",
    );
    session.reject("fn main(){assert 0;return;}", "expected boolean");
    session.reject("fn main()->i64{main();return 0;}", "unused value");

    session.expect(
        "fn odd(x:i64)->bool {
        if x == 0 { return false; } else {return !odd(x - 1);}
    }
    fn main()->i64 {
        let mut n=1;
        let mut total=0;
        while n <= 7 {
            if odd(n) { let part=n; total=total+part; }
            else { let part=2*n; total=total-part; }
            n=n+1;
        }
        return total;
    }",
        b"",
        b"-8\n",
    );
    session.reject("fn main(){ if true { return; } }", "explicit return");
    session.reject("fn main(){ while true { return; } }", "explicit return");
    session.reject("fn main(){ if 1 { return; } return; }", "expected boolean");
    session.reject(
        "fn main()->i64{ if true {let x=1;} return x; }",
        "unknown local",
    );
    session.reject(
        "fn main(){ let x=2; if true {let x=1;} return; }",
        "duplicate local",
    );
    session.reject(
        "fn main(){ if true {return;} else {return;} return;}",
        "unreachable",
    );
    session.reject(
        &format!(
            "fn main(){{{}return;{}}}",
            "if true {".repeat(65),
            "}".repeat(65)
        ),
        "block nesting",
    );

    session.expect(
        "fn main()->i64 {
        let mut n:i64=3;
        let step=2;
        n=n*step;
        return n;
    }",
        b"",
        b"6\n",
    );
    session.reject("fn main(){let x=2; x=3; return;}", "immutable");
    session.reject("fn main(){let mut x=1; x=true; return;}", "assignment type");
    session.reject("fn main(){let x:i64=false; return;}", "binding type");
    session.reject("fn main(){let x=main(); return;}", "cannot bind");
    session.reject("fn main(){return; let x=1;}", "unreachable");
}

fn scalar_expressions(session: &Session) {
    session.expect(
        include_str!("../examples/verified/bitfield.vela"),
        b"",
        b"42\n",
    );
    for expr in ["1 << -1", "-1 >> 64"] {
        session.trap(
            &format!("fn main()->i64 {{return {expr};}}"),
            "shift count out of range",
        );
    }
    session.expect("fn main()->i64 {assert 1 | 2 ^ 3 & 1 == 3; assert ~-1 == 0; assert -1 << 64 - 1 == -0x8000000000000000; return 2 + 19 * 1 << 1;}", b"", b"42\n");
    session.reject("fn main() {let x = ~true;return;}", "expected integer");
    session.reject("fn main() {let x = 1 & true;return;}", "expected integer");
    session.expect("fn main()->i64 { assert -0x8000_0000_0000_0000 == -9223372036854775808; return 0b10_1010 + 0x2_A - 4_2; }", b"", b"42\n");
    for bad in ["0x", "0b12", "12_", "1__0", "0x_ff", "1a"] {
        session.reject(
            &format!("fn main()->i64 {{return {bad};}}"),
            "invalid integer literal",
        );
    }
    session.reject(
        "fn main()->i64 { return 0x8000_0000_0000_0000; }",
        "integer out of range",
    );
    session.reject(
        &format!(
            "fn main()->i64 {{return {}1{};}}",
            "(".repeat(130),
            ")".repeat(130)
        ),
        "expression complexity",
    );

    session.expect(
        "fn value(b:bool)->i64 { return 77; }
      fn main()->i64 {return value((!false == true || 1 / 0 != 0) && (4 < 3 && 1 % 0 >= 0));}",
        b"",
        b"77\n",
    );
    session.reject("fn main()->bool{return true;}", "main must");
    session.reject(
        "fn b()->bool{return true || 1;} fn main(){return;}",
        "expected boolean",
    );
    session.reject("fn main()->i64{return false;}", "return type mismatch");
    session.reject(
        "fn main()->i64{return f(42);} fn f(b:bool)->i64{return 0;}",
        "argument type mismatch",
    );

    session.reject(
        "fn u(){return;} fn main()->i64{return u() + 1;}",
        "expected integer operands",
    );
    for (expr, reason) in [
        ("9223372036854775807 + 1", "integer overflow"),
        ("-9223372036854775808 - 1", "integer overflow"),
        ("9223372036854775807 * 2", "integer overflow"),
        ("--9223372036854775808", "integer overflow"),
        ("-9223372036854775808 / -1", "integer overflow"),
        ("-9223372036854775808 % -1", "integer overflow"),
        ("123 / 0", "division by zero"),
        ("123 % 0", "division by zero"),
    ] {
        session.trap(&format!("fn main()->i64{{return {expr};}}"), reason);
    }

    session.expect(
        "fn main()->i64 {return -009223372036854775808;}",
        b"",
        b"-9223372036854775808\n",
    );
    session.reject(
        "fn main()->i64 {return 9223372036854775808;}",
        "integer out of range",
    );
    session.reject(
        "fn main()->i64 {return -9223372036854775809;}",
        "integer out of range",
    );

    session.expect(
        "fn main()->i64 {return 1 + (7 * 9 - 6) / -4 % 5 - -(1+3);}",
        b"",
        b"1\n",
    );
}

fn contracts(session: &Session) {
    session.expect(
        include_str!("../examples/verified/termination.vela"),
        b"",
        b"42\n",
    );
    session.expect(
        "fn main() -> i64 decreases 1/0; {
            let mut i = 41;
            while i < 42 decreases 1/0; { i = i + 1; }
            return i;
        }",
        b"",
        b"42\n",
    );
    session.reject("fn main() decreases true; {return;}", "expected integer");
    session.reject(
        "fn main() {while true decreases io::read(); {} return;}",
        "calls are not allowed",
    );
    session.reject(
        "fn main() {let decreases=1; return;}",
        "expected identifier",
    );
    session.expect(include_str!("../examples/count.vela"), b"", b"42\n");
    session.trap(
        "fn main(){
        let mut i=0;
        while i<1 invariant i>=0; invariant i==0; {i=i+1;}
        return;
    }",
        "loop invariant failed",
    );
    session.reject(
        "fn main(){while true invariant io::read()>0; {} return;}",
        "calls are not allowed",
    );

    session.expect(
        include_str!("../examples/verified/clamp.vela"),
        b"",
        b"42\n",
    );
    session.trap(
        "fn test(x:bool)->i64 ensures result>0; {
            if x {return 0;} return 1;
        }
        fn main()->i64 {return test(true);}",
        "postcondition failed",
    );
    session.reject_at_seed_offset(
        "fn main() ensures result; {return;}",
        "unit function has no result",
    );
    session.reject(
        "fn main() ensures ok; {let ok=true; return;}",
        "unknown local",
    );

    session.trap(
        "fn f(x:i64)->i64 requires x>0; {return 1/x;}
        fn main()->i64 {return f(0);}",
        "precondition failed",
    );
    session.reject(
        "fn main() requires io::read()>0; {return;}",
        "calls are not allowed",
    );
    session.reject("fn main() requires 1; {return;}", "expected boolean");
}

fn entry_values(session: &Session) {
    session.expect(include_str!("../examples/verified/take.vela"), b"", b"42\n");
    session.expect(
        r#"fn old(old:i64)->i64
            ensures result == old(old) + 1;
            ensures text::len(old("old(0);")) == 7;
        {return old + 1;}
        fn main()->i64 {
            let old=41;
            assert old(old)==42;
            return old(old);
        }"#,
        b"",
        b"42\n",
    );
}

fn entry_order(session: &Session) {
    let source = "fn inspect(xs:&mut Vec<i64>, min:i64, k:i64, d:i64, want:i64)->i64
        requires vec::len(xs)>=min;
        requires want!=0;
        ensures true || old(vec::get(xs,k))==result;
        ensures true || old(42/d)==result;
        ensures result==old(vec::len(xs));
        ensures vec::get(xs,old(vec::len(xs)))==old(want);
    {
        io::write(65);
        let n=vec::len(xs);
        vec::push(xs,1);
        return n;
    }
    fn main()->i64 {
        let mut xs=vec::new();
        vec::push(&mut xs,20);
        vec::push(&mut xs,22);
        return inspect(&mut xs,io::read(),io::read()-1,io::read(),io::read());
    }";
    let program = session.compile_program(source);
    for (input, reason, body_output) in [
        ([3, 0, 0, 1], "precondition failed", ""),
        ([2, 0, 0, 0], "precondition failed", ""),
        ([2, 0, 0, 1], "vector index out of bounds", ""),
        ([2, 3, 0, 1], "vector index out of bounds", ""),
        ([2, 1, 0, 1], "division by zero", ""),
        ([2, 2, 1, 2], "postcondition failed", "A"),
        ([2, 2, 1, 1], "", "A2\n"),
    ] {
        let out = session.compare(source, &program, &input);
        assert_eq!(out.stdout, body_output.as_bytes(), "{input:?}");
        assert_eq!(out.status.success(), reason.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{out:?}"
        );
    }
}

fn entry_scope(session: &Session) {
    let scoped = "fn keep(xs:Vec<i64>, n:i64)->i64
        requires vec::len(&xs)==1;
        ensures result==old(vec::get(&xs,0));
        ensures old(n)==2;
    {
        let mut i=0;
        while i<n {
            let before=i;
            let mut scratch=vec::new();
            vec::push(&mut scratch,before);
            if i==0 {
                let moved=scratch;
                let copy=vec::get(&moved,0);
                assert copy==i;
            }
            i=i+1;
        }
        return vec::get(&xs,0);
    }
    fn main()->i64 {
        let mut data=vec::new();
        vec::push(&mut data,42);
        return keep(data,2);
    }";
    session.expect(scoped, b"", b"42\n");
    let moved = scoped.replace("let moved=scratch;", "let moved=xs;");
    session.reject_at_seed_offset(&moved, "vector may have moved on a previous iteration");
    session.expect(
        "fn check(n:u64)->u64
            ensures true || u64(1)/u64(0)==old(n);
            ensures old(n)==result && ~result==u64(0);
        {return n;}
        fn main()->i64 {
            assert check(u64(0xffff_ffff_ffff_ffff)) > u64(0);
            return 42;
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "fn preserve(xs:Vec<i64>, early:bool)->Vec<i64>
            ensures vec::len(&result)==old(vec::len(&xs));
            ensures old(vec::len(&xs)==0 || vec::get(&xs,0)==42);
            ensures old(vec::len(&xs)!=0 && vec::get(&xs,0)==42)==(vec::len(&result)>0);
        {
            if early {return xs;}
            let moved=xs;
            return moved;
        }
        fn main()->i64 {
            let mut xs=preserve(vec::new(),true);
            vec::push(&mut xs,42);
            let ys=preserve(xs,false);
            return vec::get(&ys,0);
        }",
        b"",
        b"42\n",
    );
    session.expect(
        "fn total(xs:&mut Vec<i64>)->i64
            ensures result==old(vec::len(xs))*7;
            ensures vec::len(xs)==0;
            decreases vec::len(xs);
        {
            if vec::len(xs)==0 {return 0;}
            let x=vec::pop(xs);
            return x+total(xs);
        }
        fn build(xs:&mut Vec<i64>, n:i64)
            ensures vec::len(xs)==old(vec::len(xs))+old(n);
        {
            let mut i=0;
            while i<n invariant i<=n; {
                let step=i+1;
                vec::push(xs,7);
                i=step;
            }
            return;
        }
        fn main()->i64 {
            let mut xs=vec::new();
            build(&mut xs,2);
            build(&mut xs,4);
            return total(&mut xs);
        }",
        b"",
        b"42\n",
    );
    session.expect(
        r#"fn label(s:str, tag:u64)->str
            ensures text::len(old(s))==text::len(result);
            ensures text::byte(old(s),2)==0;
            ensures old(tag)==u64(0xffff_ffff_ffff_ffff);
            ensures old(i8(-7))==i8(-7);
        {return s;}
        fn main()->i64 {
            let s=label("é\0*",u64(0xffff_ffff_ffff_ffff));
            return text::byte(s,3);
        }"#,
        b"",
        b"42\n",
    );
    session.trap(
        "fn main() ensures true || old(u8(255)+u8(1))==u8(0); {io::write(65);return;}",
        "integer overflow",
    );
}

fn entry_rejections(session: &Session) {
    session.reject_at_seed_offset(
        "fn main() ensures old(true) && old; {return;}",
        "unknown local",
    );
    session.reject_at_seed_offset(
        "fn f(xs:&mut Vec<i64>)
            ensures old(vec::get(xs, vec::len(xs)-1));
        {return;} fn main(){return;}",
        "expected boolean",
    );
    for (value, reason) in [
        ("&owned", "old needs a copyable value"),
        ("owned", "old needs a copyable value"),
        ("xs", "old needs a copyable value"),
        ("&xs", "old needs a copyable value"),
        ("&mut xs", "old needs a copyable value"),
        ("result", "result is unavailable at entry"),
        ("&result", "result is unavailable at entry"),
        ("vec::pop(xs)", "calls are not allowed"),
        ("io::read()", "calls are not allowed"),
        ("old(1)", "old is only allowed in a postcondition"),
        ("vec::get(xs, vec::len(xs) - 1)", "conflicting borrow"),
        ("body_local", "unknown local"),
    ] {
        session.reject_at_seed_offset(
            &format!(
                "fn f(xs:&mut Vec<i64>, owned:Vec<i64>)->i64
                ensures old({value}) == 1;
            {{let body_local=1; return body_local;}} fn main(){{return;}}"
            ),
            reason,
        );
    }
    for body in [
        "requires old(0)==0; {return;}",
        "decreases old(0); {return;}",
        "{while false invariant old(0)==0; {} return;}",
        "{while false decreases old(0); {} return;}",
    ] {
        session.reject_at_seed_offset(
            &format!("fn old(n:i64)->i64{{return n;}} fn main() {body}"),
            "old is only allowed in a postcondition",
        );
    }
    let sum = std::iter::repeat_n("1", 127)
        .collect::<Vec<_>>()
        .join(" + ");
    session.reject_at_seed_offset(
        &format!("fn main() ensures 127 == old({sum}); {{return;}}"),
        "expression complexity limit exceeded",
    );
}

fn write_ranges(session: &Session) {
    // Keep the example's loop and contracts. The bootstrap subset lacks bytes::.
    let (clear, _) = include_str!("../examples/verified/write_range.vela")
        .split_once("fn main()")
        .unwrap();
    let source = format!(
        "{clear}
        fn main()->i64 {{
            let mut v=vec::new();
            vec::push(&mut v,41);
            vec::push(&mut v,99);
            vec::push(&mut v,1);
            clear(&mut v,1,2);
            assert vec::get(&v,1)==0;
            return vec::get(&v,0)+vec::get(&v,2);
        }}"
    );
    session.expect(&source, b"", b"42\n");

    // Bounds can trap if evaluated. Ordinary compilation only checks their validity.
    let clauses = r#"modifies modifies[~(1/0)..vec::get(modifies,-1)];
        modifies other[text::byte(";",-1)..i64(u8(256))];"#;
    let source = format!(
        "fn modifies(modifies:&mut Vec<i64>,other:&mut Vec<i64>)
            requires vec::len(modifies)==0;
            {clauses}
            ensures vec::len(modifies)==old(vec::len(modifies))+1;
            decreases vec::len(other);
        {{vec::push(modifies,42); return;}}
        fn main()->i64 {{
            let mut modifies=vec::new();
            let mut b=vec::new();
            modifies(&mut modifies,&mut b);
            return vec::pop(&mut modifies);
        }}"
    );
    session.expect(&source, b"", b"42\n");
    session.expect_erased(&source, clauses);
}

fn range_ownership(session: &Session) {
    let source = "fn copy(source:Vec<i64>, dst:&mut Vec<i64>, old:i64,)->Vec<i64>
        requires old==0;
        modifies dst[old..vec::len(&source,)];
        ensures vec::len(&result)==old(vec::len(&source));
        ensures vec::get(dst,0)==old(vec::get(&source,0));
    {
        let moved=source;
        let mut i=old;
        while i<vec::len(&moved) {
            let mut scratch=vec::new();
            vec::push(&mut scratch,vec::get(&moved,i));
            let copied=scratch;
            vec::set(dst,i,vec::get(&copied,0));
            i=i+1;
        }
        return moved;
    }
    fn main()->i64 {
        let mut xs=vec::new();
        let mut ys=vec::new();
        vec::push(&mut xs,21);
        vec::push(&mut ys,0);
        let saved=copy(xs,&mut ys,0,);
        return vec::get(&saved,0)+vec::get(&ys,0);
    }";
    session.expect(source, b"", b"42\n");
    session.reject_at_seed_offset(
        &source.replace("let copied=scratch;", "let copied=moved;"),
        "vector may have moved on a previous iteration",
    );
}

fn range_diagnostics(session: &Session) {
    for ty in ["i64", "Vec<i64>", "&Vec<i64>"] {
        session.reject_at_seed_offset(
            &format!("fn f(xs:{ty}) modifies xs[0..1]; {{return;}} fn main(){{return;}}"),
            "modifies needs an exclusive vector parameter",
        );
    }
    session.reject_at_seed_offset(
        "fn f(x:&mut Vec<i64>,xs:&mut Vec<i64>)
            modifies xs[0..1]; modifies x[0..1]; modifies xs[1..2];
        {return;} fn main(){return;}",
        "duplicate modifies range for parameter",
    );
    session.reject_at_seed_offset(
        "fn f(xs:&mut Vec<i64>) modifies xs[0..1] {return;} fn main(){return;}",
        "expected ;",
    );
    for (clause, reason) in [
        ("other[0..1]", "unknown local"),
        ("xs[0. .1]", "expected identifier"),
        ("xs[0..3.14]", "expected identifier"),
        (r#"xs[0..text::len("\q")]"#, "unknown string escape"),
        ("xs[0..vec::len(xs,,)]", "expected identifier"),
        ("xs[0..vec::len(,)]", "expected identifier"),
        ("xs[0.limit]", "expected a struct before field access"),
        ("xs[false..1]", "expected integer"),
        ("xs[false..1]; requires true", "expected integer"),
        ("xs[0..1]; requires true", "expected {"),
        ("xs[0..1]; ensures true; modifies xs[0..1]", "expected {"),
        ("xs[0..1]; decreases 1; modifies xs[0..1]", "expected {"),
        ("xs[0..u8(1)]", "expected integer"),
        ("xs[0..(1<2)]", "expected integer"),
        ("xs[0..vec::pop(xs)]", "calls are not allowed"),
        ("xs[io::read()..1]", "calls are not allowed"),
        ("xs[0..helper()]", "calls are not allowed"),
        ("xs[0..old(1)]", "old is only allowed in a postcondition"),
        ("xs[result..1]", "result is unavailable at entry"),
        ("xs[0..vec::len(&result)]", "result is unavailable at entry"),
        ("xs[0..body_local]", "unknown local"),
        ("xs[0..vec::get(xs,vec::len(&xs))]", "conflicting borrow"),
        ("xs[vec::get(&xs,vec::len(xs))..0]", "conflicting borrow"),
        // Type errors take precedence over ownership errors in a declaration.
        ("xs[vec::get(xs,vec::len(xs))..false]", "expected integer"),
        (
            "xs[0..vec::get(xs,vec::len(xs))]; decreases false",
            "expected integer",
        ),
    ] {
        session.reject_at_seed_offset(
            &format!(
                "fn helper()->i64{{return 0;}}
                fn f(xs:&mut Vec<i64>)->Vec<i64> modifies {clause};
                {{let body_local=1; return vec::new();}} fn main(){{return;}}"
            ),
            reason,
        );
    }
}

fn sequence_contracts(session: &Session) {
    session.expect(
        include_str!("../examples/verified/drain.vela"),
        b"",
        b"42\n",
    );
    session.expect(
        include_str!("../examples/verified/text_bytes.vela"),
        b"",
        b"42\n",
    );
    session.expect(
        r#"fn label()->str
            ensures text::len(result) == 4;
            ensures text::byte(result, 1) == 169;
            ensures text::byte(result, 2) == 0;
        {return "é\0*";}
        fn main()->i64 {return text::byte(label(), 3);}"#,
        b"",
        b"42\n",
    );
    session.expect(
        "fn put(xs:&mut Vec<i64>, n:i64)
            requires vec::len(xs) == 0;
            ensures vec::len(xs) == 1;
            ensures vec::get(&xs, vec::len(&xs) - 1) == n;
            decreases vec::get(xs, -1);
        {vec::push(xs, n); return;}
        fn take(xs:Vec<i64>)->i64
            requires vec::len(&xs) > 0 && vec::get(&xs, 0) == 42;
        {let moved=xs; return vec::get(&moved, 0);}
        fn main()->i64 {
            let mut xs=vec::new(); put(&mut xs, 42); return take(xs);
        }",
        b"",
        b"42\n",
    );
}

fn sequence_inputs(session: &Session) {
    let source = r#"fn build(s:str, n:i64, k:i64, edit:i64)->Vec<i64>
        requires n >= 0 && n <= text::len(s);
        ensures vec::len(&result) == n;
        ensures k < 0 || text::byte(s,k) == vec::get(&result,k);
        decreases text::byte(s,-1);
    {
        let mut xs=vec::new();
        while vec::len(&xs) < n
            invariant vec::len(&xs) == 0 || vec::get(&xs,0) == text::byte(s,0);
            decreases n-vec::len(&xs);
        {
            let i=vec::len(&xs);
            vec::push(&mut xs, text::byte(s,i));
            if edit == 2 {vec::set(&mut xs,0,999);}
        }
        if edit == 1 && n > 0 {vec::set(&mut xs,n-1,999);}
        return xs;
    }
    fn main()->i64 {
        let mut xs=build("*é\0字", io::read()-1, io::read()-1, io::read());
        if vec::len(&xs) == 0 {return 0;}
        return vec::pop(&mut xs);
    }"#;
    let program = session.compile_program(source);
    let bytes = "*é\0字".as_bytes();
    for n in -1..=9 {
        for k in -1..=9 {
            for edit in 0..=2 {
                let input = [(n + 1) as u8, (k + 1) as u8, edit];
                let output = session.compare(source, &program, &input);
                let reason = if !(0..=bytes.len() as i32).contains(&n) {
                    "precondition failed"
                } else if edit == 2 && n > 0 {
                    "loop invariant failed"
                } else if k >= bytes.len() as i32 {
                    "text index out of bounds"
                } else if k >= n {
                    "vector index out of bounds"
                } else if edit == 1 && k >= 0 && k == n - 1 {
                    "postcondition failed"
                } else {
                    let value = if n == 0 {
                        0
                    } else if edit == 1 {
                        999
                    } else {
                        i32::from(bytes[n as usize - 1])
                    };
                    assert!(output.status.success(), "{input:?} {output:?}");
                    assert_eq!(output.stdout, format!("{value}\n").as_bytes(), "{input:?}");
                    continue;
                };
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains(reason),
                    "{input:?} {output:?}"
                );
            }
        }
    }
}

fn returned_vector_contracts(session: &Session) {
    let example = include_str!("../examples/verified/returned.vela");
    session.expect(example, b"", b"42\n");
    session.trap(
        &example.replace("value);", "value + 1);"),
        "postcondition failed",
    );
    session.trap(
        &example.replace("&result, 0", "&result, 1"),
        "vector index out of bounds",
    );
    session.expect(
        "fn choose(xs:Vec<i64>, keep:bool)->Vec<i64>
            ensures !keep || vec::get(&result, vec::len(&result)-1) == 42;
            ensures keep || vec::len(&result) == 0;
        {if keep {return xs;} return vec::new();}
        fn main()->i64 {
            let mut xs=choose(vec::new(), false);
            vec::push(&mut xs, 42);
            let mut ys=choose(xs, true);
            return vec::pop(&mut ys);
        }",
        b"",
        b"42\n",
    );
    for (clause, reason) in [
        ("requires vec::len(&result)==0;", "expected identifier"),
        ("ensures vec::len(&mut result)==0;", "expected identifier"),
        ("ensures vec::len(result)==0;", "expected vector borrow"),
        ("ensures vec::pop(&result)==0;", "calls are not allowed"),
        (
            "ensures vec::len(&xs)==0;",
            "postconditions cannot borrow owned",
        ),
    ] {
        session.reject_at_seed_offset(
            &format!("fn f(xs:Vec<i64>)->Vec<i64> {clause} {{return xs;}} fn main(){{return;}}"),
            reason,
        );
    }
    session.reject_at_seed_offset(
        "fn main()->i64 ensures vec::len(&result) == 1; {return 1;}",
        "expected a returned vector to borrow",
    );
}

fn sequence_diagnostics(session: &Session) {
    for keyword in ["if", "while"] {
        session.reject_at_seed_offset(
            &format!("fn main(){{let xs=vec::new(); {keyword} vec::len(&xs) {{}} return;}}"),
            "expected boolean",
        );
    }
    for (source, reason) in [
        ("fn main()->i64 { return u8(7); }", "return type mismatch"),
        (
            "fn main(){ let a:i64 = (true || false); return; }",
            "binding type mismatch",
        ),
        (
            "fn main(){ let mut n=0; n=u8(1); return; }",
            "assignment type mismatch",
        ),
        (
            "fn main(){ let a=main(); return; }",
            "cannot bind empty value",
        ),
        (
            "fn main(){ let xs=vec::new(); let a=&xs; return; }",
            "cannot store a borrow",
        ),
    ] {
        session.reject_at_seed_offset(source, reason);
    }
    for owner in ["xs", "result"] {
        session.reject_at_seed_offset(
            &format!(
                "fn f(xs:Vec<i64>)->Vec<i64>
                ensures vec::get({owner}, io::read()) == 0;
            {{return xs;}} fn main(){{return;}}"
            ),
            "calls are not allowed in contracts",
        );
    }
    for (clause, reason) in [
        ("requires (vec::len(xs) + 1);", "expected boolean"),
        ("decreases vec::len(xs) == 0;", "expected integer"),
        (
            "requires vec::get(xs, (u8(1) + u8(2))) == 1;",
            "invalid arguments",
        ),
        ("requires vec::get(xs) == 1;", "invalid arguments"),
        (
            "requires text::byte(\"a\", false) == 1;",
            "invalid arguments",
        ),
        ("ensures text::len((xs)) == 0;", "expected text"),
        (
            "ensures text::byte(&xs, vec::len(xs)) == 0;",
            "expected text",
        ),
        ("requires vec::len(42) == 0;", "expected vector borrow"),
        (
            "requires vec::get(&mut xs, vec::len(&xs)) == 42;",
            "conflicting borrow",
        ),
        (
            "ensures vec::get(xs, vec::len(xs)) == 42;",
            "conflicting borrow",
        ),
        (
            "decreases vec::get(&mut xs, vec::len(&xs));",
            "conflicting borrow",
        ),
    ] {
        session.reject_at_seed_offset(
            &format!("fn f(xs:&mut Vec<i64>) {clause} {{return;}} fn main(){{return;}}"),
            reason,
        );
    }
    for clause in [
        "requires vec::pop(xs) == 1;",
        "ensures vec::get(xs, io::read()) == 1;",
        "decreases vec::len(vec::new());",
        "requires true || user();",
    ] {
        session.reject_at_seed_offset(
            &format!(
                "fn user()->bool {{return true;}}
            fn f(xs:&mut Vec<i64>) {clause} {{return;}} fn main(){{return;}}"
            ),
            "calls are not allowed in contracts",
        );
    }
    session.reject_at_seed_offset(
        "fn consume(xs:Vec<i64>) ensures vec::len(&xs) == 0; {return;}
        fn main(){return;}",
        "postconditions cannot borrow owned vector parameters",
    );
}

fn loop_ownership(session: &Session) {
    session.expect(
        "fn main()->i64 {
            let mut xs=vec::new();
            let mut n=0;
            while n<2 invariant n<=2; {
                if n==0 {xs=vec::new();} else {xs=vec::new();}
                vec::push(&mut xs, 21);
                let moved=xs;
                n=n+vec::len(&moved);
            }
            return n*21;
        }",
        b"",
        b"42\n",
    );
    for body in [
        "while vec::len(&xs)==0 invariant vec::len(&xs)==0; {let moved=xs;}",
        "while true decreases vec::len(&xs); {let moved=xs;}",
        "while true {if true {xs=vec::new();} let moved=xs;}",
        "while true {while false invariant vec::len(&xs)==0; {} let moved=xs;}",
        "while true {while false {xs=vec::new();} let moved=xs;}",
        "while true {if true {let n=vec::len(&xs); return;} let moved=xs;}",
    ] {
        session.reject_at_seed_offset(
            &format!("fn main(){{let mut xs=vec::new(); {body} return;}}"),
            "vector may have moved on a previous iteration",
        );
    }
    for body in [
        "let moved=xs; while false invariant vec::len(&xs)==0; {}",
        "let moved=xs; while false decreases vec::len(&xs); {}",
        "while false {xs=vec::new();let moved=xs;} let n=vec::len(&xs);",
    ] {
        session.reject_at_seed_offset(
            &format!("fn main(){{let mut xs=vec::new(); {body} return;}}"),
            "use of moved vector",
        );
    }
    session.expect(
        "fn main()->i64 {
            let mut xs=vec::new();
            let mut n=0;
            while n<2 {
                if n<0 {return 0;} else {xs=vec::new();}
                while false invariant vec::len(&xs)==0; {}
                let moved=xs;
                n=n+1;
            }
            return n*21;
        }",
        b"",
        b"42\n",
    );
}

fn vectors_and_borrows(session: &Session) {
    session.expect(
        "fn combine(xs:&Vec<i64>, n:i64, ys:&mut Vec<i64>) {
            vec::push(ys, vec::len(xs) + n); return;
        }
        fn main()->i64 {
            let mut xs = vec::new(); let mut ys = vec::new();
            vec::push(&mut xs, 1);
            combine(&xs, vec::len(&ys) + vec::len(&xs), &mut ys);
            vec::push(&mut xs, vec::pop(&mut ys) + 40);
            return vec::get(&xs,1);
        }",
        b"",
        b"42\n",
    );
    session.reject(
        "fn conflict(a:&Vec<i64>, n:i64, b:&mut Vec<i64>) {return;}
        fn main() {
            let mut xs=vec::new(); let ys=vec::new();
            conflict(&xs, vec::len(&ys) + vec::len(&xs), &mut xs);
            return;
        }",
        "conflicting borrow",
    );
    session.trap(
        "fn main()->i64{let x=vec::new();return vec::get(&x,-1);}",
        "vector index out of bounds",
    );
    session.trap(
        "fn main(){let mut x=vec::new();vec::set(&mut x,0,0);return;}",
        "vector index out of bounds",
    );
    session.trap(
        "fn main()->i64{let mut x=vec::new();return vec::pop(&mut x);}",
        "cannot pop",
    );
    session.reject(
        "fn main(){
        let x=vec::new();
        while vec::len(&x)==0 {let y=x;}
        return;
    }",
        "previous iteration",
    );
    session.reject(
        "fn main()->i64{
        let mut x=vec::new(); let a=x;
        while false {x=vec::new();}
        return vec::len(&x);
    }",
        "moved vector",
    );
    session.reject(
        "fn consume(v:Vec<i64>)->bool{return false;}
        fn main()->i64 {let x=vec::new();assert true || consume(x);return vec::len(&x);}",
        "moved vector",
    );
    session.expect(
        "fn main()->i64 {
        let mut x=vec::new();let mut i=0;
        while i<2 {let moved=x;x=vec::new();vec::push(&mut x,i);i=i+1;}
        return vec::get(&x,0);
    }",
        b"",
        b"1\n",
    );

    session.expect(
        "fn select(a:Vec<i64>, b:bool)->Vec<i64> {
            if b { return a; }
            let mut t=a;
            vec::push(&mut t, 1);
            return t;
        }
        fn main()->i64 {
            let mut x=select(vec::new(), false);
            if vec::len(&x)==1 { let p=x; x=select(p,true); }
            else { let p=x; x=select(p,false); }
            return vec::len(&x);
        }",
        b"",
        b"1\n",
    );
    session.reject(
        "fn main()->i64 {
        let mut x=vec::new(); if true {let p=x;} else {x=vec::new();} return vec::len(&x);
    }",
        "moved vector",
    );

    session.expect(
        "fn append(xs:&mut Vec<i64>, n:i64) {
            vec::push(xs,n); vec::set(xs,0,n+1); return;
        }
        fn size(xs:Vec<i64>)->i64 {return vec::len(&xs);}
        fn main()->i64 {
            let mut x:Vec<i64>=vec::new();
            append(&mut x,40);
            let mut y=x;
            x=vec::new();
            append(&mut x,0);
            return vec::pop(&mut y) + size(x);
        }",
        b"",
        b"42\n",
    );
    session.reject(
        "fn main(){let x=vec::new();let y=x;let z=x;return;}",
        "moved vector",
    );
    session.reject(
        "fn main(){let x=vec::new();let y=&x;return;}",
        "store a borrow",
    );
    session.reject(
        "fn bad(x:&Vec<i64>)->&Vec<i64>{return x;} fn main(){return;}",
        "return a borrow",
    );
    session.reject(
        "fn main(){let x=vec::new();vec::push(&mut x,0);return;}",
        "mutable vector",
    );
    session.reject(
        "fn main(){let mut x=vec::new();vec::push(&mut x,vec::len(&x));return;}",
        "conflicting borrow",
    );
    session.reject(
        "fn f(x:&Vec<i64>,y:Vec<i64>){return;}
        fn main(){let x=vec::new();f(&x,x);return;}",
        "conflicting borrow",
    );
}

fn text_and_byte_streams(session: &Session) {
    session.trap("fn main(){io::write(256);return;}", "byte out of range");
    session.trap(
        r#"fn main()->i64{return text::byte("π",2);}"#,
        "text index out of bounds",
    );
    let bytes = [0, 255, 128, 2, 17, 0, 41, 12, 255, 4, 2, 3, 4, 5, 6, 7, 8];
    session.expect(
        include_str!("../examples/bytes.vela"),
        &bytes,
        &bytes.into_iter().rev().collect::<Vec<_>>(),
    );
    for bytes in [
        b"\xc0\x80".as_slice(),
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"\xf0",
        b"\x80",
    ] {
        let mut source = b"fn main(){return;} // ".to_vec();
        source.extend(bytes);
        session.reject_bytes(&source, "invalid UTF-8");
    }

    session.expect(
        r#"
        fn message()->str { return "π\0\n\r\t\"\\} //"; }
        fn echo(text_value:str) {
            io::println(text_value);
            io::println(text::len(text_value));
            io::print(text::byte(text_value, 1));
            return;
        }
        fn main(){echo(message()); return;}"#,
        b"",
        "π\0\n\r\t\"\\} //\n12\n128".as_bytes(),
    );
    session.reject(
        r#"fn main(){io::print("\q"); return;}"#,
        "unknown string escape",
    );
    session.reject(r#"fn main(){io::print("); return;}"#, "unterminated string");
    session.reject(
        r#"fn main(){assert "a" == "a"; return;}"#,
        "invalid comparison",
    );

    session.expect(
        "fn pair(a:i64,b:i64)->i64 {
            io::write(b); io::write(a); return a*10+b;
        }
        fn main(){
            io::print(pair(io::read(), io::read()));
            io::println(io::read());
            return;
        }",
        b"AB",
        b"BA716-1\n",
    );
    session.reject("fn main(){io::print(true);return;}", "invalid arguments");
    session.reject("fn main(){io::write();return;}", "invalid arguments");
    session.reject("fn main(){io::bad();return;}", "unknown builtin");

    #[cfg(target_os = "linux")]
    {
        session.expect("fn main(){io::print(123);return;}", b"", b"123");
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let flush = Command::new(session.work.path().join("program"))
            .stdout(full)
            .output()
            .unwrap();
        assert_eq!(flush.status.code(), Some(1), "{flush:?}");
        assert!(String::from_utf8_lossy(&flush.stderr).contains("output error"));
    }
}

fn fixed_width_integers(session: &Session) {
    session.expect(
        "fn copy(a:i8, b:u8, c:i16, d:u16, e:i32, f:u32, g:u64) -> u32 {
            assert i64(a) == -128 && i64(b) == 255;
            assert i64(c) == -32768 && i64(d) == 65535;
            assert i64(e) == -2147483648 && i64(g) == 42;
            return f;
        }
        fn main() -> i64 {
            let mut n:u32 = u32(0);
            n = copy(i8(-128), u8(255), i16(-32768), u16(65535), i32(-2147483648),
                     u32(0xffff_ffff), u64(42));
            return i64(n);
        }",
        b"",
        b"4294967295\n",
    );
    for expr in [
        "u8(-1)",
        "u8(256)",
        "i8(-129)",
        "i8(u8(128))",
        "u16(i8(-1))",
        "u16(65536)",
        "i16(-32769)",
        "i16(32768)",
        "u32(-1)",
        "u32(4294967296)",
        "i32(-2147483649)",
        "i32(u32(2147483648))",
        "u64(-1)",
        "u64(i8(-1))",
    ] {
        session.trap(
            &format!("fn main() {{let value = {expr}; return;}}"),
            "integer overflow",
        );
    }
    session.expect(
        "fn main() {
            let max:u64 = u64(18_446_744_073_709_551_615);
            assert max == u64(0xffff_ffff_ffff_ffff);
            assert max != u64(0);
            return;
        }",
        b"",
        b"",
    );
    session.expect(
        "fn high(n:u64) -> u64
            requires n > u64(0);
            ensures result >= u64(0x8000_0000_0000_0000);
        { return n; }
        fn main() -> i64 {
            let max = high(u64(0xffff_ffff_ffff_ffff));
            assert u64(1) < max && u64(0) <= max;
            assert i8(-1) < i8(127) && u8(255) > u8(127);
            return 42;
        }",
        b"",
        b"42\n",
    );
    for literal in [
        "18446744073709551615",
        "u64(18446744073709551616)",
        "u64(0x1_0000_0000_0000_0000)",
        "u64(9223372036854775808 + 0)",
        "u64((9223372036854775808))",
    ] {
        session.reject(
            &format!("fn main() {{ let n = {literal}; return; }}"),
            "integer out of range",
        );
    }
    for expr in [
        "i8(u64(0xffff_ffff_ffff_ffff))",
        "i64(u64(9223372036854775808))",
        "u32(u64(4294967296))",
    ] {
        session.trap(
            &format!("fn main() {{ let n = {expr}; return; }}"),
            "integer overflow",
        );
    }
    session.reject(
        "fn main() {let n=u64(0x_1); return;}",
        "invalid integer literal",
    );
    session.reject("fn main() {let n=u32(false); return;}", "expected integer");
    session.reject(
        "fn main() {let n:u16=u8(1); return;}",
        "binding type mismatch",
    );
    session.reject(
        "fn main() {let mut n:u8=u8(1); n=1; return;}",
        "assignment type mismatch",
    );
    session.reject(
        "fn main() {if i8(1)==u8(1) {} return;}",
        "invalid comparison",
    );
    session.reject(
        "fn main() {let x=u16(1); let y=&x; return;}",
        "expected vector to borrow",
    );
    session.reject(
        "fn main() {let n=vec::len(u8(1)); return;}",
        "expected vector borrow",
    );
    session.reject("fn main() {io::print(u8(1)); return;}", "invalid arguments");
    session.reject("fn main() -> i8 { return i8(42); }", "main must");
    session.reject(
        "fn f(n:u8){return;} fn main(){f(1);return;}",
        "argument type mismatch",
    );
    session.reject(
        "fn f()->i32{return 42;} fn main(){return;}",
        "return type mismatch",
    );
}

fn fixed_width_arithmetic(session: &Session) {
    session.expect(
        "fn add(a:i8, b:i8)->i8
            requires a >= i8(-100);
            ensures result == a + b;
        {return a+b;}
        fn main() -> i64 {
            assert add(i8(-3), i8(1)) == -i8(2);
            assert i32(-2147483647)-i32(1) == i32(-2147483648);
            assert -u8(0) == u8(0);
            let n = u32(65535);
            return i64(n * n);
        }",
        b"",
        b"4294836225\n",
    );
    for expr in [
        "i8(127)+i8(1)",
        "u8(0)-u8(1)",
        "-i16(-32768)",
        "-u16(1)",
        "u32(65536)*u32(65536)",
        "u32(4294967295)*u32(4294967295)",
        "u64(0)-u64(1)",
        "u64(0xffff_ffff_ffff_ffff)+u64(1)",
        "u64(0x8000_0000_0000_0000)*u64(2)",
        "-u64(0xffff_ffff_ffff_ffff)",
    ] {
        session.trap(
            &format!("fn main()->i64 {{return i64({expr});}}"),
            "integer overflow",
        );
    }
    session.expect(
        "fn main() -> i64 {
            let high = u64(0x8000_0000_0000_0000);
            let max = u64(0xffff_ffff_ffff_ffff);
            assert u64(9223372036854775807) + u64(1) == high;
            assert high * u64(1) == high;
            assert high - u64(1) == u64(9223372036854775807);
            assert i16(-29) / i16(6) == i16(-4) && i16(-29) % i16(6) == i16(-5);
            assert u16(65535) / u16(255) == u16(257);
            assert high / max == u64(0);
            assert max / high == u64(1);
            return i64(max % high);
        }",
        b"",
        b"9223372036854775807\n",
    );
    for op in ["/", "%"] {
        for (ty, min) in [("i8", -128), ("i16", -32768), ("i32", i32::MIN)] {
            let source = format!("fn main() {{let x={ty}({min}) {op} {ty}(-1);return;}}");
            session.trap(&source, "integer overflow");
        }
        session.trap(
            &format!("fn main() {{let x=u64(1) {op} u64(0);return;}}"),
            "division by zero",
        );
    }
}

fn fixed_width_bits(session: &Session) {
    session.expect(
        "fn main() -> i64 {
            assert ~u8(0) == u8(255) && ~i8(0) == i8(-1);
            assert ~u64(0) == u64(0xffff_ffff_ffff_ffff);
            assert i8(-128) & i8(-1) == i8(-128);
            assert (u8(240) | u8(3)) ^ u8(15) == u8(252);
            return i64(~u16(0));
        }",
        b"",
        b"65535\n",
    );
    session.expect(include_str!("../examples/integers.vela"), b"", b"42\n");
    let dynamic = "fn main() -> i64 {
        let high = u64(io::read()) << 63;
        let low = u8(io::read());
        return i64(high >> 63) + i64(low);
    }";
    session.expect(dynamic, &[1, 41], b"42\n");
    session.trap(dynamic, "integer overflow");
    session.expect(
        "fn main()->i64 {
            assert i8(1) << 7 == i8(-128);
            assert i8(-3) >> 1 == i8(-2);
            assert u16(0x8001) << 1 == u16(2);
            assert i16(1) << 15 == i16(-32768);
            assert i32(0x40000000) << 1 == i32(-2147483648);
            assert u32(0xffff_ffff) >> 31 == u32(1);
            assert u64(1) << 63 == u64(0x8000_0000_0000_0000);
            return i64(u64(0xffff_ffff_ffff_ffff) >> 63);
        }",
        b"",
        b"1\n",
    );
    for (ty, count) in [
        ("u8", 8),
        ("i8", -1),
        ("i16", 16),
        ("u16", 1_i64 << 32),
        ("i32", 32),
        ("u32", 63),
        ("u64", 64),
    ] {
        for op in ["<<", ">>"] {
            let source = format!("fn main() {{let x={ty}(1) {op} {count};return;}}");
            session.trap(&source, "shift count out of range");
        }
    }
    for expr in [
        "i8(1) + 1",
        "i8(1) & u8(1)",
        "u8(1) << u8(1)",
        "u8(1) >> i32(1)",
    ] {
        let source = format!("fn main() {{let x={expr};return;}}");
        session.reject(&source, "expected integer operands");
    }
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn the_c_backend_built_by_stage_two_reconstructs_the_native_fixed_point() {
    let output = Command::new("scripts/bootstrap-native.sh")
        .arg("--cross")
        .env("VELA", env!("CARGO_BIN_EXE_vela"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("C and direct ELF paths agree"), "{stdout}");
}

fn proof_measures_leave_no_instructions_or_literals(session: &Session) {
    let measure = format!(r#"decreases text::len("{}") / 0;"#, "x".repeat(4096));
    let src = format!(
        "fn main()->i64 {measure} {{
        let mut n=1;
        while n>0 {measure} {{ n=n-1; }}
        return n+42;
    }}"
    );
    session.expect(&src, b"", b"42\n");
    session.expect_erased(&src, &measure);
    session.reject_at_seed_offset(
        "fn f(x:&mut Vec<i64>) {while false decreases vec::get(x,vec::len(x)); {return;} return;} fn main(){return;}",
        "conflicting borrow",
    );
}
