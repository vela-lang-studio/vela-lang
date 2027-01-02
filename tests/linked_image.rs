#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, process::Command, sync::OnceLock};

fn executable() -> (Vec<u8>, Vec<u8>) {
    static PAIR: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    PAIR.get_or_init(|| linked(&["-nostdlib", "-no-pie", "-Wl,-e,answer"]))
        .clone()
}

fn library() -> (Vec<u8>, Vec<u8>) {
    static PAIR: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    PAIR.get_or_init(|| linked(&["-shared"])).clone()
}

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
        .balign 16
        .globl answer
        .type answer, @function
    answer:
        .byte 0xb8, 42, 0, 0, 0, 0xc3
        .size answer, .-answer
        .section .note.GNU-stack,"",@progbits
    "#,
    )
    .unwrap();
    let mut link = flags.to_vec();
    link.extend(["answer.o", "-o", "image"]);
    for args in [&["-c", "answer.s", "-o", "answer.o"][..], &link] {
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
    let (obj, image) = executable();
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
    let (obj, mut image) = executable();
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
    let (obj, mut image) = executable();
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
    let (obj, image) = executable();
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
    (start..start + 64 * (word(data, 56) >> 32 & 0xffff))
        .step_by(64)
        .find(|&at| word(data, at) >> 32 == kind as usize)
        .unwrap()
}

#[test]
fn refuses_object_relocations_even_if_the_linked_bytes_match() {
    let (mut obj, image) = executable();
    let last = word(&obj, 40) + 64 * ((word(&obj, 56) >> 32 & 0xffff) - 1);
    for kind in [4, 9, 19] {
        obj[last + 4] = kind;
        reject(&obj, &image, "relocation-free");
    }
}

#[test]
fn rejects_populated_null_symbols_and_weak_or_hidden_definitions() {
    let (obj, image) = executable();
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
    let (obj, mut image) = linked(&["-fPIE", "-pie", "caller.c"]);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let code = image
        .windows(6)
        .position(|chunk| chunk == [0xb8, 42, 0, 0, 0, 0xc3])
        .unwrap();
    image[code + 1] = 41;
    reject(&obj, &image, "function bytes differ");
}

#[test]
fn allows_stripped_shared_libraries_and_requires_matching_exported_metadata() {
    let (obj, image) = linked(&["-shared", "-s"]);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let (obj, mut image) = library();
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let exported = symbols(&image, 11)
        .find(|&at| image[at + 4] == 0x12)
        .unwrap();
    image[exported + 16] += 1;
    reject(&obj, &image, "inconsistent");
}

#[test]
fn matches_dynamic_tables_to_their_load_segments() {
    let (obj, image) = library();
    for kind in [6, 11] {
        let mut copy = image.clone();
        let at = section(&image, kind);
        let address = word(&image, at + 16);
        put(&mut copy, at + 16, address + 1);
        reject(&obj, &copy, "dynamic");
    }
}

fn dynamic_slot(image: &[u8], tag: usize) -> usize {
    let table = section(image, 6);
    let start = word(image, table + 24);
    let entries = start..start + word(image, table + 32);
    entries
        .step_by(16)
        .find(|&p| word(image, p) == tag)
        .unwrap()
}

#[test]
fn rejects_declared_text_relocations_and_unsupported_packed_tables() {
    let (obj, mut image) = library();
    let slot = dynamic_slot(&image, 6);
    put(&mut image, slot + 8, 4);
    for (tag, reason) in [
        (22, "text relocation"),
        (30, "text relocation"),
        (35, "packed"),
        (36, "packed"),
        (37, "packed"),
    ] {
        put(&mut image, slot, tag);
        reject(&obj, &image, reason);
    }
}

#[test]
fn binds_the_dynamic_string_and_symbol_tables_to_the_loader_pointers() {
    let (obj, image) = library();
    for tag in [5, 6, 10, 11] {
        let at = dynamic_slot(&image, tag);
        let mut copy = image.clone();
        copy[at + 8] ^= 1;
        reject(&obj, &copy, "dynamic");
        copy[at] = 0;
        reject(&obj, &copy, "dynamic");
    }
}

