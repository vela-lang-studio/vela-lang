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

#[test]
fn a_caller_can_rely_on_the_exact_wire_buffer_length_after_each_write() {
    for bytes in [2, 4, 8] {
        for order in ["be", "le"] {
            let ty = format!("u{}", bytes * 8);
            let source = format!(
                "fn put(data:&mut Vec<i64>, at:i64, x:{ty})
                requires 0 <= at && at <= vec::len(data) - {bytes};
                ensures vec::len(data) == old(vec::len(data));
            {{ bytes::write_{ty}_{order}(data, at, x); return; }}"
            );
            compile(&source).unwrap().verify_total().unwrap();
        }
    }
}
