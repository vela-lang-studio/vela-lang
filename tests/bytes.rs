use vela::compile;

fn verified(source: &str) {
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn both_orders_read_overlapping_words_at_an_unaligned_offset() {
    verified(
        "fn main() -> i64 ensures result == 42; {
            let mut buf = vec::new();
            vec::push(&mut buf, -1);
            vec::push(&mut buf, 0xea);
            vec::push(&mut buf, 0x2a);
            vec::push(&mut buf, 0);
            vec::push(&mut buf, 0xff);
            vec::push(&mut buf, 0x70);
            vec::push(&mut buf, 0x13);
            vec::push(&mut buf, 0x56);
            vec::push(&mut buf, 0x80);
            assert bytes::read_u64_be(&buf, 1) == u64(0xea2a_00ff_7013_5680);
            assert bytes::read_u64_le(&buf, 1) == u64(0x8056_1370_ff00_2aea);
            assert bytes::read_u32_be(&buf, 1) == u32(0xea2a00ff);
            assert bytes::read_u32_le(&buf, 1) == u32(0xff002aea);
            let word = bytes::read_u16_be(&buf, 1);
            assert word == u16(0xea2a);
            assert bytes::read_u16_le(&buf, 1) == u16(0x2aea);
            return i64(word & u16(255));
        }",
    );
}

#[test]
fn each_byte_can_be_recovered_from_an_arbitrary_u64_read() {
    for order in ["be", "le"] {
        let mut contract = String::new();
        for i in 0..8 {
            contract.push_str(&format!("requires vec::get(buf, at + {i}) & ~0xff == 0;\n"));
        }
        for i in 0..8 {
            let shift = 8 * if order == "be" { 7 - i } else { i };
            contract.push_str(&format!(
                "ensures i64(result >> {shift} & u64(0xff)) == vec::get(buf, at + {i});\n"
            ));
        }
        let source = format!(
            "fn read(buf: &Vec<i64>, at: i64) -> u64
                requires 0 <= at && at <= vec::len(buf) - 8;
                {contract}
            {{
                return bytes::read_u64_{order}(buf, at);
            }}"
        );
        compile(&source).unwrap().verify_total().unwrap();
    }
}

fn prove_roundtrip(ty: &str, width: usize, order: &str) {
    let source = format!(
        "fn roundtrip(buf: &mut Vec<i64>, at: i64, value: {ty}) -> {ty}
            requires 0 <= at && at <= vec::len(buf) - {width};
            ensures result == value;
        {{
            bytes::write_{ty}_{order}(buf, at, value);
            return bytes::read_{ty}_{order}(buf, at);
        }}"
    );
    compile(&source).unwrap().verify_total().unwrap();
}

#[test]
fn writing_then_reading_preserves_every_bit_at_any_valid_offset() {
    for order in ["be", "le"] {
        prove_roundtrip("u16", 2, order);
        prove_roundtrip("u32", 4, order);
        prove_roundtrip("u64", 8, order);
    }
}

#[test]
fn a_stored_counter_can_be_sent_in_network_order() {
    verified(include_str!("../examples/verified/byte_order.vela"));
}

#[test]
fn invalid_bytes_and_ranges_fail_at_the_call_boundary() {
    for (middle, call) in [
        (-1, "let v = bytes::read_u16_be(&buf, 1)"),
        (256, "let v = bytes::read_u16_le(&buf, 0)"),
        (0, "let v = bytes::read_u16_le(&buf, -1)"),
        (0, "let v = bytes::read_u32_be(&buf, 0)"),
        (0, "bytes::write_u16_be(&mut buf, 2, u16(1))"),
        (
            0,
            "bytes::write_u16_le(&mut buf, 9223372036854775807, u16(1))",
        ),
    ] {
        let source = format!(
            "fn main() {{
                let mut buf = vec::new();
                vec::push(&mut buf, 0);
                vec::push(&mut buf, {middle});
                vec::push(&mut buf, 0);
                {call};
                return;
            }}"
        );
        let program = compile(&source).unwrap();
        let fault = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
        assert_eq!(fault.message, "precondition failed", "{call}");
        assert!(
            fault
                .render("main.vela", &source)
                .starts_with("std/bytes.vela:")
        );
        let err = program.verify_total().unwrap_err();
        assert_eq!(err.offset, source.find("bytes::"), "{call}");
        assert!(err.message.contains("call precondition"), "{err:?}");
    }
}

