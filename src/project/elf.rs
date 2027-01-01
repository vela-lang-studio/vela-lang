use super::{Project, build::compiler_id, digest};
use crate::{fast::Module, parse};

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
        let mut modules = Vec::new();
        let mut sources = self.sources();
        let (program, groups) = parse::bind(
            self.modules(),
            Some(&mut |functions, targets| {
                let (base, package) = sources.next().unwrap();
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
                    package.name.as_bytes(),
                    package.version.as_bytes(),
                    package.source.as_bytes(),
                    &imports,
                ]);
                let module = Module::load(cache.join(format!("{key}.part")), base);
                let hit = module.reused();
                modules.push(module);
                hit
            }),
        )
        .map_err(|err| self.render(&err))?;
        crate::check(&program).map_err(|err| self.render(&err))?;
        if program.has_c_imports() && !allow_ffi {
            return Err("C imports and link inputs require --allow-ffi".into());
        }
        let mut checked_functions = 0;
        let mut reused_packages = 0;
        for (module, group) in modules.iter_mut().zip(groups) {
            if module.reused() {
                reused_packages += 1;
            } else {
                checked_functions += group.range.len();
            }
            module.range = group.range;
            module.targets = group.imports;
        }
        let bytes = program
            .link(&mut modules)
            .map_err(|err| self.render(&err))?;
        Ok(DevelopmentElf {
            bytes,
            reused_packages,
            checked_functions,
        })
    }
}
