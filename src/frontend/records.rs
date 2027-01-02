use super::*;

impl<'s> Parser<'s, '_> {
    pub(super) fn record(&mut self) -> Result<(), Diagnostic> {
        let public = self.eat("pub");
        self.expect("struct")?;
        let name = self.ident()?;
        self.expect("{")?;
        let mut seen = HashSet::new();
        let mut fields = Vec::new();
        let mut size = 0u32;
        let mut align = 1;
        let mut depth = 1;
        while !self.eat("}") {
            let field = self.ident()?;
            if !seen.insert(field.text) {
                return Err(Diagnostic::new(field.pos, "duplicate field"));
            }
            self.expect(":")?;
            let pos = self.peek().pos;
            let ty = self.ty()?;
            let (width, alignment) = match ty {
                Ty::Record(id) => {
                    let nested = &self.records[id];
                    if public && !nested.public {
                        return Err(Diagnostic::new(pos, "public field uses a private struct"));
                    }
                    depth = depth.max(nested.depth + 1);
                    if depth > 64 {
                        return Err(Diagnostic::new(pos, "struct nesting limit exceeded"));
                    }
                    (nested.size, nested.align)
                }
                Ty::Array(a) => (a.size(), a.align()),
                _ if ty.is_integer() => (ty.bits() / 8, ty.bits() / 8),
                _ => return Err(Diagnostic::new(pos, "expected an integer or struct field")),
            };
            align = align.max(alignment);
            let offset = size.next_multiple_of(alignment);
            size = offset + width;
            if size > 65536 {
                return Err(Diagnostic::new(pos, "struct layout exceeds 65536 bytes"));
            }
            fields.push(Field {
                name: field.text.into(),
                ty,
                offset,
                size: width,
            });
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        if fields.is_empty() {
            return Err(Diagnostic::new(name.pos, "an empty struct has no C layout"));
        }
        if self
            .ids
            .records
            .insert(name.text, self.records.len())
            .is_some()
        {
            return Err(Diagnostic::new(name.pos, "duplicate struct"));
        }
        self.records.push(Record {
            package: self.package.map(str::to_owned),
            name: name.text.into(),
            public,
            c_abi: false,
            depth,
            fields,
            size: size.next_multiple_of(align),
            align,
        });
        Ok(())
    }

    pub(super) fn imported_record(
        &self,
        module: &str,
        name: &str,
        pos: usize,
    ) -> Result<usize, Diagnostic> {
        let namespace = self.imports.get(module).ok_or_else(|| {
            Diagnostic::new(pos, format!("'{module}' is not a direct dependency"))
        })?;
        let &id = namespace
            .records
            .get(name)
            .ok_or_else(|| Diagnostic::new(pos, format!("unknown struct '{module}::{name}'")))?;
        if !self.records[id].public {
            return Err(Diagnostic::new(
                pos,
                format!("struct '{module}::{name}' is private"),
            ));
        }
        Ok(id)
    }

    pub(super) fn require(&self, expr: &Expr, expected: Ty) -> Result<(), Diagnostic> {
        if let (Ty::Record(want), Ty::Record(got)) = (expected, expr.ty)
            && want != got
        {
            let name = |id: usize| {
                let name = &self.records[id].name;
                match self.records[id].package.as_deref() {
                    Some(package) if self.package != Some(package) => format!("{package}::{name}"),
                    _ => name.clone(),
                }
            };
            return Err(Diagnostic::new(
                expr.pos,
                format!("expected {}, found {}", name(want), name(got)),
            ));
        }
        expr.require(expected)
    }

    pub(super) fn member(&self, ty: Ty, field: Token) -> Result<(usize, Ty), Diagnostic> {
        let Ty::Record(id) = ty else {
            return Err(Diagnostic::new(
                field.pos,
                "expected a struct before field access",
            ));
        };
        let record = &self.records[id];
        let index = record.field(field.text, field.pos)?;
        Ok((index, record.fields[index].ty))
    }

    pub(super) fn field_path(&mut self, mut ty: Ty) -> Result<(FieldPath, Ty), Diagnostic> {
        let mut path = FieldPath::default();
        loop {
            let field = self.ident()?;
            let (index, next) = self.member(ty, field)?;
            let Ty::Record(id) = ty else {
                unreachable!("checked struct field")
            };
            let member = &self.records[id].fields[index];
            path.indices.push(index);
            path.offset += member.offset;
            path.size = member.size;
            ty = next;
            if !self.eat(".") {
                return Ok((path, ty));
            }
        }
    }

    pub(super) fn construct(&mut self, id: usize, pos: usize) -> Result<Expr, Diagnostic> {
        self.expect("{")?;
        let ty = Ty::Record(id);
        let mut seen = vec![false; self.records[id].fields.len()];
        let mut fields = Vec::new();
        while !self.eat("}") {
            let field = self.ident()?;
            let (index, expected) = self.member(ty, field)?;
            if seen[index] {
                return Err(Diagnostic::new(field.pos, "duplicate field initializer"));
            }
            seen[index] = true;
            self.expect(":")?;
            let value = self.expr(0)?;
            self.require(&value, expected)?;
            fields.push((index, value));
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        if let Some(index) = seen.iter().position(|seen| !seen) {
            return Err(Diagnostic::new(
                pos,
                format!("missing field '{}'", self.records[id].fields[index].name),
            ));
        }
        Ok(Expr {
            kind: Kind::Record(fields),
            ty,
            pos,
        })
    }

    pub(super) fn layout_query(&mut self, name: &str, pos: usize) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        let ty = self.ty()?;
        let value = if let Ty::Array(a) = ty {
            match name {
                "size_of" => a.size(),
                "align_of" => a.align(),
                _ => {
                    return Err(Diagnostic::new(
                        token.pos,
                        "expected a struct for offset_of",
                    ));
                }
            }
        } else if let Ty::Record(id) = ty {
            match name {
                "size_of" => self.records[id].size,
                "align_of" => self.records[id].align,
                _ => {
                    self.expect(",")?;
                    self.field_path(ty)?.0.offset
                }
            }
        } else {
            if !ty.is_integer() || name == "offset_of" {
                return Err(Diagnostic::new(
                    token.pos,
                    "expected a type with the requested layout",
                ));
            }
            ty.bits() / 8
        };
        self.expect(")")?;
        Ok(Expr {
            kind: Kind::Int(i64::from(value)),
            ty: Ty::I64,
            pos,
        })
    }

    pub(super) fn expose_record(&mut self, id: usize, pos: usize) -> Result<(), Diagnostic> {
        let record = &self.records[id];
        if record.c_abi {
            return Ok(());
        }
        if !record.public {
            return Err(Diagnostic::new(pos, "C ABI requires a public struct"));
        }
        for name in std::iter::once(&record.name).chain(record.fields.iter().map(|f| &f.name)) {
            if declarations::reserved_c_symbol(name) {
                return Err(Diagnostic::new(
                    pos,
                    format!("reserved C symbol '{name}' in struct"),
                ));
            }
        }
        if self
            .records
            .iter()
            .any(|r| r.c_abi && r.name == record.name)
        {
            return Err(Diagnostic::new(
                pos,
                format!("duplicate C struct tag '{}'", record.name),
            ));
        }
        self.records[id].c_abi = true;
        for i in 0..self.records[id].fields.len() {
            if let Ty::Record(child) = self.records[id].fields[i].ty {
                self.expose_record(child, pos)?;
            }
        }
        Ok(())
    }
}
