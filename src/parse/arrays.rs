use super::*;

impl Parser<'_, '_> {
    pub(super) fn array_type(&mut self, element: Ty) -> Result<Ty, Diagnostic> {
        let n = self.peek();
        if !n.is_number() {
            return Err(Diagnostic::new(n.pos, "expected an array length literal"));
        }
        self.at += 1;
        let count = n.integer(false, Ty::I64)?;
        if count == 0 || count > Array::max_count(element) {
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

    pub(super) fn index(&mut self) -> Result<Expr, Diagnostic> {
        let i = self.expr(0)?;
        i.require(Ty::I64)?;
        self.expect("]")?;
        Ok(i)
    }

    pub(super) fn view(
        &mut self,
        id: usize,
        name: usize,
        pos: usize,
        exclusive: bool,
    ) -> Result<Expr, Diagnostic> {
        let local = &self.functions[self.current].locals[id];
        let ty = local.ty;
        if exclusive && !(local.mutable || ty.is_exclusive()) {
            return Err(Diagnostic::new(
                pos,
                "expected a mutable array or exclusive slice",
            ));
        }
        let mut base = Expr {
            kind: if ty.is_borrow() {
                Kind::Borrow(id)
            } else {
                Kind::Local(id)
            },
            pos: name,
            ty,
        };
        while matches!(base.ty, Ty::Record(_)) && self.eat(".") {
            let field = self.ident()?;
            let (index, ty) = self.member(base.ty, field)?;
            base = Expr {
                kind: Kind::Field(Box::new(base), index),
                ty,
                pos: field.pos,
            };
        }
        let item = match base.ty {
            Ty::Array(a) => a.item,
            Ty::Slice(s) => s.item,
            _ => return Err(Diagnostic::new(pos, "expected an array to borrow")),
        };
        self.slice(base, item, exclusive, pos)
    }

    pub(super) fn slice(
        &mut self,
        base: Expr,
        item: Integer,
        exclusive: bool,
        pos: usize,
    ) -> Result<Expr, Diagnostic> {
        let mut view = View {
            base,
            start: None,
            end: None,
        };
        let mut at = pos;
        if self.peek().text == "[" {
            at = self.peek().pos;
            self.at += 1;
            if self.peek().text != ".." {
                let value = self.expr(0)?;
                value.require(Ty::I64)?;
                view.start = Some(value);
            }
            self.expect("..")?;
            if self.peek().text != "]" {
                let value = self.expr(0)?;
                value.require(Ty::I64)?;
                view.end = Some(value);
            }
            self.expect("]")?;
        }
        self.functions[self.current].uses_aggregates = true;
        Ok(Expr {
            kind: Kind::View(Box::new(view)),
            ty: Ty::Slice(Borrow { item, exclusive }),
            pos: at,
        })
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
