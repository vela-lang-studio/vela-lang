//! A single self-contained ELF64 relocatable object with no relocations.
use crate::target::linux_x86_64::{ELF_HEADER, ElfKind, write_header};
use sha2::{Digest, Sha256};

pub(super) const TEXT: usize = ELF_HEADER;

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..offset + 8].copy_from_slice(&(value as u64).to_le_bytes());
}

pub(super) fn object(source: &str, name: &str, code: &[u8]) -> Vec<u8> {
    let mut obj = vec![0; TEXT];
    write_header(&mut obj, ElfKind::Relocatable);
    obj[58] = 64;
    obj[60] = 6;
    obj[62] = 3;
    obj.extend_from_slice(code);
    let digest = obj.len();
    obj.extend_from_slice(&Sha256::digest(source));
    let strings = obj.len();
    let names = b"\0.text\0.symtab\0.strtab\0.note.GNU-stack\0.xeno.source\0";
    obj.extend_from_slice(names);
    obj.extend_from_slice(name.as_bytes());
    obj.push(0);
    let size = obj.len() - strings;
    let symbols = obj.len().next_multiple_of(8);
    let sections = symbols + 48;
    obj.resize(sections + 6 * 64, 0);
    put64(&mut obj, 40, sections);
    let function = symbols + 24;
    put32(&mut obj, function, names.len() as u32);
    obj[function + 4] = 0x12; // STB_GLOBAL | STT_FUNC
    obj[function + 6] = 1;
    put64(&mut obj, function + 16, code.len());

    // The section-name and symbol-name tables can share the same STRTAB.
    for (id, name, ty, flags, offset, len, align) in [
        (1, 1, 1, 6, TEXT, code.len(), 16),
        (2, 7, 2, 0, symbols, 48, 8),
        (3, 15, 3, 0, strings, size, 1),
        (4, 23, 1, 0, strings, 0, 1),
        (5, 39, 1, 0, digest, 32, 1),
    ] {
        let base = sections + id * 64;
        put32(&mut obj, base, name);
        put32(&mut obj, base + 4, ty);
        put64(&mut obj, base + 8, flags);
        put64(&mut obj, base + 24, offset);
        put64(&mut obj, base + 32, len);
        put64(&mut obj, base + 48, align);
    }
    let symtab = sections + 2 * 64;
    put32(&mut obj, symtab + 40, 3);
    put32(&mut obj, symtab + 44, 1);
    put64(&mut obj, symtab + 56, 24);
    obj
}
