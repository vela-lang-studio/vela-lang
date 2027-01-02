use super::{emit, refused, replay, run, verifier};
use std::{fs, path::Path, process::Command};

fn inspect(dir: &Path, replies: &str) -> String {
    fs::write(dir.join("answers"), replies).unwrap();
    let out = run(Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--inspect", "answers"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn self_hosted_counterexamples() {
    let work = verifier("verify");
    scalar(work.path());
    decode(work.path());
    nested_fields(work.path());
    fixed_arrays(work.path());
    aggregate_budget(work.path());
    unknown(work.path());
}

#[test]
fn indexed_counterexamples_use_the_first_failing_access() {
    let work = verifier("verify");
    access(work.path());
    writes(work.path());
    indexed_values(work.path());
    repeated_operand(work.path());
    earlier_failure(work.path());
}

fn scalar(dir: &Path) {
    let source = "fn main(){return;}
        fn successor(x:i64)->i64 ensures result>x; {return x+1;}";
    let full = emit(dir, source);
    let replies = replay(dir, &full);
    let prefix = inspect(dir, &replies);
    let (script, terms) = prefix.split_once("(get-value ").unwrap();
    assert!(full.starts_with(script) && script.ends_with("(check-sat)\n"));
    assert_eq!(script.matches("(check-sat)").count(), 3);
    assert_eq!(terms, "(v1))\n");
    assert_eq!(
        replay(dir, &prefix),
        "sat\nsat\nsat\n((v1 #x7fffffffffffffff))\n"
    );
    refused(
        super::check(dir, &replies),
        "integer overflow obligation counterexample",
    );
}

fn diagnose(dir: &Path, model: &str) -> std::process::Output {
    fs::write(dir.join("model"), model).unwrap();
    Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--diagnose", "answers", "model"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn decode(dir: &Path) {
    let source = "fn main(){return;}
        fn projection(flag:bool, tiny:i8, small:u16, neg:i64, all:u64)
            requires flag;
            requires tiny==i8(-128);
            requires small==u16(65535);
            requires neg == -9223372036854775808;
            requires all==~u64(0);
        {assert false;return;}";
    let answers = replay(dir, &emit(dir, source));
    let model = replay(dir, &inspect(dir, &answers));
    let msg = "assertion obligation counterexample in projection(flag=true, tiny=-128, small=65535, neg=-9223372036854775808, all=18446744073709551615)";
    let pos = source.find("false").unwrap();
    refused(diagnose(dir, &model), &format!("byte {pos} {msg}"));
    refused(super::solve(dir, source), msg);
    refused(super::total(dir, source), msg);
    for wrong in [
        model.replacen("sat\n", "unsat\n", 1),
        model.replace("#x80", "#x0"),
        model.replace("true", "truth"),
        model.replace("v1 ", "v2 "),
        model.replace("#x80", "#xgz"),
        model.lines().take(2).collect::<Vec<_>>().join("\n"),
        format!("{model}extra\n"),
    ] {
        refused(diagnose(dir, &wrong), "invalid z3 counterexample");
    }
}

fn unknown(dir: &Path) {
    let source = include_str!("../../proof/examples/successor.xeno");
    let full = emit(dir, source);
    let good = replay(dir, &full);
    assert_eq!(inspect(dir, &good), "checked 3 scalar obligations\n");
    refused(diagnose(dir, &good), "no failed obligation to diagnose");
    let replies = "sat\nunknown\nunsat\n";
    let query = inspect(dir, replies);
    let script = query.strip_suffix("(get-info :reason-unknown)\n").unwrap();
    assert!(full.starts_with(script) && script.ends_with("(check-sat)\n"));
    assert_eq!(script.matches("(check-sat)").count(), 2);
    for (response, reason) in [
        (
            "sat\nunknown\n(:reason-unknown \"timeout\")\n",
            "solver timeout",
        ),
        (
            "sat\nunknown\n(:reason-unknown \"incomplete\")\n",
            "solver returned unknown",
        ),
        (
            "sat\nunknown\n(:reason-unknown \"timeout\")\nextra\n",
            "solver returned unknown",
        ),
        (
            "unsat\nunknown\n(:reason-unknown \"timeout\")\n",
            "solver returned unknown",
        ),
    ] {
        refused(diagnose(dir, response), reason);
    }
}

fn nested_fields(dir: &Path) {
    let source = "struct Inner { code: i8, size: u16, limit: u64 }
        struct Packet { tag: u8, inner: Inner, delta: i64 }
        fn main(){ return; }
        fn before(x:i16) { assert x==x; return; }
        fn probe(flag:bool, item:Packet, after:i32)
            requires flag;
            requires item.tag==u8(37);
            requires item.inner.code==i8(-128);
            requires item.inner.size==u16(65535);
            requires item.inner.limit==~u64(0);
            requires item.delta == -9223372036854775808;
            requires after==i32(-97);
        { assert false; return; }";
    let msg = concat!(
        "assertion obligation counterexample in probe(flag=true, item.tag=37, ",
        "item.inner.code=-128, item.inner.size=65535, item.inner.limit=18446744073709551615, ",
        "item.delta=-9223372036854775808, after=-97)"
    );
    let model = compare_inputs(dir, source, msg);
    let pos = source.find("false").unwrap();
    for wrong in [
        model.replacen("sat\n", "unsat\n", 1),
        model.replacen("#x0000000000000008", "#x0000000000000009", 1),
        model.replacen("extract 7 0", "extract 8 0", 1),
        model.replacen("(e", "(f", 1),
        model.replacen(" #x80))", " #x0080))", 1),
        model.replacen(" #xffff))", " #xffgx))", 1),
        model[..model.find(" #xffff))").unwrap()].to_owned(),
        format!("{model}extra\n"),
    ] {
        assert_ne!(wrong, model);
        let out = diagnose(dir, &wrong);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} invalid z3 counterexample\n").as_bytes()
        );
    }
}