#[test]
fn rejects_a_declared_relocation_on_the_verified_page() {
    let (obj, mut image) = library();
    let relocation = section(&image, 4);
    let slot = word(&image, relocation + 24);
    let address = word(&image, load(&image) + 16);
    put(&mut image, slot, address);
    reject(&obj, &image, "relocation on");
    image[relocation + 4] = 19;
    reject(&obj, &image, "packed");
}

#[test]
fn a_named_global_requires_a_nonlocal_slot_and_bounded_string_table() {
    let (obj, image) = executable();
    let table = section(&obj, 2);
    let names = word(&obj, 40) + 64 * (word(&obj, table + 40) & 0xffff_ffff);
    let start = word(&obj, names + 24);
    let end = start + word(&obj, names + 32);
    for (offset, value, reason) in [
        (table + 44, 0, "local"),
        (table + 44, 2, "local"),
        (table + 44, 3, "local"),
        (start, 42, "string"),
        (end - 1, 42, "string"),
    ] {
        let mut copy = obj.clone();
        copy[offset] = value;
        reject(&copy, &image, reason);
    }
}

#[test]
fn a_dynamic_table_cannot_be_part_of_another_section() {
    let (obj, mut image) = library();
    let other = section(&image, 1);
    let dynamic = section(&image, 6);
    let offset = word(&image, dynamic + 24);
    put(&mut image, other + 24, offset);
    put(&mut image, other + 32, 1);
    reject(&obj, &image, "overlapping");
}

#[test]
fn a_shared_library_cannot_advertise_itself_as_a_pie_or_name_an_invalid_dependency() {
    let (obj, mut image) = linked(&["-shared", "-Wl,-soname,libanswer.so"]);
    let slot = dynamic_slot(&image, 14);
    put(&mut image, slot, 0x6fff_fffb);
    put(&mut image, slot + 8, 0x0800_0000);
    reject(&obj, &image, "PIE");
    put(&mut image, slot, 1);
    put(&mut image, slot + 8, 0);
    reject(&obj, &image, "dependency");
}

fn symbols(image: &[u8], kind: u32) -> impl Iterator<Item = usize> {
    let table = section(image, kind);
    let start = word(image, table + 24);
    let end = start + word(image, table + 32);
    (start + 24..end).step_by(24)
}

fn other_function(image: &[u8]) -> usize {
    symbols(image, 2)
        .find(|&p| image[p + 4] & 15 == 2 && image[p + 6] != 0 && word(image, p + 16) != 6)
        .unwrap()
}

#[test]
fn all_visited_symbols_need_valid_section_references() {
    let (obj, mut image) = linked(&["-fPIE", "-pie", "caller.c"]);
    let other = other_function(&image);
    image[other + 7] = 0xfe;
    reject(&obj, &image, "section index");
    image[other + 7] = 0;
    put(&mut image, other + 8, 0);
    reject(&obj, &image, "function section");
}

#[test]
fn checks_dynamic_executable_input_even_without_pie() {
    let (obj, image) = linked(&["-no-pie", "caller.c"]);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let start = word(&image, 32);
    let end = start + 56 * (word(&image, 56) & 0xffff);
    let interp = (start..end)
        .step_by(56)
        .find(|&p| word(&image, p) & 0xffff_ffff == 3)
        .unwrap();
    let mut copy = image.clone();
    copy[interp] = 0;
    reject(&obj, &copy, "interpreter");
    let table = section(&image, 11);
    let mut copy = image;
    copy[table + 4] = 1;
    reject(&obj, &copy, "dynamic");
}

#[test]
fn an_undefined_import_cannot_stand_in_for_the_linked_definition() {
    let (obj, mut image) = executable();
    let entry = symbols(&image, 2).find(|&p| image[p + 4] == 0x12).unwrap();
    image[entry + 6..entry + 24].fill(0);
    reject(&obj, &image, "defined strong");
}

#[test]
fn even_unrelated_functions_must_fit_the_supported_address_range() {
    let (obj, mut image) = linked(&["-fPIE", "-pie", "caller.c"]);
    let other = other_function(&image);
    let bss = section(&image, 8);
    image[other + 6] = ((bss - word(&image, 40)) / 64) as u8;
    put(&mut image, bss + 8, 6);
    put(&mut image, bss + 16, 0);
    put(&mut image, bss + 32, usize::MAX);
    reject(&obj, &image, "function section");
}

