use crate::Diagnostic;
use crate::target::linux_x86_64::{ELF_HEADER as HEADER, ElfKind, write_header};

const SEGMENT: usize = 56;
pub const PREFIX: usize = HEADER + 2 * SEGMENT;

pub fn finish(mut bytes: Vec<u8>, entry: usize) -> Result<Vec<u8>, Diagnostic> {
    if bytes.len() > i32::MAX as usize {
        return Err(Diagnostic::new(
            0,
            "program exceeds the 2 GiB relative-address range",
        ));
    }
    let size = bytes.len() as u64;
    let h = &mut bytes[..HEADER];
    write_header(h, ElfKind::PositionIndependent);
    h[24..32].copy_from_slice(&(entry as u64).to_le_bytes());
    h[32..40].copy_from_slice(&(HEADER as u64).to_le_bytes());
    h[54..56].copy_from_slice(&(SEGMENT as u16).to_le_bytes());
    h[56..58].copy_from_slice(&2u16.to_le_bytes());

    let code = &mut bytes[HEADER..HEADER + SEGMENT];
    code[..4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    code[4..8].copy_from_slice(&5u32.to_le_bytes()); // R-X
    code[32..40].copy_from_slice(&size.to_le_bytes());
    code[40..48].copy_from_slice(&size.to_le_bytes());
    code[48..56].copy_from_slice(&4096u64.to_le_bytes());

    let stack = &mut bytes[HEADER + SEGMENT..PREFIX];
    stack[..4].copy_from_slice(&0x6474e551u32.to_le_bytes()); // PT_GNU_STACK
    stack[4..8].copy_from_slice(&6u32.to_le_bytes()); // RW-
    stack[48..56].copy_from_slice(&16u64.to_le_bytes());
    Ok(bytes)
}
