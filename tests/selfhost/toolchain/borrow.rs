use super::{Command, Path, PathBuf, executable, fs, run, success, tools};

#[path = "../../support/axioms.rs"]
mod axioms;

#[test]
fn call_and_control_flow_rules_have_checked_proofs() {
    let names = [
        "Borrow.conflictsAgree",
        "Borrow.temporaryOrder",
        "Borrow.releaseRestores",
        "Borrow.joinExact",
        "Borrow.loopSafe",
    ];
    let mut proof = fs::read_to_string("proof/Borrow.lean").unwrap();
    proof.push_str("\nopen Borrow\n");
    nested_calls(|_, state, denied| {
        proof.push_str(&format!("example : {state} = {denied} := by decide\n"));
    });
    for name in names {
        proof.push_str(&format!("\n#print axioms {name}\n"));
    }
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("Borrow.lean");
    fs::write(&file, proof).unwrap();
    let replay = Command::new("lean")
        .arg("-DwarningAsError=true")
        .arg(file)
        .output()
        .unwrap();
    axioms::check(replay, &names);
}

const LIBRARY: &str = "
pub struct Pair { a:[i64;2], b:[i64;2] }
pub struct Packet { pair:Pair, tag:i64 }

pub fn take(x:Vec<i64>) {return;}
pub fn keep(x:Vec<i64>)->Vec<i64> {return x;}
pub fn change(s:&mut [i64])->i64 {
    return edit(&mut s[..s.len()],1,0);
}
pub fn snapshot(p:Packet, x:i64, y:i64)->i64 {return 100*p.pair.a[0]+10*x+y;}
pub fn read(s:&[i64], x:i64, y:i64)->i64 {return s[0]+x+y;}
pub fn edit(s:&mut [i64], x:i64, y:i64)->i64 {
    s[0]=s[0]+x+y;
    return s[0];
}";

fn project(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("ops/src")).unwrap();
    fs::write(dir.join("ops/src/lib.xeno"), LIBRARY).unwrap();
    fs::write(
        dir.join("ops/Xeno.toml"),
        "[package]\nname='ops'\nversion='1.0.0'\n",
    )
    .unwrap();
    fs::write(
        dir.join("Xeno.toml"),
        "[package]\nname='app'\nversion='1.0.0'\n[dependencies]\nops={path='ops'}\n",
    )
    .unwrap();
    fs::write(dir.join("src/main.xeno"), "fn main(){return;}").unwrap();
    success(run(dir, Path::new(env!("CARGO_BIN_EXE_xeno")), &["check"]));
    tools(dir)
}

fn check(dir: &Path, compiler: &Path, source: &str, issue: Option<&str>) {
    fs::write(dir.join("src/main.xeno"), source).unwrap();
    for tool in [Path::new(env!("CARGO_BIN_EXE_xeno")), compiler] {
        let out = run(dir, tool, &["check", "--locked", "--offline"]);
        if let Some(reason) = issue {
            let messages = if tool == compiler {
                &out.stdout
            } else {
                &out.stderr
            };
            assert_eq!(out.status.code(), Some(1), "{tool:?} {source} {out:?}");
            assert!(
                String::from_utf8_lossy(messages)
                    .trim_start()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .contains(reason),
                "{tool:?} {source} {out:?}"
            );
        } else {
            assert!(out.status.success(), "{tool:?} {source} {out:?}");
        }
    }
}

// Columns probe a read and write of the first root, then a read and write of the second.
// Each row gives the denied accesses during and after the nested read.
fn nested_calls(mut case: impl FnMut(&str, &str, bool)) {
    let first_shared = [false, true, false, false];
    let first_exclusive = [true, true, false, false];
    for (writer, inner, during, after) in [
        (false, 0, first_shared, first_shared),
        (false, 1, [false, true, false, true], first_shared),
        (true, 1, [true, true, false, true], first_exclusive),
    ] {
        let outer = if writer { "edit(&mut A" } else { "read(&A" };
        let other = if inner == 0 { "A" } else { "B" };
        let stack = format!("compact [⟨{inner},false,1⟩,⟨0,{writer},0⟩]");
        for (inside, denied) in [(true, during), (false, after)] {
            let live = if inside {
                stack.clone()
            } else {
                format!("release 2 ({stack})")
            };
            for (i, reject) in denied.into_iter().enumerate() {
                let root = i / 2;
                let name = if root == 0 { "A" } else { "B" };
                let exclusive = i % 2 == 1;
                let access = if exclusive { "edit(&mut " } else { "read(&" };
                let probe = format!("ops::{access}{name},1,0)");
                let args = if inside {
                    format!("ops::read(&{other},{probe},0),0")
                } else {
                    format!("ops::read(&{other},0,0),{probe}")
                };
                case(
                    &format!("ops::{outer},{args})"),
                    &format!("blocked ⟨{root},{exclusive},2⟩ (slot {root} ({live}))"),
                    reject,
                );
            }
        }
    }
}

