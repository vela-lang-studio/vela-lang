use super::*;

#[derive(Debug)]
pub(super) struct Record {
    fields: Vec<Field>,
    size: u32,
    align: u32,
}

#[derive(Debug)]
struct Field {
    name: String,
    offset: u32,
}

impl<'s> Parser<'s, '_> {
    pub(super) fn record(&mut self) -> Result<(), Diagnostic> {
        self.eat("pub");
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
        let record = Record {
            fields,
            size: size.next_multiple_of(align),
            align,
        };
        if self.records.insert(name.text, record).is_some() {
            return Err(Diagnostic::new(name.pos, "duplicate struct"));
        }
        Ok(())
    }

    pub(super) fn layout_query(&mut self, name: &str, pos: usize) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        let value = if let Some(record) = self.records.get(token.text) {
            self.at += 1;
            let size = record.size;
            let align = record.align;
            match name {
                "size_of" => size,
                "align_of" => align,
                _ => {
                    self.expect(",")?;
                    let field = self.ident()?;
                    self.records[token.text]
                        .fields
                        .iter()
                        .find(|f| f.name == field.text)
                        .ok_or_else(|| Diagnostic::new(field.pos, "unknown field"))?
                        .offset
                }
            }
        } else {
            let ty = self.ty()?;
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
