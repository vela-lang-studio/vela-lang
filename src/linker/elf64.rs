//! Compare the instructions of a single, self-contained function before and after linking.
use crate::Diagnostic;
use crate::target::linux_x86_64::{ELF_HEADER, ElfKind, PAGE_SIZE, elf_kind};

mod retained;
mod tables;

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

fn maps(segment: &Segment, offset: u64, address: u64, size: u64) -> bool {
    let Some(delta) = offset.checked_sub(wide(segment, 8)) else {
        return false;
    };
    address.checked_sub(wide(segment, 16)) == Some(delta)
        && wide(segment, 32)
            .checked_sub(delta)
            .is_some_and(|len| len >= size)
}

struct Elf<'a> {
    data: &'a [u8],
    kind: ElfKind,
    sections: &'a [Section],
    programs: &'a [Segment],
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
        let programs = if kind == ElfKind::Relocatable {
            &[][..]
        } else {
            let count = half(header, 56);
            if count == 0 || half(header, 54) != 56 {
                return Err("invalid ELF program headers");
            }
            region(data, wide(header, 32), count as u64 * 56)?
                .as_chunks::<56>()
                .0
        };
        let elf = Self {
            data,
            kind,
            sections,
            programs,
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

    fn table(&self, kind: u32) -> Check<Option<&'a Section>> {
        let mut tables = self.sections.iter().filter(|s| word(*s, 4) == kind);
        let table = tables.next();
        if tables.next().is_some() {
            return Err("duplicate ELF table");
        }
        Ok(table)
    }

    fn symbols(&self, table: &Section) -> Check<(&'a [Symbol], &'a [u8])> {
        let (entries, tail) = self.contents(table)?.as_chunks::<24>();
        if wide(table, 56) != 24 || entries.is_empty() || !tail.is_empty() {
            return Err("invalid ELF symbol table");
        }
        if entries[0] != [0; 24] {
            return Err("invalid ELF null symbol");
        }
        let names = self.section(word(table, 40) as usize)?;
        if word(names, 4) != 3 {
            return Err("invalid ELF string table");
        }
        let strings = self.contents(names)?;
        if strings.first() != Some(&0) || strings.last() != Some(&0) {
            return Err("invalid ELF string table");
        }
        if !(1..=entries.len()).contains(&(word(table, 44) as usize)) {
            return Err("invalid ELF local symbol count");
        }
        Ok((entries, strings))
    }

    fn definition(&self, table: Option<&Section>, name: &[u8]) -> Check<Option<&'a Symbol>> {
        let Some(table) = table else {
            return Ok(None);
        };
        let (symbols, names) = self.symbols(table)?;
        let mut found = None;
        for (index, symbol) in symbols.iter().enumerate().skip(1) {
            let id = half(symbol, 6);
            if !matches!(id, 0 | 0xfff1 | 0xfff2) {
                let section = self.section(id)?;
                if symbol[4] & 15 == 2 {
                    let base = wide(section, 16);
                    if wide(section, 8) & 6 != 6
                        || wide(section, 32) > i64::MAX as u64
                        || base > i64::MAX as u64
                        || wide(symbol, 8) > i64::MAX as u64
                        || wide(symbol, 8)
                            .checked_sub(base)
                            .is_none_or(|delta| delta >= wide(section, 32))
                    {
                        return Err("invalid ELF function section");
                    }
                }
            }
            // The last byte is already known to be NUL. Compare only the needed prefix.
            let key = names
                .get(word(symbol, 0) as usize..)
                .filter(|key| !key.is_empty())
                .ok_or("invalid ELF string offset")?;
            if key[0] == 0 && symbol[4] >> 4 != 0 {
                return Err("empty ELF symbol name");
            }
            if key.starts_with(name) && key.get(name.len()) == Some(&0) {
                if index < word(table, 44) as usize {
                    return Err("linked function in local symbol range");
                }
                if found.replace(symbol).is_some() {
                    return Err("ambiguous linked function");
                }
            }
        }
        Ok(found)
    }

    fn shared(&self) -> bool {
        self.kind == ElfKind::PositionIndependent && wide(self.data, 24) == 0
    }

    fn linked_symbol(&self, name: &[u8]) -> Check<&'a Symbol> {
        let regular = self.table(2)?;
        let dynamic = self.table(11)?;
        if self.kind == ElfKind::PositionIndependent && !self.shared() && dynamic.is_none() {
            if !self.retained_static_pie() {
                return Err("invalid retained static PIE layout without a dynamic symbol table");
            }
        } else {
            self.check_dynamic(dynamic)?;
        }
        let symbol = self.definition(regular, name)?;
        let exported = self.definition(dynamic, name)?;
        if symbol.is_none() && regular.is_some() || self.shared() && exported.is_none() {
            return Err("missing linked function");
        }
        if let (Some(left), Some(right)) = (symbol, exported)
            && left[4..] != right[4..]
        {
            return Err("inconsistent linked function");
        }
        symbol.or(exported).ok_or("missing linked function")
    }

    fn check_mapping(&self, file: u64, address: u64, size: u64) -> Check<()> {
        let end = virtual_end(address, size)?;
        self.check_relocations(address / PAGE_SIZE..=(end - 1) / PAGE_SIZE)?;
        let mut mapped = false;
        let entry = wide(self.data, 24);
        let mut executable = false;
        let mut interpreter = false;
        for segment in self.programs {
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
            if maps(segment, file, address, size) {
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
        if self.shared() && interpreter || !self.shared() && (!executable || entry == 0) {
            return Err("expected an executable ELF entry");
        }
        Ok(())
    }

    fn code(&self, symbol: &Symbol) -> Check<&'a [u8]> {
        if half(symbol, 4) != 0x12
            || !(1..0xff00).contains(&half(symbol, 6))
            || wide(symbol, 16) == 0
        {
            return Err("expected a defined strong ELF function");
        }
        let section = self.section(half(symbol, 6))?;
        if word(section, 4) != 1 || wide(section, 8) != 6 {
            return Err("expected read-only executable ELF code");
        }
        let offset = wide(symbol, 8)
            .checked_sub(wide(section, 16))
            .ok_or("invalid ELF function address")?;
        let bytes = region(self.contents(section)?, offset, wide(symbol, 16))?;
        if self.kind != ElfKind::Relocatable {
            self.check_mapping(
                wide(section, 24) + offset,
                wide(symbol, 8),
                wide(symbol, 16),
            )?;
        }
        Ok(bytes)
    }
}

