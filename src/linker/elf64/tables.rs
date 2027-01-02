//! Check that the dynamic section, symbols and strings agree with the program headers.
use super::{Check, Elf, ElfKind, PAGE_SIZE, Section, maps, string, virtual_end, wide, word};

impl Elf<'_> {
    pub(super) fn check_relocations(&self, pages: std::ops::RangeInclusive<u64>) -> Check<()> {
        for section in self.sections {
            if word(section, 8) & 2 == 0 {
                continue;
            }
            let stride = match word(section, 4) {
                4 => 24,
                9 => 16,
                19 => return Err("unsupported packed ELF relocations"),
                _ => continue,
            };
            if wide(section, 56) != stride || !wide(section, 32).is_multiple_of(stride) {
                return Err("invalid ELF relocation table");
            }
            for entry in self.contents(section)?.chunks_exact(stride as usize) {
                let site = wide(entry, 0);
                virtual_end(site, 1)?;
                if pages.contains(&(site / PAGE_SIZE)) {
                    return Err("relocation on linked function page");
                }
            }
        }
        Ok(())
    }

    pub(super) fn check_dynamic(&self, symbols: Option<&Section>) -> Check<()> {
        let programs = self.programs()?;
        let mut segments = programs.iter().filter(|p| word(*p, 0) == 2);
        let Some(symbols) = symbols else {
            if self.kind == ElfKind::PositionIndependent || segments.next().is_some() {
                return Err("missing ELF dynamic symbol table");
            }
            return Ok(());
        };
        if !self.shared() && !programs.iter().any(|p| word(p, 0) == 3) {
            return Err("missing ELF interpreter");
        }
        let segment = segments.next().ok_or("missing ELF dynamic segment")?;
        let table = self.table(6)?.ok_or("missing ELF dynamic section")?;
        if segments.next().is_some()
            || wide(table, 32) == 0
            || wide(segment, 8) != wide(table, 24)
            || wide(segment, 16) != wide(table, 16)
            || wide(segment, 32) != wide(table, 32)
            || wide(table, 56) != 16
            || !wide(table, 32).is_multiple_of(16)
            || word(table, 40) != word(symbols, 40)
        {
            return Err("invalid ELF dynamic table");
        }
        let start = wide(table, 24);
        let end = start + wide(table, 32);
        let overlaps = |pos: u64, size: u64| size > 0 && pos < end && start < pos + size;
        if start < 64
            || overlaps(wide(self.data, 32), programs.len() as u64 * 56)
            || overlaps(wide(self.data, 40), self.sections.len() as u64 * 64)
        {
            return Err("overlapping ELF dynamic table");
        }
        for section in self.sections {
            if !matches!(word(section, 4), 6 | 8)
                && overlaps(wide(section, 24), self.contents(section)?.len() as u64)
            {
                return Err("overlapping ELF dynamic table");
            }
        }
        let names = self.section(word(symbols, 40) as usize)?;
        for section in [table, symbols, names] {
            if !programs.iter().any(|p| {
                word(p, 0) == 1 && maps(p, wide(section, 24), wide(section, 16), wide(section, 32))
            }) {
                return Err("unmapped ELF dynamic section");
            }
        }
        let mut required = [
            (5, Some(wide(names, 16))),
            (6, Some(wide(symbols, 16))),
            (10, Some(wide(names, 32))),
            (11, Some(24)),
        ];
        let mut hash = false;
        let mut soname = false;
        let strings = self.contents(names)?;
        for entry in self.contents(table)?.as_chunks::<16>().0 {
            match (wide(entry, 0), wide(entry, 8)) {
                (0, _) if hash && required.iter().all(|(_, value)| value.is_none()) => {
                    return Ok(());
                }
                (0, _) => return Err("incomplete ELF dynamic table"),
                (4 | 0x6fff_fef5, _) => hash = true,
                (0x6fff_fffb, flags) if self.shared() && flags & 0x0800_0000 != 0 => {
                    return Err("expected shared library, found PIE");
                }
                (1, value) if self.shared() => {
                    let name = string(
                        strings,
                        u32::try_from(value).map_err(|_| "invalid ELF dependency offset")?,
                    )?;
                    let name = str::from_utf8(name).map_err(|_| "invalid ELF dependency name")?;
                    if name.is_empty()
                        || name.contains(['/', ':', '$'])
                        || name.chars().any(char::is_control)
                    {
                        return Err("invalid ELF dependency name");
                    }
                }
                (14, value) => {
                    if !self.shared() || soname {
                        return Err("unexpected ELF SONAME");
                    }
                    string(
                        strings,
                        u32::try_from(value).map_err(|_| "invalid ELF SONAME offset")?,
                    )?;
                    soname = true;
                }
                (22, _) => return Err("unsupported text relocation"),
                (30, flags) if flags & 4 != 0 => return Err("unsupported text relocation"),
                (35..=37, _) => return Err("unsupported packed ELF relocations"),
                (tag, value) => {
                    if let Some((_, expected)) =
                        required.iter_mut().find(|(wanted, _)| *wanted == tag)
                        && expected.take() != Some(value)
                    {
                        return Err("invalid ELF dynamic table entry");
                    }
                }
            }
        }
        Err("unterminated ELF dynamic table")
    }
}
