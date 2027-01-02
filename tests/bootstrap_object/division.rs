use super::{Session, success};
use std::{path::Path, process::Command};

fn divides(object: &Path) -> (usize, usize) {
    let listing = success(
        Command::new("objdump")
            .args(["-d", "-M", "att", "--no-show-raw-insn"])
            .arg(object),
    );
    String::from_utf8(listing)
        .unwrap()
        .lines()
        .fold((0, 0), |(short, wide), line| {
            let mut op = line.split_whitespace().skip(1);
            match (op.next(), op.next()) {
                (Some("div"), Some(reg)) if reg.starts_with("%e") || reg.ends_with('d') => {
                    (short + 1, wide)
                }
                (Some("div" | "idiv"), _) => (short, wide + 1),
                _ => (short, wide),
            }
        })
}

#[test]
fn dynamic_word_division_selects_a_short_divide_without_truncating_either_operand() {
    let session = Session::bootstrap();
    // The last literal in prior and the divisor in quot have the same temporary number.
    let source = r#"
        pub extern "C" fn prior()->i64 {return 1+7;}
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
    let (short, wide) = divides(&baseline);
    assert_eq!(divides(&object), (short + 4, wide + 4));
}

#[test]
fn positive_literal_divisors_round_toward_zero_without_divide_instructions() {
    let session = Session::bootstrap();
    let mut source = String::new();
    let mut client = String::from(
        r#"
        static int check(int64_t (*q)(int64_t), int64_t (*r)(int64_t), volatile int64_t d) {
            int64_t m = INT64_MAX / d * d;
            int64_t values[] = {INT64_MIN, INT64_MIN+1, -m, 1-m, -d-1, -d, 1-d, -1,
                                0, 1, d-1, d, m-1, m, INT64_MAX-1, INT64_MAX};
            for (unsigned i=0; i<sizeof values/sizeof *values; ++i) {
                int64_t x=values[i];
                if (q(x)!=x/d || r(x)!=x%d) return 1;
            }
            return 0;
        }
        int main(void) {
        "#,
    );
    let divisors = (1..=62).flat_map(|bit| {
        let p = 1i64 << bit;
        [p - 1, p, p + 1]
    });
    for (i, d) in divisors.chain([32749, i64::MAX]).enumerate() {
        source.push_str(&format!(
            r#"pub extern "C" fn q{i}(x:i64)->i64{{return x/{d};}}
               pub extern "C" fn r{i}(x:i64)->i64{{return x%{d};}}"#
        ));
        client.push_str(&format!("if(check(q{i},r{i},INT64_C({d})))return 1;\n"));
    }
    client.push_str("return 0;}");
    let object = session.client(&source, &client);
    let result = session.invoke("program", b"");
    assert!(result.status.success(), "{result:?}");
    let control = session.object("fn main(){return;}", "control.o");
    assert_eq!(divides(&object), divides(&control));
}
