use sha2::{Digest, Sha256};
use std::fs;

fn harness(body: &str) -> xeno::Program {
    let program = fs::read_to_string("bootstrap/project/checksum.xeno").unwrap();
    let source = format!(
        "{program}\nfn main() {{
        let mut data=vec::new(u8);
        let mut b=io::read();
        while b>=0 {{vec::push(&mut data,u8(b));b=io::read();}}
        {body}
        let mut i=0;
        while i<vec::len(&digest) {{io::write(vec::get(&digest,i)); i=i+1;}}
        return;
    }}"
    );
    xeno::compile(&source).unwrap_or_else(|d| panic!("{}", d.render("checksum", &source)))
}

fn digest(program: &xeno::Program, data: &[u8]) -> String {
    let mut output = Vec::new();
    program.run(&mut &data[..], &mut output).unwrap();
    String::from_utf8(output).unwrap()
}

#[test]
fn standard_vectors_and_message_padding_match_the_seed() {
    let p = harness("let digest=checksum_hex(data);");
    assert_eq!(
        digest(&p, b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    for n in [
        0, 1, 3, 54, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 129, 256, 1024,
    ] {
        let input = (0_u8..=255).cycle().take(n).collect::<Vec<_>>();
        assert_eq!(
            digest(&p, &input),
            format!("{:x}", Sha256::digest(&input)),
            "length {n}"
        );
    }
}

#[test]
fn locked_vendor_checksum_frames_each_input_separately() {
    let p = harness(
        "let mut manifest=vec::new();
        let mut source=vec::new();
        let mut offset=1;
        while offset<vec::len(&data) {
            let x=i64(vec::get(&data,offset));
            if offset<=i64(vec::get(&data,0)) {vec::push(&mut manifest,x);}
            else {vec::push(&mut source,x);}
            offset=offset+1;
        }
        let digest=project_checksum(&manifest,&source);",
    );
    let package = "examples/offline/vendor/units/1.2.0";
    let manifest = fs::read(format!("{package}/Xeno.toml")).unwrap();
    let source = fs::read(format!("{package}/src/lib.xeno")).unwrap();
    let mut input = vec![u8::try_from(manifest.len()).unwrap()];
    input.extend(&manifest);
    input.extend(&source);
    let answer = digest(&p, &input);
    let lock = fs::read_to_string("examples/offline/Xeno.lock").unwrap();
    assert!(lock.contains(&format!("checksum = \"{answer}\"")));
    for split in 0..=7 {
        let mut bytes = vec![split];
        bytes.extend(b"abcdefg");
        let mut expected = Sha256::new();
        for part in [&bytes[1..=split as usize], &bytes[split as usize + 1..]] {
            expected.update((part.len() as u64).to_le_bytes());
            expected.update(part);
        }
        assert_eq!(digest(&p, &bytes), format!("{:x}", expected.finalize()));
    }
}
