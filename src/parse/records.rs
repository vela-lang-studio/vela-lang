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
        while !self.eat("}") {
            let field = self.ident()?;
            if !seen.insert(field.text) {
                return Err(Diagnostic::new(field.pos, "duplicate field"));
            }
            self.expect(":")?;
            let pos = self.peek().pos;
            let ty = self.ty()?;
            if !ty.is_integer() {
                return Err(Diagnostic::new(pos, "expected an integer field"));
            }
            let width = ty.bits() / 8;
            align = align.max(width);
            let offset = size.next_multiple_of(width);
            fields.push(Field {
                name: field.text.into(),
                ty,
                offset,
            });
            size = offset + width;
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        if fields.is_empty() {
            return Err(Diagnostic::new(name.pos, "an empty struct has no C layout"));
        }
        if self
            .record_ids
            .insert(name.text, self.records.len())
            .is_some()
        {
            return Err(Diagnostic::new(name.pos, "duplicate struct"));
        }
        self.records.push(Record {
            name: name.text.into(),
            public,
            c_abi: false,
            fields,
            size: size.next_multiple_of(align),
            align,
        });
        Ok(())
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
            value.require(expected)?;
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
        let value = if let Ty::Record(id) = ty {
            match name {
                "size_of" => self.records[id].size,
                "align_of" => self.records[id].align,
                _ => {
                    self.expect(",")?;
                    let field = self.ident()?;
                    let (index, _) = self.member(ty, field)?;
                    self.records[id].fields[index].offset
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
}

impl Parser<'_, '_> {
    pub(super) fn expose_record(&mut self, id: usize, pos: usize) -> Result<(), Diagnostic> {
        let record = &self.records[id];
        if record.c_abi {
            return Ok(());
        }
        if !record.public {
            return Err(Diagnostic::new(pos, "C ABI requires a public struct"));
        }
        for name in std::iter::once(&record.name).chain(record.fields.iter().map(|f| &f.name)) {
            if reserved_c_symbol(name) {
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
        Ok(())
    }
}