fn fixed_arrays(dir: &Path) {
    let source = "struct Window { before:u8, values:[i16;3], after:u32 }
        struct Frame { tag:i8, inner:Window, tail:u64 }
        fn main(){return;}
        fn read(xs:[i32;2], frame:Frame)
            requires xs[0]==i32(-2147483648) && xs[1]==i32(31);
            requires frame.tag==i8(-5) && frame.inner.before==u8(255);
            requires frame.inner.values[0]==i16(-32768);
            requires frame.inner.values[1]==i16(7);
            requires frame.inner.values[2]==i16(-1);
            requires frame.inner.after==u32(4294967295);
            requires frame.tail==u64(11);
        {
            let mut copy=frame;
            copy.inner.values[1]=i16(9);
            assert copy.inner.values[1]==frame.inner.values[1];
            return;
        }";
    let msg = concat!(
        "assertion obligation counterexample in read(xs[0]=-2147483648, xs[1]=31, ",
        "frame.tag=-5, frame.inner.before=255, frame.inner.values[0]=-32768, ",
        "frame.inner.values[1]=7, frame.inner.values[2]=-1, frame.inner.after=4294967295, ",
        "frame.tail=11)"
    );
    compare_inputs(dir, source, msg);
}

fn compare_inputs(dir: &Path, source: &str, msg: &str) -> String {
    let seed = xeno::compile(source).unwrap().verify().unwrap_err();
    assert_eq!(seed.message, msg);
    replay_model(dir, source, msg).0
}

fn replay_model(dir: &Path, source: &str, msg: &str) -> (String, usize) {
    let full = emit(dir, source);
    let answers = replay(dir, &full);
    let query = inspect(dir, &answers);
    let (prefix, _) = query.split_once("(get-value ").unwrap();
    assert!(full.starts_with(prefix) && prefix.ends_with("(check-sat)\n"));
    let model = replay(dir, &query);
    refused(diagnose(dir, &model), msg);
    refused(super::total(dir, source), msg);
    (model, query.matches("(get-value ").count())
}

fn aggregate_budget(dir: &Path) {
    for (n, fields) in [
        (62, ", p.a=7, p.b=-8"),
        (63, ", p.a=7"),
        (64, ""),
        (65, ""),
        (65536, ""),
    ] {
        let source = format!(
            "struct Pair {{ a:u8, b:i8 }}
             fn capped(xs:[u8;{n}], p:Pair, flag:bool)
                 requires p.a==u8(7) && p.b==i8(-8) && flag;
             {{ assert false; return; }}
             fn main(){{return;}}"
        );
        let full = emit(dir, &source);
        let answers = replay(dir, &full);
        let query = inspect(dir, &answers);
        assert_eq!(query.matches("(get-value ").count(), 65);
        let model = replay(dir, &query);
        let output = diagnose(dir, &model);
        let omitted = if n > 62 {
            ", ... (additional fields or elements omitted)"
        } else {
            ""
        };
        refused(output, &format!("{fields}, flag=true{omitted})"));
    }
}

