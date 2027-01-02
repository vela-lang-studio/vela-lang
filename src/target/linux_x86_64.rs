//! Properties of emitted Linux x86-64 files, independent of the compiler process.
pub(crate) const PAGE_SIZE: u64 = 4096;
pub(crate) const ELF_HEADER: usize = 64;
const IDENT: &[u8; 7] = b"\x7fELF\x02\x01\x01"; // ELF64, little endian, current version
const MACHINE: u16 = 62; // EM_X86_64
const VERSION: u32 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(crate) enum ElfKind {
    Relocatable = 1,
    Executable = 2,
    PositionIndependent = 3,
}

/// Initialize only the common fields. Each emitter owns its tables and sections.
pub(crate) fn write_header(bytes: &mut [u8], kind: ElfKind) {
    let header = &mut bytes[..ELF_HEADER];
    header[..7].copy_from_slice(IDENT);
    header[16..18].copy_from_slice(&(kind as u16).to_le_bytes());
    header[18..20].copy_from_slice(&MACHINE.to_le_bytes());
    header[20..24].copy_from_slice(&VERSION.to_le_bytes());
    header[52..54].copy_from_slice(&(ELF_HEADER as u16).to_le_bytes());
}

/// Recognize the target and file kind only. Section validation is a separate step.
pub(crate) fn elf_kind(header: &[u8; ELF_HEADER]) -> Option<ElfKind> {
    if header[..7] == *IDENT
        && matches!(header[7], 0 | 3) // System V or GNU/Linux
        && header[8] == 0
        && header[18..20] == MACHINE.to_le_bytes()
        && header[20..24] == VERSION.to_le_bytes()
        && header[52..54] == (ELF_HEADER as u16).to_le_bytes()
    {
        return [
            ElfKind::Relocatable,
            ElfKind::Executable,
            ElfKind::PositionIndependent,
        ]
        .into_iter()
        .find(|&kind| header[16..18] == (kind as u16).to_le_bytes());
    }
    None
}

pub(crate) const CACHE_ID: &[u8] = b"linux-x86_64-sysv-elf64-le";

pub(super) fn file_parts(kind: super::NativeTarget) -> (&'static str, &'static str) {
    use super::NativeTarget::*;
    match kind {
        Executable => ("", ""),
        Object | ApplicationObject => ("", ".o"),
        Freestanding => ("", ".bare.o"),
        Shared => ("lib", ".so"),
        Static => ("lib", ".a"),
    }
}