#[test]
fn returning_from_a_nested_call_releases_only_its_own_borrows() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = project(dir);
    nested_calls(|call, _, denied| {
        for (a, b) in [
            ("p.pair.a", "q.pair.b"),
            ("s[..s.len()]", "t[..]"),
            ("v[..]", "w[..vec::len(&w)]"),
        ] {
            let call = call.replace("A", a).replace("B", b);
            let source = format!(
                "fn exercise(s:&mut [i64],t:&mut [i64])->i64 {{
                    let mut p=ops::Packet{{pair:ops::Pair{{a:[1,2],b:[3,4]}},tag:5}};
                    let mut q=p;
                    let mut v=vec::new(); vec::push(&mut v,1);
                    let mut w=vec::new(); vec::push(&mut w,3);
                    return {call};
                }}
                fn main()->i64 {{
                    let mut x=[1,2]; let mut y=[3,4];
                    return exercise(&mut x,&mut y);
                }}"
            );
            check(
                dir,
                &compiler,
                &source,
                denied.then_some("conflicting borrow"),
            );
        }
    });
}

#[test]
fn only_live_arms_must_write_but_even_a_returning_arm_can_read_the_next_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = project(dir);
    let previous = Some("previous iteration");
    let replace = "v=vec::new();";
    for (arm, issue) in [
        ("v=ops::keep(vec::new());", None),
        ("return;", None),
        ("ops::take(v);v=vec::new();", previous),
        ("ops::take(v);return;", previous),
        ("ops::take(v);", Some("use of moved vector")),
        ("while false {v=vec::new();}", previous),
        ("while false {let n=vec::len(&v);} v=vec::new();", previous),
        ("v=vec::new();while false {let n=vec::len(&v);}", None),
    ] {
        for (yes, no) in [(arm, replace), (replace, arm)] {
            let program = format!(
                "fn main() {{
                let mut v=vec::new();
                while io::read()>=0 {{
                    if io::read()==0 {{ {yes} }} else {{ {no} }}
                    ops::take(v);
                }}
                return;
            }}"
            );
            check(dir, &compiler, &program, issue);
        }
    }
}

#[test]
fn by_value_arguments_keep_their_snapshot_across_mutating_reborrows_and_moves() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = project(dir);
    fs::write(
        dir.join("src/main.xeno"),
        "
      fn marked(s:&mut [i64])->i64 {
        io::write(64+s[0]);
        return ops::change(s);
      }
      fn main()->i64 {
        let mut p=ops::Packet{pair:ops::Pair{a:[1,2],b:[3,4]},tag:5};
        let q=p;
        io::println(ops::snapshot(p,marked(&mut p.pair.a),marked(&mut p.pair.a)));
        assert p.pair.a[0]==3 && q.pair.a[0]==1;
        let mut v=vec::new();
        vec::push(&mut v,1);
        let mut i=0;
        while i<3 {
            let moved=ops::keep(v);
            if i==1 {ops::take(moved);v=vec::new();vec::push(&mut v,3);}
            else {v=moved;}
            io::println(marked(&mut v[..vec::len(&v)]));
            i=i+1;
        }
        return vec::pop(&mut v);
      }",
    )
    .unwrap();
    let expected = b"AB123\nA2\nC4\nD5\n5\n";
    let node = executable("node");
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    for (label, tool) in [
        ("seed", Path::new(env!("CARGO_BIN_EXE_xeno"))),
        ("self", compiler.as_path()),
    ] {
        let cache = tempfile::tempdir().unwrap();
        let invoke = |args: &[&str]| {
            if tool == compiler {
                return success(run(dir, tool, args));
            }
            success(
                Command::new(tool)
                    .current_dir(dir)
                    .args(args)
                    .env("XDG_CACHE_HOME", cache.path())
                    .env_remove("XENO_CACHE_DIR")
                    .output()
                    .unwrap(),
            )
        };
        assert_eq!(invoke(&["run", "--locked"]), expected);
        let mut jit = vec!["run", "--locked", "--jit"];
        if tool == compiler {
            jit.extend(["--node", node.to_str().unwrap()]);
        }
        assert_eq!(invoke(&jit), expected);
        for mode in ["direct", "release", "wasm"] {
            let target = format!("{label}-{mode}");
            let mut args = vec!["build", "--locked", "-o", &target];
            if mode == "wasm" {
                args.extend(["--emit", "wasm"]);
            }
            if mode == "release" {
                args.push("--release");
                if tool == compiler {
                    args.extend(["--cc", cc.to_str().unwrap()]);
                }
            }
            invoke(&args);
            let output = if mode == "wasm" {
                let runner = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/wasm.cjs");
                run(dir, &node, &["--liftoff-only", runner, &target])
            } else {
                run(dir, &dir.join(&target), &[])
            };
            assert_eq!(success(output), expected, "{label} {mode}");
        }
    }
}

