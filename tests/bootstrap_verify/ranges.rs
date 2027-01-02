use super::{checked, emit, refused, solve, total};
use std::path::Path;

pub(super) fn direct(dir: &Path) {
    let program = "fn main(){return;}
        fn update(xs:&mut Vec<i64>) requires vec::len(xs)==2;
            modifies xs[0..1];
            {vec::set(xs,0,7);return;}";
    checked(dir, program);
    for range in ["0..3", "1..0", "-1..1", "1..-1"] {
        let invalid = program
            .replace("0..1", range)
            .replace("vec::set(xs,0,7);", "");
        refused(
            solve(dir, &invalid),
            "invalid modifies range obligation counterexample",
        );
    }
    for update in [
        "vec::set(xs,1,7);",
        "let n=vec::pop(xs);",
        "vec::push(xs,1);",
    ] {
        let invalid = program.replace("vec::set(xs,0,7);", update);
        refused(
            solve(dir, &invalid),
            "write outside modifies range obligation counterexample",
        );
        checked(
            dir,
            &invalid.replace(update, &format!("if vec::len(xs)!=2 {{ {update} }}")),
        );
    }
    // Bounds are saved before any write. Re-reading xs[0] after the store is unsound.
    let frozen = program
        .replace(
            "modifies xs[0..1];",
            "requires vec::get(xs,0)==1; modifies xs[0..vec::get(xs,0)];",
        )
        .replace("0,7);", "0,2); vec::set(xs,1,7);");
    refused(
        solve(dir, &frozen),
        "write outside modifies range obligation counterexample",
    );
}

pub(super) fn forwarding(dir: &Path) {
    let source = "fn main(){return;}
        fn replace(xs:&mut Vec<i64>,i:i64)
            requires 0<=i && i<vec::len(xs);
            modifies xs[i..i+1];
            ensures vec::len(xs)==old(vec::len(xs));
            ensures vec::get(xs,i)==42;
        {vec::set(xs,i,42);return;}
        fn no_op(xs:&mut Vec<i64>) modifies xs[0..0]; {return;}
        fn caller(xs:&mut Vec<i64>,i:i64)
            requires 1<=i && i<vec::len(xs);
            modifies xs[1..vec::len(xs)];
            ensures vec::len(xs)==old(vec::len(xs));
            ensures vec::get(xs,0)==old(vec::get(xs,0));
            ensures vec::get(xs,i)==42;
        {no_op(xs); replace(xs,i); return;}";
    checked(dir, source);
    for bad in [
        source.replace("replace(xs,i)", "replace(xs,0)"),
        source.replace("modifies xs[i..i+1];", ""),
    ] {
        refused(
            solve(dir, &bad),
            "call outside modifies range obligation counterexample",
        );
    }
    refused(
        solve(
            dir,
            &source.replace(
                "ensures vec::get(xs,i)==42;\n        {vec::set",
                "\n        {vec::set",
            ),
        ),
        "postcondition obligation counterexample",
    );
    let recursive = "fn main(){return;}
        fn clear(xs:&mut Vec<i64>, i:i64)
            requires 0<=i && i<=vec::len(xs);
            modifies xs[i..vec::len(xs)];
            decreases vec::len(xs)-i;
        {if i<vec::len(xs) {vec::set(xs,i,0);clear(xs,i+1);}return;}";
    let out = total(dir, recursive);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    refused(
        total(dir, &recursive.replace("xs[i..vec", "xs[i & 1..vec")),
        "call outside modifies range obligation counterexample",
    );
}

pub(super) fn inductive_ranges(dir: &Path) {
    let source = "fn main(){return;}
      fn fill(xs:&mut Vec<i64>, first:i64, end:i64, watch:i64)
          requires 0<=first && first<=end && end<=vec::len(xs);
          requires 0<=watch && watch<vec::len(xs);
          requires watch<first || watch>=end;
          modifies xs[first..end];
          ensures vec::len(xs)==old(vec::len(xs));
          ensures vec::get(xs,watch)==old(vec::get(xs,watch));
      {
          let mut i=first;
          while i<end invariant first<=i && i<=end; decreases end-i; {
              vec::set(xs,i,0);
              vec::set(xs,i,1);
              i=i+1;
          }
          return;
      }";
    let out = total(dir, source);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    // Input, arbitrary postcondition output, and one fresh map at loop entry.
    assert_eq!(emit(dir, source).matches("(declare-fun ").count(), 3);
    refused(
        total(dir, &source.replace("xs,i,1", "xs,watch,1")),
        "write outside modifies range obligation counterexample",
    );
    let packet = include_str!("../../examples/verified/write_range.xeno");
    let out = total(dir, packet);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    refused(
        total(dir, &packet.replace("2, 4);", "2, 5);")),
        "assertion obligation counterexample",
    );
}

// Compare every direct write and every subrange of a three-element buffer
// with a concrete test on sets of indices, including disjoint empty ranges.
pub(super) fn all_intervals(dir: &Path) {
    let intervals = (0..=3)
        .flat_map(|first| (first..=3).map(move |stop| first..stop))
        .collect::<Vec<_>>();
    for outer in &intervals {
        let source = |body: &str| {
            format!(
                "fn main(){{return;}}
            fn f(v:&mut Vec<i64>) requires vec::len(v)==3; modifies v[{outer:?}]; {{
                {body} return;
            }}"
            )
        };
        for i in 0..3 {
            let program = source(&format!("vec::set(v,{i},0);"));
            if outer.contains(&i) {
                checked(dir, &program);
            } else {
                refused(
                    solve(dir, &program),
                    "write outside modifies range obligation counterexample",
                );
            }
        }
        for inner in &intervals {
            let program = format!(
                "{} fn g(w:&mut Vec<i64>) requires vec::len(w)==3; modifies w[{inner:?}]; {{return;}}",
                source("g(v);")
            );
            if inner.clone().all(|i| outer.contains(&i)) {
                checked(dir, &program);
            } else {
                refused(
                    solve(dir, &program),
                    "call outside modifies range obligation counterexample",
                );
            }
        }
    }
}
