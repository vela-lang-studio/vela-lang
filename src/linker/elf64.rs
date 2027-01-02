//! Compare the instructions of a single, self-contained function before and after linking.
use crate::Diagnostic;
use crate::target::linux_x86_64::{ELF_HEADER, ElfKind, PAGE_SIZE, elf_kind};

type Check<T> = Result<T, &'static str>;
type Section = [u8; 64];
type Symbol = [u8; 24];
type Segment = [u8; 56];

// Callers pass fixed-size ELF records and constant field offsets.
fn half(record: &[u8], at: usize) -> usize {
    u16::from_le_bytes(record[at..at + 2].try_into().unwrap()) as usize
}
fn word(record: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(record[at..at + 4].try_into().unwrap())
}
fn wide(record: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(record[at..at + 8].try_into().unwrap())
}

fn region(data: &[u8], start: u64, size: u64) -> Check<&[u8]> {
    usize::try_from(start)
        .ok()
        .and_then(|start| data.get(start..))
        .and_then(|data| data.get(..usize::try_from(size).ok()?))
        .ok_or("invalid ELF file range")
}

fn virtual_end(address: u64, size: u64) -> Check<u64> {
    address
        .checked_add(size)
        .filter(|end| *end <= i64::MAX as u64)
        .ok_or("invalid ELF address range")
}

struct Elf<'a> {
    data: &'a [u8],
    kind: ElfKind,
    sections: &'a [Section],
}

impl<'a> Elf<'a> {
    fn read(data: &'a [u8]) -> Check<Self> {
        let header = data
            .first_chunk::<ELF_HEADER>()
            .ok_or("truncated ELF header")?;
        let kind = elf_kind(header).ok_or("incompatible ELF header")?;
        let count = half(header, 60);
        if !(1..0xff00).contains(&count) || half(header, 58) != 64 {
            return Err("unsupported ELF section table");
        }
        let sections = region(data, wide(header, 40), count as u64 * 64)?
            .as_chunks::<64>()
            .0;
        if word(&sections[0], 4) != 0 {
            return Err("invalid ELF null section");
        }
        let elf = Self {
            data,
            kind,
            sections,
        };
        for section in &sections[1..] {
            if word(section, 4) != 8 {
                elf.contents(section)?;
            }
        }
        Ok(elf)
    }

