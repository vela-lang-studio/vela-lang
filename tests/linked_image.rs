#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, process::Command};

fn linked(flags: &[&str]) -> (Vec<u8>, Vec<u8>) {
    let temp = tempfile::tempdir().unwrap();
    let object = temp.path().join("answer.o");
    let image = temp.path().join("image");
    fs::write(
        temp.path().join("caller.c"),
        "extern int answer(void); int main(void) {return answer() != 42;}",
    )
    .unwrap();
    fs::write(
        temp.path().join("answer.s"),
        r#"
        .text
        .globl answer
        .type answer, @function
    answer:
        .byte 0xb8, 42, 0, 0, 0, 0xc3
        .size answer, .-answer
        .section .note.GNU-stack,"",@progbits
    "#,
    )
    .unwrap();
    for args in [&["-c", "answer.s", "-o", "answer.o"][..], flags] {
        let result = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(temp.path())
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    (fs::read(object).unwrap(), fs::read(image).unwrap())
}

#[test]
fn counts_the_instruction_bytes_of_a_linked_definition() {
    let (obj, image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
}

fn reject(object: &[u8], image: &[u8], reason: &str) {
    let err = xeno::check_linked_function(object, image).unwrap_err();
    assert!(
        err.message.contains(reason),
        "expected {reason}, got {err:?}"
    );
}

fn word(data: &[u8], at: usize) -> usize {
    usize::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

fn load(image: &[u8]) -> usize {
    let start = word(image, 32);
    (start..start + 56 * (word(image, 56) & 0xffff))
        .step_by(56)
        .find(|&pos| word(image, pos) == (5 << 32) + 1)
        .unwrap()
}

#[test]
fn requires_the_function_to_be_mapped_read_only_and_executable() {
    let (obj, mut image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    let segment = load(&image);
    for flags in [7, 4] {
        image[segment + 4] = flags;
        reject(&obj, &image, "read-only executable");
    }
}

fn put(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn no_other_load_can_alias_the_file_bytes_or_the_code_page() {
    let (obj, mut image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    let code = load(&image);
    let entry = word(&image, 24);
    let spare = word(&image, 32);
    assert_ne!(code, spare);
    image.copy_within(code..code + 56, spare);
    put(&mut image, spare + 16, entry + 4096);
    reject(&obj, &image, "ambiguous");
    put(&mut image, spare + 16, entry + 12);
    put(&mut image, spare + 8, 12);
    put(&mut image, spare + 32, 0);
    reject(&obj, &image, "ambiguous");
}

#[test]
fn validates_load_alignment_and_the_executable_entry() {
    let (obj, image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    let segment = load(&image);
    for (offset, value, reason) in [
        (segment + 48, 3, "alignment"),
        (segment + 40, usize::MAX, "range"),
        (24, word(&image, 24) + 6, "entry"),
    ] {
        let mut copy = image.clone();
        put(&mut copy, offset, value);
        reject(&obj, &copy, reason);
    }
}

fn section(data: &[u8], kind: u32) -> usize {
    let start = word(data, 40);
    (start..start + 64 * (word(data, 60 - 4) >> 32 & 0xffff))
        .step_by(64)
        .find(|&at| word(data, at) >> 32 == kind as usize)
        .unwrap()
}

#[test]
fn refuses_object_relocations_even_if_the_linked_bytes_match() {
    let (mut obj, image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    let last = word(&obj, 40) + 64 * ((word(&obj, 56) >> 32 & 0xffff) - 1);
    for kind in [4, 9, 19] {
        obj[last + 4] = kind;
        reject(&obj, &image, "relocation-free");
    }
}

#[test]
fn rejects_populated_null_symbols_and_weak_or_hidden_definitions() {
    let (obj, image) = linked(&[
        "-nostdlib",
        "-no-pie",
        "-Wl,-e,answer",
        "answer.o",
        "-o",
        "image",
    ]);
    let start = word(&obj, section(&obj, 2) + 24);
    for (at, value, reason) in [
        (0, 1, "null"),
        (24 + 4, 0x22, "strong"),
        (24 + 5, 2, "strong"),
        (24, 0, "empty"),
        (24 + 16, 5, "single"),
    ] {
        let mut copy = obj.clone();
        copy[start + at] = value;
        reject(&copy, &image, reason);
    }
}

#[test]
fn compares_a_pie_function_without_a_dynamic_export() {
    let (obj, mut image) = linked(&["-fPIE", "-pie", "caller.c", "answer.o", "-o", "image"]);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let code = image
        .windows(6)
        .position(|chunk| chunk == [0xb8, 42, 0, 0, 0, 0xc3])
        .unwrap();
    image[code + 1] = 41;
    reject(&obj, &image, "function bytes differ");
}
