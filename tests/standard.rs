use vela::compile;

fn execute(source: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let program = compile(source).map_err(|e| e.render("program.vela", source))?;
    let mut output = Vec::new();
    program
        .run(&mut &*input, &mut output)
        .map_err(|e| e.render("program.vela", source))?;
    Ok(output)
}

#[test]
fn byte_streams_preserve_nuls_non_utf8_and_eof() {
    let source = "fn main() {
        let mut c = io::read();
        while c >= 0 {
            io::write(c);
            c = io::read();
        }
        io::println(c);
        return;
    }";
    assert_eq!(execute(source, b"a\0\xff").unwrap(), b"a\0\xff-1\n");
    let err = execute("fn main(){io::write(256); return;}", b"").unwrap_err();
    assert!(err.contains("byte out of range"), "{err}");
}