fn string(data: &[u8], index: u64) -> Check<&[u8]> {
    let index = usize::try_from(index).map_err(|_| "invalid ELF string offset")?;
    let tail = data.get(index..).ok_or("invalid ELF string offset")?;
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
    let table = input.table(2)?.ok_or("missing ELF symbol table")?;
    let (symbols, names) = input.symbols(table)?;
    let [_, function] = symbols else {
        return Err("expected a single ELF function");
    };
    if input.kind != ElfKind::Relocatable
        || wide(function, 8) != 0
        || wide(function, 16) != wide(input.section(half(function, 6))?, 32)
    {
        return Err("expected a single relocatable ELF function");
    }
    if word(table, 44) != 1 {
        return Err("input function in local symbol range");
    }
    let name = string(names, word(function, 0).into())?;
    if name.is_empty() {
        return Err("empty ELF symbol name");
    }
    let expected = input.code(function)?;
    let output = Elf::read(image)?;
    if output.kind == ElfKind::Relocatable {
        return Err("expected a linked ELF image");
    }
    let symbol = output.linked_symbol(name)?;
    let actual = output.code(symbol)?;
    if actual.len() != expected.len() {
        return Err("function size differs");
    }
    if actual != expected {
        return Err("function bytes differ");
    }
    Ok(expected.len())
}

/// Return the number of identical, file-backed instruction bytes in one linked function.
///
/// The input must be a single relocation-free Linux x86-64 ELF function object.
/// The image must retain an unambiguous symbol and a unique read-only executable
/// mapping at its file offset. A shared library must also export the function.
/// For static position-independent executables, only the Xeno layout with
/// retained symbols is supported.
///
/// This compares two snapshots only. Use [`crate::check_certificate`] with the
/// same object to check its source and proof. This check does not verify an
/// entire executable, dynamic loading, interposition or subsequent execution.
pub fn check_linked_function(object: &[u8], image: &[u8]) -> Result<usize, Diagnostic> {
    compare(object, image).map_err(|error| Diagnostic::tool(format!("linked ELF: {error}")))
}