fn static_pie(with_bss: bool) -> (Vec<u8>, Vec<u8>) {
    let temp = tempfile::tempdir().unwrap();
    let script = temp.path().join("layout.ld");
    let (data, bss) = if with_bss {
        (
            "data PT_LOAD FLAGS(6);",
            ". = ALIGN(4096); .bss (NOLOAD) : ALIGN(8) { . += 24; } :data",
        )
    } else {
        ("", "")
    };
    fs::write(
        &script,
        format!(
            r#"
        ENTRY(answer)
        PHDRS {{
            code PT_LOAD FILEHDR PHDRS FLAGS(5);
            {data}
            stack PT_GNU_STACK FLAGS(6);
        }}
        SECTIONS {{
            . = 512;
            .text : {{ *(.text) }} :code
            {bss}
            /DISCARD/ : {{ *(*) }}
        }}
    "#
        ),
    )
    .unwrap();
    let (obj, mut image) = linked(&[
        "-nostdlib",
        "-pie",
        "-Wl,--no-dynamic-linker,--build-id=none",
        "-T",
        script.to_str().unwrap(),
    ]);
    // Normalize the stack alignment and section ordering emitted by GNU ld.
    let mut sections = word(&image, 40);
    let (names, offsets): (&[u8], &[u8]) = if with_bss {
        let start = word(&image, sections + 3 * 64 + 24);
        let gap = 4096 - start;
        image.splice(start..start, std::iter::repeat_n(0, gap));
        sections += gap;
        put(&mut image, 40, sections);
        image[sections + 2 * 64..sections + 5 * 64].rotate_left(64);
        image[sections + 2 * 64 + 40] = 3;
        for id in [2, 3, 5] {
            let slot = sections + id * 64 + 24;
            let offset = word(&image, slot);
            put(&mut image, slot, offset + gap);
        }
        (
            b"\0.text\0.symtab\0.strtab\0.bss\0.shstrtab\0",
            &[0, 1, 7, 15, 23, 28],
        )
    } else {
        (
            b"\0.text\0.symtab\0.strtab\0.shstrtab\0",
            &[0, 1, 7, 15, 23],
        )
    };
    put(&mut image, 64 + 56 * (1 + usize::from(with_bss)) + 48, 16);
    let start = word(&image, sections + (offsets.len() - 1) * 64 + 24);
    image[start..start + names.len()].copy_from_slice(names);
    for (i, name) in offsets.iter().enumerate() {
        image[sections + i * 64] = *name;
    }
    (obj, image)
}

#[test]
fn a_static_pie_can_retain_a_symbol_without_any_dynamic_loader() {
    let (obj, image) = static_pie(false);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
}

#[test]
fn retained_static_symbols_can_follow_a_zero_fill_segment() {
    let (obj, mut image) = static_pie(true);
    assert_eq!(xeno::check_linked_function(&obj, &image).unwrap(), 6);
    let bss = section(&image, 8);
    put(&mut image, bss + 32, 25);
    reject(&obj, &image, "static");
}

#[test]
fn retained_pie_requires_the_complete_unchanged_load_and_section_layout() {
    let (obj, image) = static_pie(false);
    let headings = word(&image, 40);
    let meta = word(&image, headings + 4 * 64 + 24);
    for offset in [
        7,
        24,
        48,
        62,
        64 + 24,
        64 + 56 + 4,
        64 + 56 + 48,
        511,
        meta + 1,
        headings - 1,
        headings + 64 + 48,
        headings + 2 * 64 + 44,
        headings + 4 * 64 + 56,
    ] {
        let mut copy = image.clone();
        copy[offset] ^= if offset == 7 { 3 } else { 1 };
        reject(&obj, &copy, "static");
    }
    let mut copy = image.clone();
    copy.push(0);
    reject(&obj, &copy, "static");
}

#[test]
fn loss_of_dynamic_metadata_cannot_turn_a_hosted_pie_into_a_static_one() {
    let (obj, mut image) = linked(&["-pie", "-fPIE", "caller.c"]);
    let symbols = section(&image, 11);
    image[symbols + 4] = 1;
    reject(&obj, &image, "dynamic");
    let start = word(&image, 32);
    let end = start + 56 * (word(&image, 56) & 0xffff);
    for p in (start..end).step_by(56) {
        if matches!(image[p], 2 | 3) {
            image[p] = 0;
        }
    }
    reject(&obj, &image, "retained static PIE");
}
