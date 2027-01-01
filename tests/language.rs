use vela::compile;

fn output(source: &str) -> String {
    let mut bytes = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut bytes)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn main_returns_an_integer() {
    assert_eq!(output("fn main() -> i64 { 42 }"), "42\n");
}
