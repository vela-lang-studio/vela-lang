use super::{Project, build::compiler_id, digest};
use crate::{
    Diagnostic,
    backends::Fragment,
    frontend,
    ir::{Group, LinkInput, Record, Ty},
};
use sha2::{Digest, Sha256};

pub struct DevelopmentElf {
    pub bytes: Vec<u8>,
    pub reused_packages: usize,
    pub checked_functions: usize,
}

impl Project {
    /// Recheck signatures and link only matching, previously checked package bodies.
    pub fn emit_elf(&self, allow_ffi: bool) -> Result<DevelopmentElf, String> {
        let cache = self.cache()?;
        self.check_cache(&cache)?;
        let compiler = compiler_id()?;
        let mut layouts = Layouts::default();
        frontend::bind(
            self.modules(),
            Some(&mut |module, records, functions, targets| {
                let (name, version) = module
                    .package
                    .expect("a resolved project supplies named modules");
                let mut imports = Vec::new();
                for name in module.dependencies {
                    imports.extend_from_slice(name.as_bytes());
                    imports.push(0);
                }
                imports.push(0);
                for &target in targets {
                    let f = &functions[target];
                    imports.extend_from_slice(f.name.as_bytes());
                    imports.push(0);
                    for ty in f.locals[..f.params].iter().map(|p| p.ty).chain([f.ret]) {
                        append_type(&mut imports, ty);
                    }
                    imports.push(0);
                }
                let key = digest([
                    compiler.as_bytes(),
                    crate::target::linux_x86_64::CACHE_ID,
                    name.as_bytes(),
                    version.as_bytes(),
                    module.source.as_bytes(),
                    &layouts.append(records),
                    &imports,
                ]);
                let fragment = Fragment::load(cache.join(format!("{key}.part")), module.base);
                (fragment.reused(), fragment)
            }),
        )
        .and_then(|plan| {
            let (input, groups) = plan.parts();
            assemble(input, groups, allow_ffi)
        })
        .map_err(|err| self.render(&err))
    }
}

fn assemble(
    program: LinkInput<'_>,
    groups: &[(Group, Fragment)],
    allow_ffi: bool,
) -> Result<DevelopmentElf, Diagnostic> {
    if program.first_c_import().is_some() && !allow_ffi {
        return Err(Diagnostic::tool(
            "C imports and link inputs require --allow-ffi",
        ));
    }
    let mut checked_functions = 0;
    let mut reused_packages = 0;
    for (group, fragment) in groups {
        if fragment.reused() {
            reused_packages += 1;
        } else {
            checked_functions += group.range.len();
        }
    }
    let bytes = program.link(groups)?;
    Ok(DevelopmentElf {
        bytes,
        reused_packages,
        checked_functions,
    })
}

fn append_type(out: &mut Vec<u8>, ty: Ty) {
    out.extend_from_slice(ty.name().as_bytes());
    out.push(0);
    if let Ty::Vector(item) = ty {
        append_type(out, Ty::Int(item));
    }
    if let Ty::Slice(s) | Ty::VectorRef(s) = ty {
        out.push(u8::from(s.exclusive));
        append_type(out, Ty::Int(s.item));
    }
    if let Ty::Array(a) = ty {
        append_type(out, a.element());
        out.extend_from_slice(&a.count.to_le_bytes());
    }
    if let Ty::Record(id) = ty {
        out.extend_from_slice(&(id as u64).to_le_bytes());
    }
}

// Record fields can flow through inferred types even when the caller never
// names the defining package. Fold prior declarations in dependency order.
#[derive(Default)]
struct Layouts {
    digest: Sha256,
    count: usize,
}

impl Layouts {
    fn append(&mut self, records: &[Record]) -> [u8; 32] {
        for record in &records[self.count..] {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(record.package.as_deref().unwrap_or_default().as_bytes());
            bytes.push(0);
            bytes.extend_from_slice(record.name.as_bytes());
            bytes.extend([0, record.public as u8]);
            for field in &record.fields {
                bytes.extend_from_slice(field.name.as_bytes());
                bytes.push(0);
                append_type(&mut bytes, field.ty);
            }
            self.digest.update((bytes.len() as u64).to_le_bytes());
            self.digest.update(bytes);
        }
        self.count = records.len();
        self.digest.clone().finalize().into()
    }
}
