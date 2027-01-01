use super::{Diagnostic, Emitter, Function};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, ops::Range, path::PathBuf};

pub(crate) struct Module {
    pub range: Range<usize>,
    pub base: usize,
    pub targets: Vec<usize>,
    pub path: PathBuf,
    pub reused: bool,
}

#[derive(Default)]
pub(super) struct Relocations {
    pub runtime: Vec<usize>,
    pub positions: Vec<usize>,
}

fn number(bytes: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.split_off(..4)?.try_into().ok()?) as usize)
}

fn put(data: &mut Vec<u8>, value: usize) {
    data.extend((value as u32).to_le_bytes());
}

impl Module {
    pub(super) fn emit<'a>(
        &mut self,
        code: &mut Emitter<'a>,
        functions: &'a [Function],
        starts: &mut Vec<usize>,
    ) -> Result<(), Diagnostic> {
        let base = code.bytes.len();
        let calls = code.calls.len();
        let literals = code.literals.len();
        if self.restore(code, starts).is_some() {
            self.reused = true;
            return Ok(());
        }
        starts.truncate(self.range.start);
        code.calls.truncate(calls);
        code.literals.truncate(literals);
        code.bytes.truncate(base);
        code.relocations = Some(Relocations::default());
        code.functions(functions, starts)?;
        let sites = code.relocations.take().unwrap();
        if code.bytes.len() <= i32::MAX as usize {
            let mut data = Vec::new();
            put(&mut data, code.bytes.len() - base);
            data.extend_from_slice(&code.bytes[base..]);
            for &start in &starts[self.range.clone()] {
                put(&mut data, start - base);
            }
            // Store the call's index in this package's checked traversal. Global
            // function indices may change when dependencies gain or lose code.
            let mut slots = vec![0; self.range.end];
            for (i, &id) in self.targets.iter().enumerate() {
                slots[id] = i;
            }
            put(&mut data, code.calls.len() - calls);
            for &(site, id) in &code.calls[calls..] {
                put(&mut data, site - base);
                put(&mut data, slots[id]);
            }
            put(&mut data, code.literals.len() - literals);
            for (site, text) in &code.literals[literals..] {
                put(&mut data, site - base);
                put(&mut data, text.len());
                data.extend_from_slice(text.as_bytes());
            }
            put(&mut data, base);
            put(&mut data, self.base);
            for group in [sites.runtime, sites.positions] {
                put(&mut data, group.len());
                for site in group {
                    put(&mut data, site - base);
                }
            }
            let _ = self.save(&data);
        }
        Ok(())
    }

    fn checksum(&self, data: &[u8]) -> [u8; 32] {
        let mut h = Sha256::new_with_prefix(self.path.file_name().unwrap().as_encoded_bytes());
        h.update(data);
        h.finalize().into()
    }

    fn save(&self, data: &[u8]) -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        file.write_all(&self.checksum(data))?;
        file.write_all(data)?;
        file.persist(&self.path)?;
        Ok(())
    }

    fn restore(&self, code: &mut Emitter<'_>, starts: &mut Vec<usize>) -> Option<()> {
        if !self.path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let data = fs::read(&self.path).ok()?;
        let (checksum, mut bytes) = data.split_at_checked(32)?;
        if checksum != self.checksum(bytes) {
            return None;
        }
        let base = code.bytes.len();
        let len = number(&mut bytes)?;
        code.bytes.extend_from_slice(bytes.split_off(..len)?);
        let image = &mut code.bytes[base..];
        for _ in self.range.clone() {
            let start = number(&mut bytes)?;
            image.get(start)?;
            starts.push(base + start);
        }
        for _ in 0..number(&mut bytes)? {
            let site = number(&mut bytes)?;
            image.get(site..site + 4)?;
            let id = *self.targets.get(number(&mut bytes)?)?;
            code.calls.push((base + site, id));
        }
        for _ in 0..number(&mut bytes)? {
            let site = number(&mut bytes)?;
            image.get(site..site + 4)?;
            let len = number(&mut bytes)?;
            let text = std::str::from_utf8(bytes.split_off(..len)?).ok()?;
            code.literals.push((base + site, text.into()));
        }
        let previous_code = number(&mut bytes)?;
        let previous_source = number(&mut bytes)?;
        // A runtime branch moves away from its target as this module moves
        // forward. Absolute source positions move in the opposite direction.
        for delta in [
            previous_code.wrapping_sub(base),
            self.base.wrapping_sub(previous_source),
        ] {
            for _ in 0..number(&mut bytes)? {
                let site = number(&mut bytes)?;
                let field = image.get_mut(site..site + 4)?;
                let old = u32::from_le_bytes(field.try_into().ok()?);
                field.copy_from_slice(&old.wrapping_add(delta as u32).to_le_bytes());
            }
        }
        bytes.is_empty().then_some(())
    }
}
