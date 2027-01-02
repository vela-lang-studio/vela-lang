use super::{EXAMPLES, run, verifier};
use crate::refused;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn caller(dir: &Path) {
    let source = fs::read_to_string(dir.join("verify.xeno")).unwrap();
    let entry = include_str!("../../bootstrap/targets/certificate")
        .lines()
        .last()
        .unwrap();
    let stream = fs::read_to_string(Path::new("bootstrap").join(entry)).unwrap();
    assert!(source.contains(&stream));
    let library = source.replacen(
        &stream,
        r#"
pub fn candidate(input:Vec<i64>)->Vec<u8> {
    return certificate_object(input);
}
pub fn theorem(input:Vec<i64>, object:&Vec<u8>, proof:&Vec<u8>, automatic:bool)->Vec<i64> {
    return certificate_theorem(input,object,proof,automatic);
}
pub fn report(input:Vec<i64>, data:&Vec<u8>)->Vec<i64> {
    return certificate_report(input,data);
}
"#,
        1,
    );
    let app = r#"
fn show(bytes:Vec<i64>) {
    let mut i=0;
    while i<vec::len(&bytes) { io::write(vec::get(&bytes,i)); i=i+1; }
    return;
}
fn duplicate(source:&Vec<i64>)->Vec<i64> {
    let mut copy=vec::new();
    let mut i=0;
    while i<vec::len(source) { vec::push(&mut copy,vec::get(source,i)); i=i+1; }
    return copy;
}
fn take()->Vec<u8> {
    let mut bytes=vec::new(u8);
    let mut b=io::read();
    while b>0 { vec::push(&mut bytes,u8(b)); b=io::read(); }
    return bytes;
}
fn main() {
    let mut source=vec::new();
    let mut b=io::read();
    while b>0 { vec::push(&mut source,b); b=io::read(); }
    let proof=take();
    let automatic=take();
    let report=take();
    let mut object=vec::new(u8);
    b=io::read();
    while b>=0 { vec::push(&mut object,u8(b)); b=io::read(); }

    let candidate=cert::candidate(duplicate(&source));
    let hand=cert::theorem(duplicate(&source),&object,&proof,false);
    let auto=cert::theorem(duplicate(&source),&object,&automatic,true);
    let summary=cert::report(source,&report);

    let mut i=0;
    while i<vec::len(&candidate) { io::write(i64(vec::get(&candidate,i))); i=i+1; }
    show(hand);
    show(auto);
    show(summary);
    return;
}
"#;
    let project = format!(
        "#!xeno-project-v1\n2\ncert {} 0\n{library}\napp {} 1 0\n{app}\n",
        library.len(),
        app.len()
    );
    fs::write(dir.join("caller.xeno"), project).unwrap();
    let result = run(Command::new(dir.join("stage2"))
        .env("PATH", "/nonexistent")
        .stdin(fs::File::open(dir.join("caller.xeno")).unwrap()));
    fs::write(dir.join("caller"), result.stdout).unwrap();
    fs::set_permissions(dir.join("caller"), fs::Permissions::from_mode(0o700)).unwrap();
}

fn invoke(
    dir: &Path,
    source: &[u8],
    proof: &[u8],
    automatic: &[u8],
    report: &[u8],
    object: &[u8],
) -> std::process::Output {
    fs::write(
        dir.join("packet"),
        [
            source,
            &[0],
            proof,
            &[0],
            automatic,
            &[0],
            report,
            &[0],
            object,
        ]
        .concat(),
    )
    .unwrap();
    Command::new(dir.join("caller"))
        .args(["irrelevant", "host", "options"])
        .env("PATH", "/nonexistent")
        .stdin(fs::File::open(dir.join("packet")).unwrap())
        .output()
        .unwrap()
}

#[test]
fn certificates_are_available_to_other_xeno_packages() {
    let work = verifier("certificate");
    let dir = work.path();
    caller(dir);
    for &(name, counted) in EXAMPLES {
        compare(dir, name, counted);
    }
}

fn compare(dir: &Path, name: &str, counted: bool) {
    let src_path = format!("proof/examples/{name}.xeno");
    let source = fs::read(&src_path).unwrap();
    let proof_path = format!("proof/examples/{name}.lean");
    let proof = fs::read(&proof_path).unwrap();
    let stream = |args: &[&str]| {
        run(Command::new(dir.join("certificate"))
            .args(args)
            .stdin(fs::File::open(&src_path).unwrap()))
        .stdout
    };
    let candidate = stream(&["--object"]);
    let path = dir.join("candidate.o");
    let file = path.to_str().unwrap();
    fs::write(&path, &candidate).unwrap();
    let hand = stream(&[file, &proof_path]);
    let auto = stream(&["--translate", file]);
    let mut report = String::from("'Xeno.object_correct' does not depend on any axioms\n");
    let expected = if counted {
        for theorem in [
            "countCorrect",
            "countBound",
            "returnWithCount",
            "countStable",
        ] {
            report.push_str(&format!(
                "'Xeno.Loop.{theorem}' depends on axioms: [propext]\n"
            ));
        }
        "checked Lean axiom reports for 5 theorems\n"
    } else {
        "checked Lean axiom reports for 1 theorem\n"
    };
    let report = report.as_bytes();
    let actual = invoke(dir, &source, &proof, &[], report, &candidate);
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "{actual:?}"
    );
    assert!(
        actual.stdout == [&candidate[..], &hand, &auto, expected.as_bytes()].concat(),
        "different certificate for {name}"
    );
    if name != "successor" {
        return;
    }
    refused(
        invoke(dir, &source, &proof, &proof, report, &candidate),
        "unexpected proof for automatic translation",
    );
    refused(
        invoke(dir, &source, &[0xff], &[], report, &candidate),
        "invalid UTF-8",
    );
    let banned = b"'Xeno.object_correct' depends on axioms: [sorryAx]\n";
    refused(
        invoke(dir, &source, &proof, &[], banned, &candidate),
        "unapproved Lean axiom",
    );
    let mut changed = candidate.clone();
    changed[0] ^= 1;
    refused(
        invoke(dir, &source, &proof, &[], report, &changed),
        "certified object mismatch",
    );

    // The ELF envelope is intact. Both theorems must reflect this exact
    // instruction change, which the independent Lean replay rejects.
    changed[0] ^= 1;
    changed[64] ^= 1;
    let reflected = invoke(dir, &source, &proof, &[], report, &changed);
    assert!(reflected.status.success() && reflected.stderr.is_empty());
    assert!(reflected.stdout.starts_with(&candidate));
    let lean = std::str::from_utf8(&reflected.stdout[candidate.len()..]).unwrap();
    let text = format!("def text : List Nat := instructionBytes[{}, ", changed[64]);
    assert_eq!(lean.matches(&text).count(), 2);
}
