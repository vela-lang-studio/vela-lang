use super::{Session, fs};

pub fn word(data: &[u8], at: usize) -> usize {
    usize::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

fn program_headers(data: &[u8]) -> impl Iterator<Item = usize> {
    let start = word(data, 32);
    (start..start + 56 * (word(data, 56) & 0xffff)).step_by(56)
}

fn set(image: &mut [u8], at: usize, value: usize) {
    image[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn library() -> (Session, Vec<u8>, usize) {
    let s = Session::new();
    s.cc(&["-shared", "successor.o", "-o", "libcc.so"]);
    let image = fs::read(s.path("libcc.so")).unwrap();
    let rx = program_headers(&image)
        .find(|&p| word(&image, p) == (5 << 32) + 1)
        .unwrap();
    (s, image, rx)
}

#[test]
fn rejects_writable_and_non_executable_function_mappings() {
    let (s, mut image, rx) = library();
    for flags in [7, 4] {
        image[rx + 4] = flags;
        s.reject(
            &image,
            "expected a read-only executable ELF function mapping",
        );
    }
}

#[test]
fn rejects_overlapping_load_pages_and_file_aliases() {
    let (s, mut image, rx) = library();
    let spare = program_headers(&image)
        .find(|&p| word(&image, p) & 0xffff_ffff == 0x6474_e551)
        .unwrap();
    image.copy_within(rx..rx + 56, spare);
    s.reject(&image, "ambiguous ELF function mapping");
    let base = word(&image, rx + 16);
    set(&mut image, spare + 16, base + 0x100000);
    s.reject(&image, "ambiguous ELF function mapping");
    // A segment that zero-fills just the last byte of the code page.
    let end = (base + word(&image, rx + 40) - 1) | 4095;
    set(&mut image, spare + 8, end & 4095);
    set(&mut image, spare + 16, end);
    set(&mut image, spare + 32, 0);
    set(&mut image, spare + 40, 1);
    s.reject(&image, "ambiguous ELF function mapping");
}

#[test]
fn checks_load_segment_extents_and_alignment() {
    let (s, image, rx) = library();
    let file = word(&image, rx + 32);
    let offset = word(&image, rx + 8);
    for (field, value, reason) in [
        (48, 3, "invalid ELF segment alignment"),
        (8, offset + 1, "invalid ELF segment alignment"),
        (40, file - 1, "invalid ELF load segment"),
        (40, i64::MAX as usize, "invalid link input range"),
        (32, image.len(), "invalid link input range"),
        (32, 1, "ambiguous ELF function mapping"),
    ] {
        let mut copy = image.clone();
        set(&mut copy, rx + field, value);
        s.reject(&copy, reason);
    }
}

#[test]
fn requires_a_single_relocation_free_input_function_covering_its_code() {
    let (s, image, _) = library();
    let object = fs::read(s.path("successor.o")).unwrap();
    let sections = word(&object, 40);
    let mut copy = object.clone();
    for kind in [4, 9, 19] {
        copy[sections + 4 * 64 + 4] = kind;
        fs::write(s.path("successor.o"), &copy).unwrap();
        s.reject(&image, "expected a relocation-free ELF function");
    }
    let mut copy = object;
    copy[sections + 64 + 32] += 1;
    fs::write(s.path("successor.o"), copy).unwrap();
    s.reject(&image, "expected a single ELF function");
}

fn section(image: &[u8], kind: usize) -> usize {
    let first = word(image, 40);
    let count = word(image, 56) >> 32 & 0xffff;
    (first..first + 64 * count)
        .step_by(64)
        .find(|&p| word(image, p) >> 32 == kind)
        .unwrap()
}

fn successor(image: &[u8], kind: usize) -> usize {
    let table = section(image, kind);
    let index = word(image, table + 40) & 0xffff_ffff;
    let names = word(image, word(image, 40) + 64 * index + 24);
    let start = word(image, table + 24);
    (start..start + word(image, table + 32))
        .step_by(24)
        .find(|&p| image[names + (word(image, p) & 0xffff_ffff)..].starts_with(b"successor\0"))
        .unwrap()
}

#[test]
fn requires_the_exact_name_and_a_unique_global_function_of_the_expected_size() {
    let s = Session::new();
    s.cc(&["-pie", "-fPIE", "caller.c", "successor.o", "-o", "pie"]);
    let image = fs::read(s.path("pie")).unwrap();
    let symbol = successor(&image, 2);
    let mut copy = image.clone();
    set(&mut copy, symbol + 16, word(&image, symbol + 16) - 1);
    s.reject(&copy, "linked function size differs 'successor'");

    let mut copy = image.clone();
    copy[symbol..symbol + 4].copy_from_slice(&((word(&image, symbol) as u32) + 1).to_le_bytes());
    s.reject(&copy, "missing linked function 'successor'");

    let mut copy = image.clone();
    let another = word(&image, section(&image, 2) + 24) + 24;
    assert_ne!(another, symbol);
    copy.copy_within(symbol..symbol + 24, another);
    s.reject(&copy, "ambiguous linked function 'successor'");

    for (field, value) in [(4, 0x22), (4, 0x11), (4, 0x02), (5, 2), (6, 0)] {
        let mut copy = image.clone();
        copy[symbol + field] = value;
        s.reject(&copy, "expected a defined strong ELF function");
    }
}

#[test]
fn rejects_dynamic_relocations_to_the_checked_code_page() {
    let (s, image, _) = library();
    let relocations = section(&image, 4);
    let offset = word(&image, relocations + 24);
    let function = word(&image, successor(&image, 11) + 8);
    for address in [function, function - 1] {
        let mut copy = image.clone();
        set(&mut copy, offset, address);
        s.reject(&copy, "relocation on linked function page");
    }
    let mut copy = image.clone();
    copy[relocations + 4] = 19;
    s.reject(&copy, "unsupported packed ELF relocations");

    let dynamic = word(&image, section(&image, 6) + 24);
    for (tag, value) in [(22, 0), (30, 4)] {
        let mut copy = image.clone();
        set(&mut copy, dynamic, tag);
        set(&mut copy, dynamic + 8, value);
        s.reject(&copy, "unsupported text relocations");
    }
}

#[test]
fn checks_the_dynamic_view_even_for_fixed_address_programs() {
    let s = Session::new();
    s.cc(&[
        "-no-pie",
        "-rdynamic",
        "caller.c",
        "successor.o",
        "-o",
        "app",
    ]);
    s.check("app");
    let image = fs::read(s.path("app")).unwrap();
    let mut copy = image.clone();
    copy[section(&image, 11) + 4] = 1;
    s.reject(&copy, "missing ELF dynamic symbol table");
    let exported = successor(&image, 11);
    for field in [4, 5, 8, 16] {
        let mut copy = image.clone();
        copy[exported + field] ^= 1;
        s.reject(&copy, "inconsistent linked function 'successor'");
    }
    let dynamic = word(&image, section(&image, 6) + 24);
    for kind in [35, 36, 37] {
        let mut copy = image.clone();
        set(&mut copy, dynamic, kind);
        s.reject(&copy, "unsupported packed ELF relocations");
    }
}

#[test]
fn the_reserved_null_slot_cannot_define_the_function() {
    let (s, image, _) = library();
    for kind in [2, 11] {
        let first = word(&image, section(&image, kind) + 24);
        let symbol = successor(&image, kind);
        let mut copy = image.clone();
        copy.copy_within(symbol..symbol + 24, first);
        copy[symbol..symbol + 24].fill(0);
        s.reject(&copy, "invalid ELF null symbol");
    }
}

#[test]
fn compares_exactly_the_file_backed_function_bytes() {
    let (s, image, rx) = library();
    let symbol = successor(&image, 11);
    let text = word(&image, 40) + 64 * (word(&image, symbol) >> 48);
    let start = word(&image, rx + 8) + word(&image, symbol + 8) - word(&image, rx + 16);
    let len = word(&image, symbol + 16);
    let object = fs::read(s.path("successor.o")).unwrap();
    assert_eq!(&image[start..start + len], &object[64..64 + len]);

    for at in [start, start + len / 2, start + len - 1] {
        let mut copy = image.clone();
        copy[at] ^= 1;
        s.reject(&copy, "linked function bytes differ 'successor'");
    }

    // Preserve a complete second copy, outside the segment the loader uses.
    let from = word(&image, text + 24);
    let mut misplaced = image.clone();
    misplaced.extend_from_slice(&image[from..from + word(&image, text + 32)]);
    set(&mut misplaced, text + 24, image.len());
    misplaced[start] ^= 1;
    s.reject(&misplaced, "ambiguous ELF function mapping");

    let mut short = image.clone();
    set(&mut short, text + 32, start + len - from - 1);
    s.reject(&short, "invalid link input range");
    for (field, value) in [(4, 8), (8, 7)] {
        let mut copy = image.clone();
        copy[text + field] = value;
        s.reject(&copy, "expected read-only executable ELF code");
    }
}

#[test]
fn requires_a_compatible_and_complete_linked_image() {
    let (s, image, _) = library();
    let mut copy = image.clone();
    for field in [4, 5, 7, 8, 18] {
        copy[field] ^= 1;
        s.reject(&copy, "expected a compatible linked ELF image");
        copy[field] ^= 1;
    }
    let object = fs::read(s.path("successor.o")).unwrap();
    s.reject(&object, "expected a compatible linked ELF image");
    s.reject(&image[..63], "expected a compatible linked ELF image");
    s.reject(&image[..image.len() - 1], "invalid link input range");
    set(&mut copy, 32, image.len() - 1);
    s.reject(&copy, "invalid link input range");
}

#[test]
fn requires_a_global_symbol_and_a_complete_string_table() {
    let (s, image, _) = library();
    for kind in [2, 11] {
        let table = section(&image, kind);
        let first = word(&image, table + 24);
        let index = (successor(&image, kind) - first) / 24;
        let names = word(&image, 40) + 64 * (word(&image, table + 40) & 0xffff_ffff);
        let start = word(&image, names + 24);
        let size = word(&image, names + 32);
        for boundary in [0, index as u32 + 1, u32::MAX] {
            let mut copy = image.clone();
            copy[table + 44..table + 48].copy_from_slice(&boundary.to_le_bytes());
            s.reject(&copy, "invalid ELF global symbol range");
        }
        for at in [start, start + size - 1] {
            let mut copy = image.clone();
            copy[at] = b'x';
            s.reject(&copy, "invalid ELF string table");
        }
    }
}

#[test]
fn requires_a_section_table_before_interpreting_linked_symbols() {
    let s = Session::new();
    s.cc(&["-no-pie", "caller.c", "successor.o", "-o", "app"]);
    let mut image = fs::read(s.path("app")).unwrap();
    image[58] = 1;
    s.reject(&image, "expected a linked ELF section table");
    image[58..64].fill(0);
    set(&mut image, 40, 0);
    s.reject(&image, "expected a linked ELF section table");
}

#[test]
fn rejects_incomplete_object_snapshots_before_checking_the_certificate() {
    let (s, image, _) = library();
    let object = fs::read(s.path("successor.o")).unwrap();
    for n in [0, 63, 64, object.len() - 1] {
        fs::write(s.path("successor.o"), &object[..n]).unwrap();
        let reason = if n < 64 {
            "expected a compatible relocatable ELF .o file"
        } else {
            "invalid link input range"
        };
        s.reject(&image, reason);
    }
}
