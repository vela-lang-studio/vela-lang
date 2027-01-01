use super::{Diagnostic, Emitter, Function};
use crate::parse::Group;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io::Write, path::PathBuf};

pub(crate) struct Fragment {
    base: usize,
    path: PathBuf,
    cached: Option<Vec<u8>>,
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

impl Fragment {
    pub(crate) fn load(path: PathBuf, base: usize) -> Self {
        let mut module = Self {
            path,
            base,
            cached: None,
        };
        module.cached = module.read();
        module
    }

    pub(crate) fn reused(&self) -> bool {
        self.cached.is_some()
    }

    pub(super) fn emit<'a>(
        &self,
        code: &mut Emitter<'a>,
        functions: &'a [Function],
        starts: &mut Vec<usize>,
        group: &Group,
    ) -> Result<(), Diagnostic> {
        let base = code.bytes.len();
        let calls = code.calls.len();
        let literals = code.literals.len();
        if let Some(cached) = &self.cached {
            return self
                .restore(&cached[32..], code, starts, group)
                .ok_or_else(|| Diagnostic::tool("invalid cached package"));
        }
        code.relocations = Some(Relocations::default());
        code.functions(&functions[group.range.clone()], starts)?;
        let sites = code.relocations.take().unwrap();
        if code.bytes.len() <= i32::MAX as usize {
            let mut data = Vec::new();
            put(&mut data, code.bytes.len() - base);
            data.extend_from_slice(&code.bytes[base..]);
            for &start in &starts[group.range.clone()] {
                put(&mut data, start - base);
            }
            // Store local calls by declaration order and imports by call order.
            let slots: HashMap<_, _> = group
                .imports
                .iter()
                .copied()
                .enumerate()
                .map(|(slot, id)| (id, slot + group.range.len()))
                .collect();
            put(&mut data, code.calls.len() - calls);
            for &(site, id) in &code.calls[calls..] {
                put(&mut data, site - base);
                let slot = if group.range.contains(&id) {
                    id - group.range.start
                } else {
                    slots[&id]
                };
                put(&mut data, slot);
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
        if self.path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Ok(());
        }
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        file.write_all(&self.checksum(data))?;
        file.write_all(data)?;
        file.persist(&self.path)?;
        Ok(())
    }

    fn read(&self) -> Option<Vec<u8>> {
        use std::os::unix::fs::MetadataExt;
        let metadata = self.path.symlink_metadata().ok()?;
        if !metadata.is_file()
            || metadata.mode() & 0o022 != 0
            || metadata.uid() != rustix::process::geteuid().as_raw()
        {
            return None;
        }
        let data = fs::read(&self.path).ok()?;
        let (checksum, bytes) = data.split_at_checked(32)?;
        (checksum == self.checksum(bytes)).then_some(data)
    }

    fn restore(
        &self,
        mut bytes: &[u8],
        code: &mut Emitter<'_>,
        starts: &mut Vec<usize>,
        group: &Group,
    ) -> Option<()> {
        let base = code.bytes.len();
        let len = number(&mut bytes)?;
        code.bytes.extend_from_slice(bytes.split_off(..len)?);
        let image = &mut code.bytes[base..];
        for _ in group.range.clone() {
            let start = number(&mut bytes)?;
            image.get(start)?;
            starts.push(base + start);
        }
        for _ in 0..number(&mut bytes)? {
            let site = number(&mut bytes)?;
            image.get(site..site + 4)?;
            let slot = number(&mut bytes)?;
            let id = if slot < group.range.len() {
                group.range.start + slot
            } else {
                *group.imports.get(slot - group.range.len())?
            };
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
