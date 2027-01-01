use vela::compile;

#[test]
fn a_postcondition_reads_an_element_before_the_body_removes_it() {
    let source = include_str!("../examples/verified/take.vela");
    let program = compile(source).unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
    program.verify_total().unwrap();
}
