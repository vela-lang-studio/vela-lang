use super::{Project, build::compiler_id, digest};
use crate::{fast::Fragment, parse};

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
        parse::bind(
            self.modules(),
            Some(&mut |module, functions, targets| {
                let (name, version) = module
                    .package
                    .expect("a resolved project supplies named modules");
                let mut imports = Vec::new();
                for &target in targets {
                    let f = &functions[target];
                    for ty in f.locals[..f.params].iter().map(|p| p.ty).chain([f.ret]) {
                        imports.extend_from_slice(ty.name().as_bytes());
                        imports.push(0);
                    }
                    imports.push(0);
                }
                let key = digest([
                    compiler.as_bytes(),
                    name.as_bytes(),
                    version.as_bytes(),
                    module.source.as_bytes(),
                    &imports,
                ]);
                let fragment = Fragment::load(cache.join(format!("{key}.part")), module.base);
                (fragment.reused(), fragment)
            }),
        )
        .and_then(|plan| plan.emit(allow_ffi))
        .map_err(|err| self.render(&err))
    }
}