    fn contents(&self, section: &Section) -> Check<&'a [u8]> {
        region(self.data, wide(section, 24), wide(section, 32))
    }

    fn section(&self, index: usize) -> Check<&'a Section> {
        self.sections.get(index).ok_or("invalid ELF section index")
    }

    fn symbols(&self) -> Check<(&'a [Symbol], &'a [u8])> {
        let mut tables = self.sections.iter().filter(|s| word(*s, 4) == 2);
        let table = tables.next().ok_or("missing ELF symbol table")?;
        let (entries, tail) = self.contents(table)?.as_chunks::<24>();
        if tables.next().is_some()
            || wide(table, 56) != 24
            || entries.is_empty()
            || !tail.is_empty()
        {
            return Err("invalid ELF symbol table");
        }
        if entries[0] != [0; 24] {
            return Err("invalid ELF null symbol");
        }
        let names = self.section(word(table, 40) as usize)?;
        if word(names, 4) != 3 {
            return Err("invalid ELF string table");
        }
        Ok((entries, self.contents(names)?))
    }

    fn programs(&self) -> Check<&'a [Segment]> {
        let count = half(self.data, 56);
        if count == 0 || half(self.data, 54) != 56 {
            return Err("invalid ELF program headers");
        }
        Ok(region(self.data, wide(self.data, 32), count as u64 * 56)?
            .as_chunks::<56>()
            .0)
    }

    fn check_mapping(&self, symbol: &Symbol) -> Check<()> {
        let address = wide(symbol, 8);
        let size = wide(symbol, 16);
        let section = self.section(half(symbol, 6))?;
        // code() has checked the section extent and the function within it.
        let file = wide(section, 24) + (address - wide(section, 16));
        let end = virtual_end(address, size)?;
        let mut mapped = false;
        let entry = wide(self.data, 24);
        let mut executable = false;
        let mut interpreter = false;
        for segment in self.programs()? {
            if word(segment, 0) == 3 {
                let path = region(self.data, wide(segment, 8), wide(segment, 32))?;
                if interpreter || path.first() != Some(&b'/') || path.last() != Some(&0) {
                    return Err("invalid ELF interpreter");
                }
                interpreter = true;
            }
            if word(segment, 0) != 1 {
                continue;
            }
            let offset = wide(segment, 8);
            let base = wide(segment, 16);
            let len = wide(segment, 32);
            region(self.data, offset, len)?;
            let memory = virtual_end(base, wide(segment, 40))?;
            if len > wide(segment, 40) {
                return Err("invalid ELF load segment");
            }
            let align = wide(segment, 48);
            if base % PAGE_SIZE != offset % PAGE_SIZE
                || align != 0
                    && (!align.is_power_of_two()
                        || align > i64::MAX as u64
                        || offset % align != base % align)
            {
                return Err("invalid ELF segment alignment");
            }
            executable |= word(segment, 4) & 1 != 0 && (base..base + len).contains(&entry);
            if file >= offset
                && file + size <= offset + len
                && address.checked_sub(base) == Some(file - offset)
            {
                if word(segment, 4) != 5 {
                    return Err("expected a read-only executable function mapping");
                }
                if mapped {
                    return Err("ambiguous ELF function mapping");
                }
                mapped = true;
            } else {
                let alias = len != 0 && offset < file + size && file < offset + len;
                let shared_page = base < memory
                    && address / PAGE_SIZE <= (memory - 1) / PAGE_SIZE
                    && base / PAGE_SIZE <= (end - 1) / PAGE_SIZE;
                if alias || shared_page {
                    return Err("ambiguous ELF function mapping");
                }
            }
        }
        if !mapped {
            return Err("unmapped function");
        }
        if !executable || entry == 0 || self.kind == ElfKind::PositionIndependent && !interpreter {
            return Err("expected an executable ELF entry");
        }
        Ok(())
    }

    fn code(&self, symbol: &Symbol) -> Check<&'a [u8]> {
        if half(symbol, 4) != 0x12 || wide(symbol, 16) == 0 {
            return Err("expected a defined strong ELF function");
        }
        let section = self.section(half(symbol, 6))?;
        if word(section, 4) != 1 || wide(section, 8) != 6 {
            return Err("expected read-only executable ELF code");
        }
        let offset = wide(symbol, 8)
            .checked_sub(wide(section, 16))
            .ok_or("invalid ELF function address")?;
        region(self.contents(section)?, offset, wide(symbol, 16))
    }
}

fn string(data: &[u8], index: u32) -> Check<&[u8]> {
    let tail = data
        .get(index as usize..)
        .ok_or("invalid ELF string offset")?;
    std::ffi::CStr::from_bytes_until_nul(tail)
        .map(|s| s.to_bytes())
        .map_err(|_| "unterminated ELF string")
}

fn compare(object: &[u8], image: &[u8]) -> Check<usize> {
    let input = Elf::read(object)?;
    if input
        .sections
        .iter()
        .any(|section| matches!(word(section, 4), 4 | 9 | 19))
    {
        return Err("expected a relocation-free ELF function");
    }
    let (symbols, names) = input.symbols()?;
    let [_, function] = symbols else {
        return Err("expected a single ELF function");
    };
    if input.kind != ElfKind::Relocatable
        || wide(function, 8) != 0
        || wide(function, 16) != wide(input.section(half(function, 6))?, 32)
    {
        return Err("expected a single relocatable ELF function");
    }
    let name = string(names, word(function, 0))?;
    if name.is_empty() {
        return Err("empty ELF symbol name");
    }
    let expected = input.code(function)?;
    let output = Elf::read(image)?;
    if output.kind == ElfKind::Relocatable {
        return Err("expected a linked ELF image");
    }
    let (symbols, names) = output.symbols()?;
    let mut definition = None;
    for symbol in symbols {
        if string(names, word(symbol, 0))? == name && definition.replace(symbol).is_some() {
            return Err("ambiguous linked function");
        }
    }
    let symbol = definition.ok_or("missing linked function")?;
    if wide(symbol, 16) != expected.len() as u64 {
        return Err("function size differs");
    }
    if output.code(symbol)? != expected {
        return Err("function bytes differ");
    }
    output.check_mapping(symbol)?;
    Ok(expected.len())
}

/// Compare one function in an ELF object to its linked definition.
pub fn check_linked_function(object: &[u8], image: &[u8]) -> Result<usize, Diagnostic> {
    compare(object, image).map_err(|error| Diagnostic::tool(format!("linked ELF: {error}")))
}