#[test]
fn a_conflicting_sibling_field_is_rejected_at_the_same_source_byte_on_every_path() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = project(dir);
    let source = "fn main()->i64 {let mut p=ops::Packet{pair:ops::Pair{a:[1,2],b:[3,4]},tag:5};return ops::edit(&mut p.pair.a,ops::change(&mut p.pair.b),0);}";
    let at = source.find("&mut p.pair.b").unwrap();
    fs::write(dir.join("src/main.xeno"), source).unwrap();
    for args in [
        &["run", "--locked"][..],
        &["run", "--locked", "--jit"],
        &["build", "--locked", "-o", "bad"],
        &["build", "--locked", "--emit", "wasm", "-o", "bad"],
        &["build", "--locked", "--release", "-o", "bad"],
        &["verify", "--locked"],
    ] {
        let seed = run(dir, Path::new(env!("CARGO_BIN_EXE_xeno")), args);
        let driver = run(dir, &compiler, args);
        let expected = format!("src/main.xeno:1:{}: error: conflicting borrow", at + 1);
        let diagnostic = format!("#error byte {} conflicting borrow", LIBRARY.len() + 1 + at);
        assert_eq!(seed.status.code(), Some(1), "{args:?} {seed:?}");
        assert_eq!(driver.status.code(), Some(1), "{args:?} {driver:?}");
        assert!(
            String::from_utf8_lossy(&seed.stderr).contains(&expected),
            "{args:?} {seed:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&driver.stdout).trim(),
            diagnostic,
            "{args:?}"
        );
        assert!(!dir.join("bad").exists());
    }
}

#[test]
fn entry_observations_and_postconditions_have_separate_call_borrows() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let solver = executable("z3");
    let verify = [
        "verify",
        "capture.xeno",
        "--total",
        "--solver",
        solver.to_str().unwrap(),
    ];
    let source = "
        fn change(v:&mut Vec<i64>)->i64
            requires vec::len(v)==2;
            requires vec::get(&v,0)==1;
            requires vec::get(&v,vec::len(&v)-1)==20;
            modifies v[vec::get(&v,vec::len(&v)-2)..vec::len(v)];
            ensures vec::len(v)==old(vec::len(v));
            ensures vec::get(v,old(vec::len(v))-1)==result;
            ensures result==old(vec::get(&v,vec::len(&v)-1))+22;
            decreases vec::get(&v,vec::len(&v)-1);
        {
            let x=vec::get(&v,vec::len(&v)-1);
            vec::set(v,1,x+22);
            return x+22;
        }
        fn main()->i64 ensures result==42; {
            let mut v=vec::new();
            vec::push(&mut v,1);
            vec::push(&mut v,20);
            return change(&mut v);
        }";
    fs::write(dir.join("capture.xeno"), source).unwrap();
    xeno::compile(source).unwrap().verify_total().unwrap();
    let report = success(run(dir, &compiler, &verify));
    assert!(String::from_utf8_lossy(&report).contains("total correctness"));
    assert_eq!(
        success(run(dir, &compiler, &["run", "capture.xeno"])),
        b"42\n"
    );
    for (from, to) in [
        (
            "requires vec::get(&v,vec::len",
            "requires vec::get(v,vec::len",
        ),
        ("modifies v[vec::get(&v", "modifies v[vec::get(v"),
        ("old(vec::len(v))-1", "vec::len(v)-1"),
        ("old(vec::get(&v", "old(vec::get(v"),
        ("decreases vec::get(&v", "decreases vec::get(v"),
    ] {
        let bad = source.replace(from, to);
        let err = xeno::compile(&bad).unwrap_err();
        assert!(err.message.contains("conflicting borrow"), "{bad} {err:?}");
        fs::write(dir.join("capture.xeno"), &bad).unwrap();
        let out = run(dir, &compiler, &verify);
        assert_eq!(out.status.code(), Some(1), "{bad} {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            format!("#error byte {} conflicting borrow", err.offset.unwrap()),
            "{bad}"
        );
    }
}
