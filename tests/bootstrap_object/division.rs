use super::{Session, success};
use std::{path::Path, process::Command};

fn short_divides(object: &Path) -> usize {
    let listing = success(
        Command::new("objdump")
            .args(["-d", "-M", "att", "--no-show-raw-insn"])
            .arg(object),
    );
    String::from_utf8(listing)
        .unwrap()
        .lines()
        .filter(|line| {
            let mut op = line.split_whitespace().skip(1);
            op.next() == Some("div")
                && op
                    .next()
                    .is_some_and(|reg| reg.starts_with("%e") || reg.ends_with('d'))
        })
        .count()
}

#[test]
fn dynamic_word_division_selects_a_short_divide_without_truncating_either_operand() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn quot(a:i64,b:i64)->i64 {return a/b;}
        pub extern "C" fn rest(a:i64,b:i64)->i64 {return a%b;}
        pub extern "C" fn uquot(a:u64,b:u64)->u64 {return a/b;}
        pub extern "C" fn urest(a:u64,b:u64)->u64 {return a%b;}
    "#;
    let baseline = session.object(&source.replace("a/b", "a").replace("a%b", "a"), "control.o");
    let object = session.client(
        source,
        r#"
        int main(void) {
            int64_t s[] = {INT64_MIN, -4294967296, -19, -1, 0, 1, 5, INT32_MAX,
                           INT64_C(2147483648), UINT32_MAX, INT64_C(4294967296), INT64_MAX};
            for (unsigned i=0; i<sizeof s/sizeof *s; ++i)
                for (unsigned j=0; j<sizeof s/sizeof *s; ++j) {
                    int64_t a=s[i], b=s[j];
                    if (!b) continue;
                    uint64_t u=(uint64_t)a, v=(uint64_t)b;
                    if (uquot(u,v)!=u/v || urest(u,v)!=u%v) return 1;
                    if (a==INT64_MIN && b==-1) continue;
                    if (quot(a,b)!=a/b || rest(a,b)!=a%b) return 2;
                }
            return 0;
        }
    "#,
    );
    let result = session.invoke("program", b"");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(short_divides(&object), short_divides(&baseline) + 4);
}
