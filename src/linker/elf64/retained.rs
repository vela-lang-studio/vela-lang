//! A static PIE has neither a loader nor a dynamic symbol table. Accept only
//! the Xeno static layout so missing dynamic metadata cannot select this path.
use super::{Elf, PAGE_SIZE, Section, Segment, half, wide, word};

const ENTRY: u64 = 512;

fn segment(header: &Segment, kind: u32, flags: u32, fields: [u64; 6]) -> bool {
    word(header, 0) == kind
        && word(header, 4) == flags
        && fields
            .iter()
            .enumerate()
            .all(|(i, value)| wide(header, 8 + i * 8) == *value)
}

fn section(header: &Section, name: u32, kind: u32, file: u64, size: u64) -> bool {
    let (flags, address, link, info, align, stride) = match kind {
        1 => (6, file, 0, 0, 16, 0), // .text
        2 => (0, 0, 3, 1, 8, 24),    // .symtab
        3 => (0, 0, 0, 0, 1, 0),     // string tables
        8 => (3, file, 0, 0, 8, 0),  // .bss
        _ => return false,
    };
    word(header, 0) == name
        && word(header, 4) == kind
        && wide(header, 8) == flags
        && wide(header, 16) == address
        && wide(header, 24) == file
        && wide(header, 32) == size
        && word(header, 40) == link
        && word(header, 44) == info
        && wide(header, 48) == align
        && wide(header, 56) == stride
}

impl Elf<'_> {
    pub(super) fn retained_static_pie(&self) -> bool {
        let [code, zero @ .., stack] = self.programs else {
            return false;
        };
        let [null, text, symbols, strings, bss @ .., names] = self.sections else {
            return false;
        };
        if self.data.len() < ENTRY as usize
            || wide(self.data, 24) != ENTRY
            || wide(self.data, 32) != 64
            || half(self.data, 62) != self.sections.len() - 1
            || word(self.data, 48) != 0
            || self.data[7..16].iter().any(|b| *b != 0)
            || *null != [0; 64]
        {
            return false;
        }
        let end = wide(code, 32);
        if !(ENTRY + 1..=0x7fff_ffff).contains(&end)
            || !segment(code, 1, 5, [0, 0, 0, end, end, PAGE_SIZE])
            || !segment(stack, 0x6474_e551, 6, [0, 0, 0, 0, 0, 16])
            || !section(text, 1, 1, ENTRY, end - ENTRY)
        {
            return false;
        }

        let base = end.next_multiple_of(PAGE_SIZE);
        if base > 0x7fff_ffff {
            return false;
        }
        let (sym, name, table): (u64, u32, &[u8]) = match (zero, bss) {
            ([], []) => (
                end.next_multiple_of(8),
                23,
                b"\0.text\0.symtab\0.strtab\0.shstrtab\0",
            ),
            ([load], [section_header]) => {
                let memory = wide(load, 40);
                if memory == 0
                    || memory > 0x7fff_ffff - base
                    || !segment(load, 1, 6, [base, base, base, 0, memory, PAGE_SIZE])
                    || !section(section_header, 23, 8, base, memory)
                {
                    return false;
                }
                (base, 28, b"\0.text\0.symtab\0.strtab\0.bss\0.shstrtab\0")
            }
            _ => return false,
        };
        if self.data[64 + 56 * self.programs.len()..ENTRY as usize]
            .iter()
            .any(|b| *b != 0)
        {
            return false;
        }
        // The ELF reader already bounded each file-backed section. Require
        // consecutive tables before using each length to locate its successor.
        if !section(symbols, 7, 2, sym, wide(symbols, 32)) {
            return false;
        }
        let strtab = sym + wide(symbols, 32);
        if !section(strings, 15, 3, strtab, wide(strings, 32)) {
            return false;
        }
        let shstrtab = strtab + wide(strings, 32);
        if !section(names, name, 3, shstrtab, table.len() as u64)
            || self.contents(names) != Ok(table)
        {
            return false;
        }
        let first = shstrtab + table.len() as u64;
        let shoff = wide(self.data, 40);
        shoff == first.next_multiple_of(8)
            && shoff + self.sections.len() as u64 * 64 == self.data.len() as u64
            && self.data[first as usize..shoff as usize]
                .iter()
                .all(|b| *b == 0)
    }
}