fn access(dir: &Path) {
    let source = "fn main(){
        let mut xs=vec::new();
        vec::push(&mut xs,7);
        let mut positions=vec::new();
        vec::push(&mut positions,1);
        let bad=vec::get(&xs,vec::pop(&mut positions));
        let later=vec::get(&positions,-2);
        return;
    }";
    let model = compare_access(dir, source, "vector", "main() [index=1, length=1]", 2);
    let pos = source.find("vec::get").unwrap();
    let (prefix, terms) = model.split_once("((").unwrap();
    let (index, size) = terms.split_once("\n").unwrap();
    for wrong in [
        model.replacen("sat\n", "unsat\n", 1),
        model.replacen("#x0000000000000001", "#x0000000000000000", 1),
        model.replace("#x0000000000000001", "#xffffffffffffffff"),
        model.replacen("#x0000000000000001", "#x00000001", 1),
        format!("{prefix}{size}(({index}\n"),
        format!("{prefix}(({index}\n"),
        format!("{model}extra\n"),
    ] {
        let out = diagnose(dir, &wrong);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} invalid z3 counterexample\n").as_bytes()
        );
    }
}

fn compare_access(dir: &Path, source: &str, kind: &str, expected: &str, terms: usize) -> String {
    let seed = xeno::compile(source).unwrap().verify().unwrap_err();
    assert_eq!(
        seed.message,
        format!("{kind} index out of bounds obligation counterexample in {expected}")
    );
    let message = format!("{kind} index obligation counterexample in {expected}");
    let (model, count) = replay_model(dir, source, &message);
    assert_eq!(count, terms);
    model
}

fn writes(dir: &Path) {
    let source = "fn main(){return;}
        fn set(i:i64) requires i==3; {
            let mut xs=vec::new(u16);
            vec::push(&mut xs,u16(7));
            vec::push(&mut xs,u16(8));
            let last=vec::pop(&mut xs);
            vec::set(&mut xs,i-1,last);
            return;
        }";
    compare_access(dir, source, "vector", "set(i=3) [index=2, length=1]", 3);
}

fn indexed_values(dir: &Path) {
    let source = "fn main(){
        let a=[u16(42);5];
        let value=(&a[2..4])[2];
        return;
    }";
    compare_access(dir, source, "array", "main() [index=2, length=2]", 2);
    let source = "struct Frame {data:[u8;3]}
        fn main(){
            let mut f=Frame{data:[u8(1);3]};
            f.data[4294967296]=u8(2);
            return;
        }";
    compare_access(
        dir,
        source,
        "array",
        "main() [index=4294967296, length=3]",
        2,
    );
    let source = r#"fn main(){let x=text::byte("é\0",-9223372036854775808);return;}"#;
    compare_access(
        dir,
        source,
        "text",
        "main() [index=-9223372036854775808, length=3]",
        2,
    );
}

fn repeated_operand(dir: &Path) {
    let source = "fn main(){
        let xs=vec::new();
        let value=vec::get(&xs,vec::len(&xs));
        return;
    }";
    let model = compare_access(dir, source, "vector", "main() [index=0, length=0]", 1);
    let (_, value) = model.split_once("((").unwrap();
    let extra = format!(
        "{model}(({}",
        value.replace("#x0000000000000000", "#x0000000000000001")
    );
    refused(diagnose(dir, &extra), "invalid z3 counterexample");
    let source = "fn main(){return;}
        fn pick(i:i64) requires i==3; {
            let xs=vec::new();
            let value=vec::get(&xs,i);
            return;
        }";
    compare_access(dir, source, "vector", "pick(i=3) [index=3, length=0]", 2);
}

fn earlier_failure(dir: &Path) {
    let source = "fn main(){assert false;let xs=[1,2];let bad=xs[3];return;}";
    let full = emit(dir, source);
    let answers = replay(dir, &full);
    let query = inspect(dir, &answers);
    assert!(!query.contains("(get-value "));
    let out = diagnose(dir, &replay(dir, &query));
    refused(out, "assertion obligation counterexample in main()\n");
    let query = inspect(dir, "sat\nunsat\nunknown\n");
    assert!(query.ends_with("(get-info :reason-unknown)\n"));
    assert!(!query.contains("(get-value "));
    let timeout = "sat\nunsat\nunknown\n(:reason-unknown \"timeout\")\n";
    refused(diagnose(dir, timeout), "solver timeout");
}

#[test]
fn sequence_counterexamples_show_the_original_input() {
    let work = verifier("verify");
    entry_vectors(work.path());
    entry_slice(work.path());
    entry_text(work.path());
    mixed_inputs(work.path());
    truncated_inputs(work.path());
}