#[test]
fn adjacent_fields_keep_their_sentinels_and_wire_bytes_on_each_backend() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fields.vela"),
        "fn main() {
            let mut buf = vec::new();
            while vec::len(&buf) < 35 { vec::push(&mut buf, 0x55); }
            bytes::write_u16_be(&mut buf, 1, u16(0xabcd));
            bytes::write_u16_le(&mut buf, 4, u16(0xabcd));
            bytes::write_u32_be(&mut buf, 7, u32(0xa300_ef02));
            bytes::write_u32_le(&mut buf, 12, u32(0xa300_ef02));
            bytes::write_u64_be(&mut buf, 17, u64(0x80ff_7f00_1122_3344));
            bytes::write_u64_le(&mut buf, 26, u64(0x80ff_7f00_1122_3344));
            assert bytes::read_u16_le(&buf, 1) == u16(0xcdab);
            assert bytes::read_u16_be(&buf, 4) == u16(0xcdab);
            assert bytes::read_u32_le(&buf, 7) == u32(0x02ef_00a3);
            assert bytes::read_u32_be(&buf, 12) == u32(0x02ef_00a3);
            assert bytes::read_u64_le(&buf, 17) == u64(0x4433_2211_007f_ff80);
            assert bytes::read_u64_be(&buf, 26) == u64(0x4433_2211_007f_ff80);
            let mut i = 0;
            while i < vec::len(&buf) {
                io::write(vec::get(&buf, i));
                i = i + 1;
            }
            return;
        }",
    )
    .unwrap();
    let expected = b"\x55\xab\xcd\x55\xcd\xab\x55\
                     \xa3\0\xef\x02\x55\x02\xef\0\xa3\x55\
                     \x80\xff\x7f\0\x11\x22\x33\x44\x55\
                     \x44\x33\x22\x11\0\x7f\xff\x80\x55";
    let run = |exe: &str, args: &[&str]| {
        let out = std::process::Command::new(exe)
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{exe} {args:?}: {out:?}");
        out.stdout
    };
    let vela = env!("CARGO_BIN_EXE_vela");
    assert_eq!(run(vela, &["run", "fields.vela"]), expected);
    assert_eq!(run(vela, &["run", "fields.vela", "--jit"]), expected);
    run(
        vela,
        &[
            "build",
            "fields.vela",
            "--emit",
            "wasm",
            "-o",
            "fields.wasm",
        ],
    );
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/wasm.cjs");
    assert_eq!(run("node", &[script, "fields.wasm"]), expected);
    run(
        vela,
        &["build", "fields.vela", "--release", "-o", "release"],
    );
    assert_eq!(run("./release", &[]), expected);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        run(vela, &["build", "fields.vela", "-o", "dev"]);
        assert_eq!(run("./dev", &[]), expected);
    }
}

#[test]
fn the_eight_observed_bytes_uniquely_determine_the_word_in_both_orders() {
    for order in ["be", "le"] {
        let mut contract = String::new();
        for i in 0..8 {
            let shift = 8 * if order == "be" { 7 - i } else { i };
            contract.push_str(&format!(
                "requires i64(word >> {shift} & u64(0xff)) == vec::get(buf, at + {i});\n"
            ));
        }
        let source = format!(
            "fn decode(buf: &Vec<i64>, at: i64, word: u64) -> u64
                requires 0 <= at && at <= vec::len(buf) - 8;
                {contract}
                ensures result == word;
            {{
                return bytes::read_u64_{order}(buf, at);
            }}"
        );
        let bad = source.replace(">> 56", ">> 57");
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("postcondition"), "{err:?}");
        compile(&source).unwrap().verify_total().unwrap();
    }
}
