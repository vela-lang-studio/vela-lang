use super::*;

impl<'s> Parser<'s, '_> {
    fn capture(&mut self, pos: usize) -> Result<Expr, Diagnostic> {
        self.mode = Mode::Entry;
        let expr = self.expr(0)?;
        self.mode = Mode::Post;
        self.expect(")")?;
        let ty = expr.ty;
        if ty.is_owner() || ty.is_borrow() || ty == Ty::Unit {
            return Err(Diagnostic::new(pos, "old needs a copyable value"));
        }
        let f = &mut self.functions[self.current];
        let id = f.locals.len();
        f.locals.push(Local {
            name: String::new(),
            ty,
            mutable: false,
        });
        f.captures.push(expr);
        Ok(Expr {
            kind: Kind::Local(id),
            ty,
            pos,
        })
    }

    fn named(&mut self) -> Result<Expr, Diagnostic> {
        let Token { text, pos } = self.ident()?;
        if self.peek().text == "{"
            && let Some(&id) = self.ids.records.get(text)
            && !self.scope.contains_key(text)
        {
            return self.construct(id, pos);
        }
        let module = self.eat("::");
        let name = if module { self.ident()?.text } else { text };
        if module && self.peek().text == "{" {
            let id = self.imported_record(text, name, pos)?;
            return self.construct(id, pos);
        }
        if module || self.peek().text == "(" {
            self.expect("(")?;
            if !module && text == "old" && self.mode != Mode::Code {
                if self.mode != Mode::Post {
                    return Err(Diagnostic::new(
                        pos,
                        "old is only allowed in a postcondition",
                    ));
                }
                return self.capture(pos);
            }
            if module && text == "mem" && matches!(name, "size_of" | "align_of" | "offset_of") {
                return self.layout_query(name, pos);
            }
            let observation = module
                && matches!(
                    (text, name),
                    ("vec", "len" | "get") | ("text", "len" | "byte")
                );
            if self.mode != Mode::Code && !observation {
                return Err(Diagnostic::new(pos, "calls are not allowed in contracts"));
            }
            if module && text == "vec" && name == "new" {
                let item = if self.eat(")") {
                    Integer::I64
                } else {
                    let item = self.vector_item()?;
                    self.eat(",");
                    self.expect(")")?;
                    item
                };
                return Ok(Expr {
                    kind: Kind::Builtin(Builtin::VecNew, Vec::new()),
                    ty: Ty::Vector(item),
                    pos,
                });
            }
            let mut args = Vec::new();
            while !self.eat(")") {
                args.push(self.expr(0)?);
                if !self.eat(",") {
                    self.expect(")")?;
                    break;
                }
            }
            if module && builtin_module(text) && !self.imports.contains_key(text) {
                return builtins::call(text, name, pos, args);
            }
            let id = if module {
                let namespace = self.imports.get(text).ok_or_else(|| {
                    Diagnostic::new(pos, format!("'{text}' is not a direct dependency"))
                })?;
                let &id = namespace.functions.get(name).ok_or_else(|| {
                    Diagnostic::new(pos, format!("unknown function '{text}::{name}'"))
                })?;
                if !self.functions[id].public {
                    return Err(Diagnostic::new(
                        pos,
                        format!("function '{text}::{name}' is private"),
                    ));
                }
                id
            } else {
                *self
                    .ids
                    .functions
                    .get(text)
                    .ok_or_else(|| Diagnostic::new(pos, format!("unknown function '{text}'")))?
            };
            let function = &self.functions[id];
            check_arity(
                pos,
                module.then_some(text),
                name,
                function.params,
                args.len(),
            )?;
            for (arg, param) in args.iter().zip(&function.locals) {
                self.require(arg, param.ty)?;
            }
            Ok(Expr {
                kind: Kind::Call(id, args),
                ty: function.ret,
                pos,
            })
        } else {
            let locals = &self.functions[self.current].locals;
            let id = self.local(Token { text, pos })?;
            Ok(Expr {
                kind: if locals[id].ty.is_borrow() {
                    Kind::Borrow(id)
                } else {
                    Kind::Local(id)
                },
                ty: locals[id].ty,
                pos,
            })
        }
    }

    pub(super) fn expression(&mut self) -> Result<Expr, Diagnostic> {
        self.remaining = 128;
        self.expr(0)
    }

    pub(super) fn expr(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        if self.remaining == 0 {
            return Err(Diagnostic::new(
                self.peek().pos,
                "expression complexity limit exceeded",
            ));
        }
        self.remaining -= 1;
        let first = self.peek();
        let pos = first.pos;
        if self.mode == Mode::Entry
            && (first.text == "result"
                || first.text == "&" && self.tokens[self.at + 1].text == "result")
        {
            return Err(Diagnostic::new(pos, "result is unavailable at entry"));
        }
        let mut lhs = if self.eat("[") {
            self.array_literal(pos)?
        } else if self.eat("(") {
            let inner = self.expr(0)?;
            self.expect(")")?;
            inner
        } else if self.mode == Mode::Post
            && first.text == "&"
            && self.tokens[self.at + 1].text == "result"
        {
            let Ty::Vector(item) = self.functions[self.current].ret else {
                return Err(Diagnostic::new(pos, "expected a returned vector to borrow"));
            };
            self.at += 2;
            Expr {
                kind: Kind::Result,
                ty: Ty::VectorRef(Borrow {
                    item,
                    exclusive: false,
                }),
                pos,
            }
        } else if self.eat("&") {
            let exclusive = self.eat("mut");
            let name = self.ident()?;
            let id = self.local(name)?;
            let local = &self.functions[self.current].locals[id];
            if local.ty.is_aggregate() || matches!(local.ty, Ty::Slice(_)) {
                self.view(id, name.pos, pos, exclusive)?
            } else {
                let Some(item) = local.ty.vector_item() else {
                    return Err(Diagnostic::new(pos, "expected vector to borrow"));
                };
                if self.mode == Mode::Post && local.ty.is_owner() {
                    return Err(Diagnostic::new(
                        pos,
                        "postconditions cannot borrow owned vector parameters",
                    ));
                }
                if exclusive && !(local.mutable || local.ty.is_exclusive()) {
                    return Err(Diagnostic::new(
                        pos,
                        "exclusive borrow needs a mutable vector",
                    ));
                }
                let base = Expr {
                    kind: Kind::Borrow(id),
                    ty: Ty::VectorRef(Borrow { item, exclusive }),
                    pos,
                };
                if self.peek().text == "[" {
                    self.slice(base, item, exclusive, pos)?
                } else {
                    base
                }
            }
        } else if first.is_number() || (first.text == "-" && self.tokens[self.at + 1].is_number()) {
            let negative = self.eat("-");
            let value = self.peek().integer(negative, Ty::I64)?;
            self.at += 1;
            Expr {
                kind: Kind::Int(value),
                ty: Ty::I64,
                pos,
            }
        } else if let Some(ty) = Ty::integer(first.text) {
            self.at += 1;
            self.expect("(")?;
            let kind =
                if ty == Ty::U64 && self.peek().is_number() && self.tokens[self.at + 1].text == ")"
                {
                    let value = self.peek().integer(false, ty)?;
                    self.at += 1;
                    Kind::Int(value)
                } else {
                    let inner = self.expr(0)?;
                    if !inner.ty.is_integer() {
                        return Err(Diagnostic::new(
                            inner.pos,
                            format!("expected integer, found {}", inner.ty),
                        ));
                    }
                    Kind::Cast(Box::new(inner))
                };
            self.expect(")")?;
            Expr { kind, ty, pos }
        } else if self.eat("-") || self.eat("!") || self.eat("~") {
            let inner = Box::new(self.expr(u8::MAX)?);
            let (kind, ty) = if first.text == "!" {
                inner.require(Ty::Bool)?;
                (Kind::Not(inner), Ty::Bool)
            } else {
                let ty = inner.ty;
                if !ty.is_integer() {
                    inner.require(Ty::I64)?;
                }
                let kind = if first.text == "~" {
                    let ones = Expr {
                        kind: Kind::Int(if ty.signed() { -1 } else { ty.max() as i64 }),
                        ty,
                        pos,
                    };
                    Kind::Binary(Op::BitXor, inner, Box::new(ones))
                } else {
                    Kind::Neg(inner)
                };
                (kind, ty)
            };
            Expr { kind, ty, pos }
        } else if first.text.starts_with('"') {
            self.at += 1;
            Expr {
                kind: Kind::Str(unescape(first)?.into()),
                ty: Ty::Str,
                pos,
            }
        } else if self.mode == Mode::Post && self.eat("result") {
            let ty = self.functions[self.current].ret;
            if ty == Ty::Unit {
                return Err(Diagnostic::new(pos, "unit function has no result"));
            }
            Expr {
                kind: Kind::Result,
                ty,
                pos,
            }
        } else if self.eat("true") || self.eat("false") {
            Expr {
                kind: Kind::Bool(first.text == "true"),
                ty: Ty::Bool,
                pos,
            }
        } else {
            self.named()?
        };
        if lhs.ty.is_aggregate() {
            self.functions[self.current].uses_aggregates = true;
        }
        loop {
            let pos = self.peek().pos;
            if self.eat("[") {
                let ty = match lhs.ty {
                    Ty::Array(a) => a.element(),
                    Ty::Slice(s) => Ty::Int(s.item),
                    _ => {
                        return Err(Diagnostic::new(
                            pos,
                            "expected a fixed array or slice before indexing",
                        ));
                    }
                };
                let index = self.index()?;
                lhs = Expr {
                    kind: Kind::Index(Box::new(lhs), Box::new(index)),
                    ty,
                    pos,
                };
                continue;
            }
            if !self.eat(".") {
                break;
            }
            let field = self.ident()?;
            if matches!(lhs.ty, Ty::Array(_) | Ty::Slice(_)) && field.text == "len" {
                self.expect("(")?;
                self.expect(")")?;
                lhs = Expr {
                    kind: Kind::Length(Box::new(lhs)),
                    ty: Ty::I64,
                    pos: field.pos,
                };
                continue;
            }
            let (index, ty) = self.member(lhs.ty, field)?;
            lhs = Expr {
                kind: Kind::Field(Box::new(lhs), index),
                ty,
                pos: field.pos,
            };
        }
        while let Some((op, precedence)) = Op::parse(self.peek().text) {
            if precedence < min {
                break;
            }
            let pos = self.peek().pos;
            self.at += 1;
            let rhs = self.expr(precedence + 1)?;
            lhs = Expr {
                ty: op.check(&lhs, &rhs)?,
                kind: Kind::Binary(op, Box::new(lhs), Box::new(rhs)),
                pos,
            };
        }
        Ok(lhs)
    }
}