fn entry_vectors(dir: &Path) {
    let source = "fn main(){return;}
        fn take(xs:&mut Vec<i16>, i:i64)
            requires vec::len(xs)==2;
            requires vec::get(xs,0)==i16(-32768);
            requires vec::get(xs,1)==i16(42);
            requires i==1;
        {
            let last=vec::pop(xs);
            let bad=vec::get(xs,i);
            return;
        }";
    compare_access(
        dir,
        source,
        "vector",
        "take(len(xs)=2, xs[0]=-32768, xs[1]=42, i=1) [index=1, length=1]",
        7,
    );
    let source = "fn main(){return;}
        fn empty(xs:&Vec<u8>) requires vec::len(xs)==0; {
            let bad=vec::get(xs,vec::len(xs));
            return;
        }";
    compare_access(
        dir,
        source,
        "vector",
        "empty(len(xs)=0) [index=0, length=0]",
        5,
    );
}

fn entry_slice(dir: &Path) {
    let source = "fn main(){return;}
        fn store(xs:&mut [u64], i:i64) requires xs.len()==5 && i==9000;
            requires xs[0]==~u64(0) && xs[1]==u64(1) && xs[2]==u64(2) && xs[3]==u64(3);
        { xs[i]=u64(4); return; }";
    let model = compare_access(
        dir,
        source,
        "array",
        "store(len(xs)=5, xs[0]=18446744073709551615, xs[1]=1, xs[2]=2, xs[3]=3, i=9000) [index=9000, length=5]",
        6,
    );
    for size in ["#x0000000000002001", "#xffffffffffffffff"] {
        let wrong = model.replacen("#x0000000000000005", size, 1);
        refused(diagnose(dir, &wrong), "invalid z3 counterexample");
    }
}

fn entry_text(dir: &Path) {
    let source = "fn main(){return;}
        fn inspect(s:str) requires text::len(s)==2;
            requires text::byte(s,0)==195 && text::byte(s,1)==169;
        { let bad=text::byte(s,2); return; }";
    let model = compare_access(
        dir,
        source,
        "text",
        "inspect(len(s)=2, byte(s, 0)=195, byte(s, 1)=169) [index=2, length=2]",
        7,
    );
    for wrong in [
        model.replacen("#x00000000000000c3", "#x0000000000000100", 1),
        model.replacen("text_byte", "select", 1),
        model.replacen("#xffffffffffffffff", "#x0000000000000000", 1),
        model.replacen("#x0000000000000003)", "#x0000000000000002)", 1),
    ] {
        assert_ne!(wrong, model);
        refused(diagnose(dir, &wrong), "invalid z3 counterexample");
    }
}

fn mixed_inputs(dir: &Path) {
    let source = "struct Packet { name:u8, items:[i16;2] }
        fn main(){return;}
        fn probe(a:bool, s:str, p:Packet, xs:&Vec<u64>, ys:&[i8], b:i64)
            requires a && b==5;
            requires text::len(s)==2;
            requires text::byte(s,0)==195 && text::byte(s,1)==169;
            requires p.name==u8(9) && p.items[0]==i16(-77) && p.items[1]==i16(45);
            requires vec::len(xs)==1 && vec::get(xs,0)==~u64(0);
            requires ys.len()==1 && ys[0]==i8(-128);
        {assert false;return;}";
    let expected = concat!(
        "assertion obligation counterexample in probe(a=true, len(s)=2, byte(s, 0)=195, ",
        "byte(s, 1)=169, p.name=9, p.items[0]=-77, p.items[1]=45, len(xs)=1, ",
        "xs[0]=18446744073709551615, len(ys)=1, ys[0]=-128, b=5)"
    );
    let model = compare_inputs(dir, source, expected);
    let (last, _) = model.rsplit_once("(((_ extract 7 0)").unwrap();
    refused(diagnose(dir, last), "invalid z3 counterexample");
}

fn truncated_inputs(dir: &Path) {
    let source = "fn main(){return;}
        fn capped(xs:[u8;65536], v:&Vec<i64>, flag:bool, ys:&[u16], s:str)
            requires vec::len(v)==1 && vec::get(v,0)==-9;
            requires flag && ys.len()==0 && text::len(s)==1 && text::byte(s,0)==65;
        {assert false;return;}";
    let query = inspect(dir, &replay(dir, &emit(dir, source)));
    assert_eq!(query.matches("(get-value ").count(), 64 + 3 * 5 + 1);
    let suffix = concat!(
        "len(v)=1, v[0]=-9, flag=true, len(ys)=0, len(s)=1, byte(s, 0)=65, ",
        "... (additional fields or elements omitted))"
    );
    let seed = xeno::compile(source).unwrap().verify().unwrap_err();
    assert!(seed.message.ends_with(suffix), "{seed:?}");
    refused(diagnose(dir, &replay(dir, &query)), suffix);
}
