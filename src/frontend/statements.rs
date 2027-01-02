use super::*;

impl<'s> Parser<'s, '_> {
    pub(super) fn write_range(&mut self) -> Result<WriteRange, Diagnostic> {
        let name = self.ident()?;
        let param = self.local(name)?;
        let f = &self.functions[self.current];
        if !f.locals[param].ty.is_exclusive() {
            return Err(Diagnostic::new(
                name.pos,
                "modifies needs an exclusive vector parameter or slice",
            ));
        }
        if f.modifies.iter().any(|w| w.param == param) {
            return Err(Diagnostic::new(
                name.pos,
                "duplicate modifies range for parameter",
            ));
        }
        self.expect("[")?;
        self.mode = Mode::Entry;
        let start = self.expression()?;
        start.require(Ty::I64)?;
        self.expect("..")?;
        let end = self.expression()?;
        end.require(Ty::I64)?;
        self.expect("]")?;
        self.expect(";")?;
        self.mode = Mode::Code;
        Ok(WriteRange {
            pos: name.pos,
            param,
            start,
            end,
        })
    }

    pub(super) fn clause(&mut self, mode: Mode, ty: Ty) -> Result<Expr, Diagnostic> {
        self.mode = mode;
        let expr = self.expression()?;
        expr.require(ty)?;
        self.expect(";")?;
        self.mode = Mode::Code;
        Ok(expr)
    }

    pub(super) fn ranked_block(&mut self) -> Result<Block, Diagnostic> {
        if !self.eat("decreases") {
            return self.block();
        }
        let measure = self.clause(Mode::Spec, Ty::I64)?;
        if self.peek().text == "decreases" {
            return Err(Diagnostic::new(
                self.peek().pos,
                "duplicate decreases clause",
            ));
        }
        let mut body = self.block()?;
        body.decreases = Some(Box::new(measure));
        Ok(body)
    }

    fn block(&mut self) -> Result<Block, Diagnostic> {
        self.expect("{")?;
        let mut introduced = Vec::new();
        let mut block = Block::default();
        while !self.eat("}") {
            if block.returns {
                return Err(Diagnostic::new(self.peek().pos, "unreachable statement"));
            }
            let statement = if self.eat("if") {
                let condition = self.expression()?;
                condition.require(Ty::Bool)?;
                let yes = self.block()?;
                let no = if self.eat("else") {
                    self.block()?
                } else {
                    Block::default()
                };
                block.returns = yes.returns && no.returns;
                Stmt::If(condition, yes, no)
            } else if self.eat("while") {
                let test = self.expression()?;
                test.require(Ty::Bool)?;
                let mut invariants = Vec::new();
                while self.eat("invariant") {
                    invariants.push(self.clause(Mode::Spec, Ty::Bool)?);
                }
                Stmt::While(test, invariants, self.ranked_block()?)
            } else if self.eat("assert") {
                Stmt::Assert(self.clause(Mode::Code, Ty::Bool)?)
            } else if self.eat("let") {
                let mutable = self.eat("mut");
                let name = self.ident()?;
                if self.scope.contains_key(name.text) {
                    return Err(Diagnostic::new(name.pos, "binding already in scope"));
                }
                let annotation = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect("=")?;
                let value = self.expression()?;
                if value.ty.is_borrow() {
                    return Err(Diagnostic::new(value.pos, "a call borrow cannot be stored"));
                }
                if value.ty == Ty::Unit {
                    return Err(Diagnostic::new(value.pos, "cannot bind a unit result"));
                }
                if let Some(ty) = annotation {
                    self.require(&value, ty)?;
                }
                self.expect(";")?;
                let locals = &mut self.functions[self.current].locals;
                let id = locals.len();
                locals.push(Local {
                    name: name.text.into(),
                    ty: value.ty,
                    mutable,
                });
                self.scope.insert(name.text.to_owned(), id);
                introduced.push(name.text);
                Stmt::Let(id, value)
            } else if self.eat("return") {
                let ret = self.functions[self.current].ret;
                let value = if ret == Ty::Unit {
                    Expr {
                        kind: Kind::Unit,
                        ty: ret,
                        pos: self.peek().pos,
                    }
                } else {
                    let value = self.expression()?;
                    self.require(&value, ret)?;
                    value
                };
                self.expect(";")?;
                block.returns = true;
                Stmt::Return(value)
            } else if self
                .tokens
                .get(self.at + 1)
                .is_some_and(|t| matches!(t.text, "(" | "::"))
            {
                let value = self.expression()?;
                self.require(&value, Ty::Unit)?;
                self.expect(";")?;
                Stmt::Eval(value)
            } else {
                let name = self.ident()?;
                let id = self.local(name)?;
                let ty = self.functions[self.current].locals[id].ty;
                let (mut path, mut expected) = if self.eat(".") {
                    self.field_path(ty)?
                } else {
                    (FieldPath::default(), ty)
                };
                let pos = self.peek().pos;
                if self.eat("[") {
                    self.remaining = 128;
                    let container = expected;
                    expected = match container {
                        Ty::Array(a) => {
                            path.size = a.size();
                            a.element()
                        }
                        Ty::Slice(s) if s.exclusive => Ty::Int(s.item),
                        Ty::Slice(_) => {
                            return Err(Diagnostic::new(pos, "cannot write to a shared slice"));
                        }
                        _ => {
                            return Err(Diagnostic::new(
                                pos,
                                "expected a fixed array or writable slice before indexing",
                            ));
                        }
                    };
                    let index = self.index()?;
                    path.element = Some(Box::new(Element {
                        index,
                        container,
                        pos,
                    }));
                }
                self.expect("=")?;
                let value = self.expression()?;
                if !(self.functions[self.current].locals[id].mutable
                    || matches!(ty, Ty::Slice(_)) && ty.is_exclusive() && path.element.is_some())
                {
                    return Err(Diagnostic::new(
                        name.pos,
                        "cannot assign to immutable binding",
                    ));
                }
                self.expect(";")?;
                self.require(&value, expected)?;
                if path.indices.is_empty() && path.element.is_none() {
                    Stmt::Assign(id, value)
                } else {
                    Stmt::Update(id, ty, path, value)
                }
            };
            block.stmts.push(statement);
        }
        for name in introduced {
            self.scope.remove(name);
        }
        Ok(block)
    }
}
