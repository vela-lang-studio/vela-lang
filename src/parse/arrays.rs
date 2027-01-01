use super::*;

impl Parser<'_, '_> {
    pub(super) fn array_type(&mut self, element: Ty) -> Result<Ty, Diagnostic> {
        let n = self.peek();
        if !n.is_number() {
            return Err(Diagnostic::new(n.pos, "expected an array length literal"));
        }
        self.at += 1;
        let count = n.integer(false, Ty::I64)?;
        if count == 0 || count > 65536 / i64::from(element.bits() / 8) {
            return Err(Diagnostic::new(
                n.pos,
                "array size must be between 1 and 65536 bytes",
            ));
        }
        let Ty::Int(item) = element else {
            unreachable!("expected an integer")
        };
        let array = Array {
            item,
            count: count as u32,
        };
        self.arrays.insert(array);
        Ok(Ty::Array(array))
    }

    pub(super) fn index(&mut self, ty: Ty, pos: usize) -> Result<(Expr, Array), Diagnostic> {
        let Ty::Array(a) = ty else {
            return Err(Diagnostic::new(
                pos,
                "expected a fixed array before indexing",
            ));
        };
        let i = self.expr(0)?;
        i.require(Ty::I64)?;
        self.expect("]")?;
        Ok((i, a))
    }

    pub(super) fn array_literal(&mut self, pos: usize) -> Result<Expr, Diagnostic> {
        let first = self.expr(0)?;
        let Ty::Int(item) = first.ty else {
            return Err(Diagnostic::new(
                first.pos,
                "expected an integer array element",
            ));
        };
        let mut values = vec![first];
        let ty = if self.eat(";") {
            self.array_type(Ty::Int(item))?
        } else {
            while self.eat(",") && self.peek().text != "]" {
                let value = self.expr(0)?;
                value.require(Ty::Int(item))?;
                values.push(value);
            }
            let a = Array {
                item,
                count: values.len() as u32,
            };
            self.arrays.insert(a);
            Ty::Array(a)
        };
        self.expect("]")?;
        Ok(Expr {
            kind: Kind::Array(values),
            ty,
            pos,
        })
    }
}
